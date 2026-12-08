"""
8-Frame Coordinate System & Transform Graph (Phase 0 PoC 4).

Implements exact conversions between:
  1. WGS84 geodetic (lat_deg, lon_deg, h_ellip_m)
  2. Local Property ENU (+East, +North, +Up meters)
  3. Canonical Building Z-up (+X Project East, +Y Project North, +Z Up meters)
  4. Individual Floor Z-up (z_local = z_building - floor_ffl_z)
  5. Architectural Blueprint 2D pixel space (u, v) via Sim(2)
  6. ARKit Session Y-up (+Y gravity up) via SE(3)
  7. Camera Frame (both ARKit +X/+Y/-Z and OpenCV +X/-Y/+Z conventions)
  8. Runtime 3D Rendering Frame (glTF / Three.js Y-up)
"""

from __future__ import annotations
import math
import numpy as np

# WGS84 Ellipsoid Constants
WGS84_A = 6378137.0
WGS84_F = 1.0 / 298.257223563
WGS84_E2 = WGS84_F * (2.0 - WGS84_F)


def wgs84_to_ecef(lat_deg: float, lon_deg: float, h_m: float) -> np.ndarray:
    lat = math.radians(lat_deg)
    lon = math.radians(lon_deg)
    sin_lat, cos_lat = math.sin(lat), math.cos(lat)
    sin_lon, cos_lon = math.sin(lon), math.cos(lon)
    n = WGS84_A / math.sqrt(1.0 - WGS84_E2 * sin_lat * sin_lat)
    x = (n + h_m) * cos_lat * cos_lon
    y = (n + h_m) * cos_lat * sin_lon
    z = (n * (1.0 - WGS84_E2) + h_m) * sin_lat
    return np.array([x, y, z], dtype=np.float64)


def ecef_to_wgs84(ecef: np.ndarray) -> tuple[float, float, float]:
    """Bowring iterative ECEF -> WGS84 (sub-millimeter accuracy)."""
    x, y, z = float(ecef[0]), float(ecef[1]), float(ecef[2])
    lon = math.atan2(y, x)
    p = math.hypot(x, y)
    lat = math.atan2(z, p * (1.0 - WGS84_E2))
    for _ in range(8):
        sin_lat = math.sin(lat)
        n = WGS84_A / math.sqrt(1.0 - WGS84_E2 * sin_lat * sin_lat)
        h = p / math.cos(lat) - n
        lat = math.atan2(z, p * (1.0 - WGS84_E2 * n / (n + h)))
    sin_lat = math.sin(lat)
    n = WGS84_A / math.sqrt(1.0 - WGS84_E2 * sin_lat * sin_lat)
    h = p / math.cos(lat) - n
    return math.degrees(lat), math.degrees(lon), h


def wgs84_to_property_enu(
    lat_deg: float, lon_deg: float, h_m: float,
    origin_lat_deg: float, origin_lon_deg: float, origin_h_m: float,
) -> np.ndarray:
    p_ecef = wgs84_to_ecef(lat_deg, lon_deg, h_m)
    o_ecef = wgs84_to_ecef(origin_lat_deg, origin_lon_deg, origin_h_m)
    d = p_ecef - o_ecef
    lat0 = math.radians(origin_lat_deg)
    lon0 = math.radians(origin_lon_deg)
    R = np.array([
        [-math.sin(lon0),                 math.cos(lon0),                0.0],
        [-math.sin(lat0) * math.cos(lon0), -math.sin(lat0) * math.sin(lon0), math.cos(lat0)],
        [ math.cos(lat0) * math.cos(lon0),  math.cos(lat0) * math.sin(lon0), math.sin(lat0)],
    ], dtype=np.float64)
    return R @ d


def property_enu_to_wgs84(
    enu: np.ndarray,
    origin_lat_deg: float, origin_lon_deg: float, origin_h_m: float,
) -> tuple[float, float, float]:
    o_ecef = wgs84_to_ecef(origin_lat_deg, origin_lon_deg, origin_h_m)
    lat0 = math.radians(origin_lat_deg)
    lon0 = math.radians(origin_lon_deg)
    R = np.array([
        [-math.sin(lon0),                 math.cos(lon0),                0.0],
        [-math.sin(lat0) * math.cos(lon0), -math.sin(lat0) * math.sin(lon0), math.cos(lat0)],
        [ math.cos(lat0) * math.cos(lon0),  math.cos(lat0) * math.sin(lon0), math.sin(lat0)],
    ], dtype=np.float64)
    return ecef_to_wgs84(o_ecef + R.T @ enu)


def make_property_to_building_se3(
    building_origin_in_property_enu: np.ndarray,
    true_north_azimuth_deg: float,
) -> np.ndarray:
    """
    true_north_azimuth_deg: clockwise angle from Project North (+Y_bldg) to True North (+Y_enu).
    Equivalently, Project North is rotated counter-clockwise by true_north_azimuth_deg from True North.
    """
    theta = math.radians(true_north_azimuth_deg)
    c, s = math.cos(theta), math.sin(theta)
    # R_bldg_from_enu rotates True ENU vectors into Project Building axes
    R = np.array([
        [ c, -s, 0.0],
        [ s,  c, 0.0],
        [0.0, 0.0, 1.0],
    ], dtype=np.float64)
    T = np.eye(4, dtype=np.float64)
    T[:3, :3] = R
    T[:3, 3] = -(R @ np.asarray(building_origin_in_property_enu, dtype=np.float64))
    return T


def make_building_to_floor_se3(floor_ffl_z_m: float) -> np.ndarray:
    T = np.eye(4, dtype=np.float64)
    T[2, 3] = -floor_ffl_z_m
    return T


def make_building_to_gltf_se3() -> np.ndarray:
    """Exact -90 deg X rotation: (x, y, z) -> (x, z, -y)."""
    return np.array([
        [1.0,  0.0, 0.0, 0.0],
        [0.0,  0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0, 0.0],
        [0.0,  0.0, 0.0, 1.0],
    ], dtype=np.float64)


def arkit_cam_to_cv_cam_4x4() -> np.ndarray:
    """Exact 180 deg X rotation converting ARKit (+X right, +Y up, -Z fwd) <-> OpenCV (+X right, +Y down, +Z fwd)."""
    return np.diag([1.0, -1.0, -1.0, 1.0])


def apply_se3(T: np.ndarray, pts: np.ndarray) -> np.ndarray:
    """Apply 4x4 transform T to a (3,) or (N, 3) array of points."""
    single = pts.ndim == 1
    p = np.atleast_2d(pts).astype(np.float64)
    out = (p @ T[:3, :3].T) + T[:3, 3]
    return out[0] if single else out
