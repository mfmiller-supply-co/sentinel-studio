"""
Blueprint-to-LiDAR Alignment, ARKit-to-Building Kabsch SVD, Historical Photo PnP,
and Depth-Aware Photo-to-Wall Projection (Phase 0 PoC 4).

Pure NumPy — zero external CV dependencies required for offline Phase 0 validation.
"""

from __future__ import annotations
import math
import numpy as np


def fit_sim2_umeyama(src_2d: np.ndarray, dst_2d: np.ndarray) -> tuple[float, np.ndarray, np.ndarray]:
    """
    Align 2D blueprint pixels (u, v) -> 2D floor metric coordinates (x, y) via 2D Umeyama.
    Handles pixel Y-down -> floor Y-up reflection cleanly when allow_reflection=False vs flipping v first.
    Expects `src_2d` already in right-handed 2D (e.g., (u, -v)) so det(R) = +1.
    Returns (scale_m_per_px, R_2x2, t_2).
    """
    src = np.asarray(src_2d, dtype=np.float64)
    dst = np.asarray(dst_2d, dtype=np.float64)
    mu_s = src.mean(axis=0)
    mu_d = dst.mean(axis=0)
    sc = src - mu_s
    dc = dst - mu_d
    cov = (dc.T @ sc) / len(src)
    U, S, Vt = np.linalg.svd(cov)
    d = np.ones(2)
    if np.linalg.det(U) * np.linalg.det(Vt) < 0:
        d[-1] = -1.0
    R = U @ np.diag(d) @ Vt
    var_s = np.sum(sc * sc) / len(src)
    scale = float(np.sum(S * d) / var_s)
    t = mu_d - scale * (R @ mu_s)
    return scale, R, t


def blueprint_loocv_rmse_mm(src_px_rh: np.ndarray, dst_m: np.ndarray) -> float:
    """Leave-One-Out Cross-Validation RMSE (mm) across control points."""
    errs = []
    n = len(src_px_rh)
    for i in range(n):
        mask = np.arange(n) != i
        s, R, t = fit_sim2_umeyama(src_px_rh[mask], dst_m[mask])
        pred = s * (R @ src_px_rh[i]) + t
        errs.append(np.linalg.norm(pred - dst_m[i]) * 1000.0)
    return float(np.sqrt(np.mean(np.square(errs))))


def fit_se3_kabsch(src_3d: np.ndarray, dst_3d: np.ndarray) -> np.ndarray:
    """Rigid SE(3) alignment (ARKit session / COLMAP cloud -> Canonical Building) via Kabsch SVD."""
    src = np.asarray(src_3d, dtype=np.float64)
    dst = np.asarray(dst_3d, dtype=np.float64)
    mu_s = src.mean(axis=0)
    mu_d = dst.mean(axis=0)
    H = (src - mu_s).T @ (dst - mu_d)
    U, _, Vt = np.linalg.svd(H)
    R = Vt.T @ U.T
    if np.linalg.det(R) < 0:
        Vt[-1, :] *= -1.0
        R = Vt.T @ U.T
    t = mu_d - R @ mu_s
    T = np.eye(4, dtype=np.float64)
    T[:3, :3] = R
    T[:3, 3] = t
    return T


def rodrigues_exp(w: np.ndarray) -> np.ndarray:
    theta = float(np.linalg.norm(w))
    if theta < 1e-12:
        return np.eye(3, dtype=np.float64)
    k = w / theta
    K_skew = np.array([
        [0.0, -k[2], k[1]],
        [k[2], 0.0, -k[0]],
        [-k[1], k[0], 0.0],
    ], dtype=np.float64)
    return np.eye(3) + math.sin(theta) * K_skew + (1.0 - math.cos(theta)) * (K_skew @ K_skew)


def project_world_to_pixel(
    world_pts: np.ndarray, K: np.ndarray, R_cw: np.ndarray, t_cw: np.ndarray
) -> tuple[np.ndarray, np.ndarray]:
    """Project (N,3) canonical building points to (N,2) pixel coords + (N,) camera depths."""
    pts = np.atleast_2d(world_pts).astype(np.float64)
    cam = (pts @ R_cw.T) + t_cw
    depths = cam[:, 2]
    proj = (cam @ K.T)
    uv = proj[:, :2] / depths[:, None]
    return uv, depths


def unproject_pixel_with_depth(
    u: float, v: float, depth_m: float, K: np.ndarray, T_world_from_cv_cam: np.ndarray
) -> np.ndarray:
    """Back-project 2D pixel + LiDAR depth (meters) into Canonical Building 3D coordinates."""
    ray_cam = np.linalg.inv(K) @ np.array([u, v, 1.0], dtype=np.float64)
    p_cam = ray_cam * depth_m
    return (T_world_from_cv_cam[:3, :3] @ p_cam) + T_world_from_cv_cam[:3, 3]


