use nalgebra::{Matrix2, Matrix3, Matrix4, Vector2, Vector3};
use serde::{Deserialize, Serialize};

/// Result of 2D Umeyama Similarity (`Sim(2)`) blueprint-to-building registration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlueprintSim2Result {
    /// Meters per blueprint pixel
    pub scale_m_per_px: f64,
    pub rotation_deg: f64,
    pub translation_m: [f64; 2],
    /// Fit RMSE across all control points (mm)
    pub fit_rmse_mm: f64,
    /// Leave-One-Out Cross-Validation RMSE (mm) — target <= 25 mm
    pub loocv_rmse_mm: Option<f64>,
    pub point_count: usize,
    pub passes_25mm_gate: bool,
}

/// Result of 3D Kabsch SVD Rigid (`SE(3)`) ARKit-session-to-Building registration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSe3Result {
    /// Row-major 4x4 homogeneous transform matrix `T_building_from_arkit`
    pub matrix_4x4_row_major: [f64; 16],
    pub fit_rmse_mm: f64,
    pub max_residual_mm: f64,
    /// Diagnostic isotropic scale ratio (`Sim(3)` check — healthy iPhone LiDAR is ~0.995..1.005)
    pub diagnostic_scale_ratio: f64,
    pub scale_drift_pct: f64,
    pub point_count: usize,
    pub passes_30mm_gate: bool,
}

/// Fits a 2D similarity transform (`p_dst = s * R * p_src + t`) from `src_px` (blueprint pixels)
/// to `dst_m` (canonical floor meters) via Umeyama SVD, plus Leave-One-Out Cross-Validation.
pub fn fit_blueprint_sim2(
    src_px: &[[f64; 2]],
    dst_m: &[[f64; 2]],
) -> Result<BlueprintSim2Result, String> {
    if src_px.len() != dst_m.len() || src_px.len() < 3 {
        return Err("Blueprint Sim(2) alignment requires at least 3 matching control points".into());
    }

    let (scale, rot, trans) = solve_sim2_core(src_px, dst_m)?;
    let fit_rmse_mm = compute_sim2_rmse_mm(src_px, dst_m, scale, &rot, &trans);

    let loocv_rmse_mm = if src_px.len() >= 4 {
        let mut sq_err_sum = 0.0;
        for hold in 0..src_px.len() {
            let sub_src: Vec<[f64; 2]> = src_px
                .iter()
                .enumerate()
                .filter_map(|(i, p)| if i != hold { Some(*p) } else { None })
                .collect();
            let sub_dst: Vec<[f64; 2]> = dst_m
                .iter()
                .enumerate()
                .filter_map(|(i, p)| if i != hold { Some(*p) } else { None })
                .collect();
            let (s_h, r_h, t_h) = solve_sim2_core(&sub_src, &sub_dst)?;
            let pred = s_h * (r_h * Vector2::new(src_px[hold][0], src_px[hold][1])) + t_h;
            let diff = pred - Vector2::new(dst_m[hold][0], dst_m[hold][1]);
            sq_err_sum += diff.norm_squared();
        }
        Some((sq_err_sum / src_px.len() as f64).sqrt() * 1000.0)
    } else {
        None
    };

    let rotation_deg = rot[(1, 0)].atan2(rot[(0, 0)]).to_degrees();
    let gate_err = loocv_rmse_mm.unwrap_or(fit_rmse_mm);

    Ok(BlueprintSim2Result {
        scale_m_per_px: scale,
        rotation_deg,
        translation_m: [trans.x, trans.y],
        fit_rmse_mm,
        loocv_rmse_mm,
        point_count: src_px.len(),
        passes_25mm_gate: gate_err <= 25.0,
    })
}

fn solve_sim2_core(
    src: &[[f64; 2]],
    dst: &[[f64; 2]],
) -> Result<(f64, Matrix2<f64>, Vector2<f64>), String> {
    let n = src.len() as f64;
    let mu_s = src
        .iter()
        .fold(Vector2::zeros(), |acc, p| acc + Vector2::new(p[0], p[1]))
        / n;
    let mu_d = dst
        .iter()
        .fold(Vector2::zeros(), |acc, p| acc + Vector2::new(p[0], p[1]))
        / n;

    let mut cov = Matrix2::zeros();
    let mut var_s = 0.0;
    for i in 0..src.len() {
        let xs = Vector2::new(src[i][0], src[i][1]) - mu_s;
        let xd = Vector2::new(dst[i][0], dst[i][1]) - mu_d;
        cov += xd * xs.transpose();
        var_s += xs.norm_squared();
    }
    if var_s < 1e-12 {
        return Err("Degenerate blueprint control points (zero variance)".into());
    }
    cov /= n;
    var_s /= n;

    let svd = cov.svd(true, true);
    let u = svd.u.ok_or("SVD missing U")?;
    let v_t = svd.v_t.ok_or("SVD missing V^T")?;

    let mut d = Matrix2::identity();
    if (u * v_t).determinant() < 0.0 {
        d[(1, 1)] = -1.0;
    }
    let rot = u * d * v_t;
    let trace_ds = svd.singular_values[0] * d[(0, 0)] + svd.singular_values[1] * d[(1, 1)];
    let scale = trace_ds / var_s;
    let trans = mu_d - scale * (rot * mu_s);
    Ok((scale, rot, trans))
}