def solve_pnp_dlt_gauss_newton(
    world_pts: np.ndarray,
    image_pts: np.ndarray,
    K: np.ndarray,
    max_iters: int = 25,
) -> tuple[np.ndarray, np.ndarray, float]:
    """
    Deterministic PnP pose estimator for historical photo registration (manual or landmark correspondences):
      1. Normalized DLT initialization using calibrated intrinsics K (works for >= 6 non-coplanar points)
      2. SVD projection onto SO(3) + cheirality sign enforcement (Z_cam > 0)
      3. Iterative Gauss-Newton nonlinear reprojection refinement on SE(3) Lie algebra.
    Returns (R_cw, t_cw, reproj_rmse_px).
    """
    X = np.asarray(world_pts, dtype=np.float64)
    uv = np.asarray(image_pts, dtype=np.float64)
    n = len(X)
    assert n >= 6, "DLT PnP requires at least 6 non-coplanar 2D-3D correspondences"

    # Normalized image coordinates x_n = K^{-1} [u, v, 1]^T
    K_inv = np.linalg.inv(K)
    uv_h = np.hstack([uv, np.ones((n, 1))])
    xn = (uv_h @ K_inv.T)[:, :2]

    # Build 2N x 12 linear system for [R | t]
    A = np.zeros((2 * n, 12), dtype=np.float64)
    for i in range(n):
        Xi, Yi, Zi = X[i]
        ui, vi = xn[i]
        A[2 * i] = [Xi, Yi, Zi, 1, 0, 0, 0, 0, -ui * Xi, -ui * Yi, -ui * Zi, -ui]
        A[2 * i + 1] = [0, 0, 0, 0, Xi, Yi, Zi, 1, -vi * Xi, -vi * Yi, -vi * Zi, -vi]

    _, _, Vt = np.linalg.svd(A)
    P = Vt[-1].reshape(3, 4)

    # Project left 3x3 onto SO(3) and rescale translation by mean singular value
    U, S, Vt_r = np.linalg.svd(P[:, :3])
    R = U @ Vt_r
    scale = float(np.mean(S))
    t = P[:, 3] / scale
    if np.linalg.det(R) < 0:
        R = -R
        t = -t

    # Enforce cheirality: points must be in front of camera (Z_cam > 0)
    z_mean = float(np.mean((X @ R.T + t)[:, 2]))
    if z_mean < 0:
        # Flip camera 180 deg if sign ambiguity placed points behind camera
        R = -R
        t = -t
        if np.linalg.det(R) < 0:
            U, _, Vt_r = np.linalg.svd(R)
            D = np.diag([1.0, 1.0, -1.0])
            R = U @ D @ Vt_r

    # Nonlinear Levenberg-Marquardt / Gauss-Newton refinement minimizing pixel reprojection error
    lam = 1e-4
    for _ in range(max_iters):
        pred, depths = project_world_to_pixel(X, K, R, t)
        res = (uv - pred).reshape(-1)
        # Numerical Jacobian over 6-DoF se(3) perturbation [dw, dt]
        J = np.zeros((2 * n, 6), dtype=np.float64)
        eps = 1e-6
        for k in range(6):
            delta = np.zeros(6)
            delta[k] = eps
            Rk = rodrigues_exp(delta[:3]) @ R
            tk = t + delta[3:]
            pred_k, _ = project_world_to_pixel(X, K, Rk, tk)
            J[:, k] = ((pred_k - pred) / eps).reshape(-1)

        H = J.T @ J + lam * np.eye(6)
        g = J.T @ res
        step = np.linalg.solve(H, g)
        R_new = rodrigues_exp(step[:3]) @ R
        t_new = t + step[3:]

        pred_new, _ = project_world_to_pixel(X, K, R_new, t_new)
        if np.sum((uv - pred_new) ** 2) < np.sum(res ** 2):
            R, t = R_new, t_new
            lam = max(lam * 0.5, 1e-9)
            if np.linalg.norm(step) < 1e-8:
                break
        else:
            lam *= 5.0

    final_pred, final_depths = project_world_to_pixel(X, K, R, t)
    assert np.all(final_depths > 0.0), "Cheirality violation: some points lie behind recovered camera!"
    rmse_px = float(np.sqrt(np.mean(np.sum((uv - final_pred) ** 2, axis=1))))
    return R, t, rmse_px


def rotation_error_deg(R_est: np.ndarray, R_gt: np.ndarray) -> float:
    trace = float(np.trace(R_est.T @ R_gt))
    cos_ang = max(-1.0, min(1.0, (trace - 1.0) / 2.0))
    return math.degrees(math.acos(cos_ang))