fn compute_sim2_rmse_mm(
    src: &[[f64; 2]],
    dst: &[[f64; 2]],
    scale: f64,
    rot: &Matrix2<f64>,
    trans: &Vector2<f64>,
) -> f64 {
    let mut sq = 0.0;
    for i in 0..src.len() {
        let pred = scale * (rot * Vector2::new(src[i][0], src[i][1])) + trans;
        let diff = pred - Vector2::new(dst[i][0], dst[i][1]);
        sq += diff.norm_squared();
    }
    (sq / src.len() as f64).sqrt() * 1000.0
}

/// Fits a 3D rigid `SE(3)` alignment (`T_building_from_arkit`) via Kabsch SVD on >=3 non-collinear
/// control points (e.g., printed AprilTag 36h11 cards `cp_tag_00..09` or architectural corners),
/// plus a diagnostic `Sim(3)` scale check to catch SLAM scale drift > 0.5%.
pub fn fit_session_se3_kabsch(
    src_arkit: &[[f64; 3]],
    dst_building: &[[f64; 3]],
) -> Result<SessionSe3Result, String> {
    if src_arkit.len() != dst_building.len() || src_arkit.len() < 3 {
        return Err("SE(3) Kabsch alignment requires at least 3 matching 3D control points".into());
    }
    let n = src_arkit.len() as f64;
    let mu_s = src_arkit
        .iter()
        .fold(Vector3::zeros(), |acc, p| acc + Vector3::new(p[0], p[1], p[2]))
        / n;
    let mu_d = dst_building
        .iter()
        .fold(Vector3::zeros(), |acc, p| acc + Vector3::new(p[0], p[1], p[2]))
        / n;

    let mut cov = Matrix3::zeros();
    let mut var_s = 0.0;
    for i in 0..src_arkit.len() {
        let xs = Vector3::new(src_arkit[i][0], src_arkit[i][1], src_arkit[i][2]) - mu_s;
        let xd = Vector3::new(dst_building[i][0], dst_building[i][1], dst_building[i][2]) - mu_d;
        cov += xd * xs.transpose();
        var_s += xs.norm_squared();
    }
    if var_s < 1e-12 {
        return Err("Degenerate 3D control points (zero variance)".into());
    }

    let svd = cov.svd(true, true);
    let u = svd.u.ok_or("SVD missing U")?;
    let v_t = svd.v_t.ok_or("SVD missing V^T")?;

    let mut d = Matrix3::identity();
    if (u * v_t).determinant() < 0.0 {
        d[(2, 2)] = -1.0;
    }
    let rot = u * d * v_t;
    let trans = mu_d - rot * mu_s;

    // Diagnostic isotropic scale check (never stretches rigid transform, only reports SLAM drift)
    let trace_ds = svd.singular_values[0] * d[(0, 0)]
        + svd.singular_values[1] * d[(1, 1)]
        + svd.singular_values[2] * d[(2, 2)];
    let diag_scale = trace_ds / var_s;
    let scale_drift_pct = (diag_scale - 1.0).abs() * 100.0;

    let mut sq_sum = 0.0;
    let mut max_mm = 0.0_f64;
    for i in 0..src_arkit.len() {
        let pred = rot * Vector3::new(src_arkit[i][0], src_arkit[i][1], src_arkit[i][2]) + trans;
        let err_m = (pred - Vector3::new(dst_building[i][0], dst_building[i][1], dst_building[i][2])).norm();
        sq_sum += err_m * err_m;
        max_mm = max_mm.max(err_m * 1000.0);
    }
    let fit_rmse_mm = (sq_sum / n).sqrt() * 1000.0;

    let mut mat = Matrix4::identity();
    mat.fixed_view_mut::<3, 3>(0, 0).copy_from(&rot);
    mat.fixed_view_mut::<3, 1>(0, 3).copy_from(&trans);

    let mut row_major = [0.0; 16];
    for r in 0..4 {
        for c in 0..4 {
            row_major[r * 4 + c] = mat[(r, c)];
        }
    }

    Ok(SessionSe3Result {
        matrix_4x4_row_major: row_major,
        fit_rmse_mm,
        max_residual_mm: max_mm,
        diagnostic_scale_ratio: diag_scale,
        scale_drift_pct,
        point_count: src_arkit.len(),
        passes_30mm_gate: fit_rmse_mm <= 30.0 && scale_drift_pct <= 1.0,
    })
}
