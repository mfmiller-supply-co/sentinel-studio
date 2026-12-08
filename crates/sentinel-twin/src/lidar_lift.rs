use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::taxonomy::lookup_equipment;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Obb3D {
    pub center: [f64; 3],
    pub size: [f64; 3],
    pub yaw_deg: f64,
    pub valid_depth_points: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FrameMeta {
    pub frame_id: String,
    pub image_path: String,
    pub image_width: usize,
    pub image_height: usize,
    pub camera_to_session_4x4: Option<[f64; 16]>,
    pub intrinsics: Option<FrameIntrinsics>,
    pub depth: Option<FrameDepth>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FrameIntrinsics {
    pub fx: f64,
    pub fy: f64,
    pub cx: f64,
    pub cy: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FrameDepth {
    pub depth_path: String,
    pub confidence_path: Option<String>,
    pub width: usize,
    pub height: usize,
    pub encoding: String,
}

/// Lifts a normalized 2D bounding box `[ymin, xmin, ymax, xmax]` (0..1) from an `.scpkg` frame
/// into an exact 3D Oriented Bounding Box in Canonical Building Z-up coordinates using:
///   1. Raw LiDAR Float32 depth (`depth.f32.bin`) + optional `confidence.u8.bin`
///   2. Exact `ARFrame` intrinsics `K` and `camera_to_session_4x4`
///   3. Exact ARKit Camera (`+Y up, -Z fwd`) -> OpenCV Camera (`+Y down, +Z fwd`) conversion
///   4. Session Y-up -> Canonical Building Z-up transform (`(x, y, z)_bldg = (x, -z, y)_arkit`)
pub fn lift_bbox_to_3d_obb(
    pkg_dir: &Path,
    frame: &FrameMeta,
    bbox_norm_yx: [f64; 4],
    equipment_class: &str,
) -> Option<Obb3D> {
    let cam_to_arkit = frame.camera_to_session_4x4?;
    let intr = frame.intrinsics.as_ref()?;

    // T_arkit_from_cv = T_arkit_from_arkitcam * diag(1, -1, -1, 1)
    let mut cam_to_arkit_cv = cam_to_arkit;
    for row in 0..3 {
        cam_to_arkit_cv[row * 4 + 1] = -cam_to_arkit_cv[row * 4 + 1];
        cam_to_arkit_cv[row * 4 + 2] = -cam_to_arkit_cv[row * 4 + 2];
    }

    let ymin = bbox_norm_yx[0].clamp(0.0, 1.0);
    let xmin = bbox_norm_yx[1].clamp(0.0, 1.0);
    let ymax = bbox_norm_yx[2].clamp(ymin + 0.01, 1.0);
    let xmax = bbox_norm_yx[3].clamp(xmin + 0.01, 1.0);

    let fallback = lookup_equipment(equipment_class)
        .map(|s| s.default_size_m)
        .unwrap_or([0.4, 0.3, 0.5]);

    // Helper: estimate facing yaw from camera-to-object horizontal vector (snapped cleanly to 90° within 12°)
    let compute_yaw = |center: [f64; 3]| -> f64 {
        let cam_arkit_pos = [cam_to_arkit[3], cam_to_arkit[7], cam_to_arkit[11]];
        let cam_bldg_pos = [cam_arkit_pos[0], -cam_arkit_pos[2], cam_arkit_pos[1]];
        let to_cam_x = cam_bldg_pos[0] - center[0];
        let to_cam_y = cam_bldg_pos[1] - center[1];
        let raw_yaw = to_cam_x.atan2(-to_cam_y).to_degrees();
        let snapped_90 = (raw_yaw / 90.0).round() * 90.0;
        if (raw_yaw - snapped_90).abs() <= 12.0 {
            snapped_90
        } else {
            raw_yaw
        }
    };

    // Camera-raycast fallback at 1.65m along the 2D bbox center optical ray if raw LiDAR depth is unavailable
    let fallback_raycast = || -> Obb3D {
        let u = ((xmin + xmax) * 0.5) * frame.image_width.max(1) as f64;
        let v = ((ymin + ymax) * 0.5) * frame.image_height.max(1) as f64;
        let d = 1.65_f64;
        let x_cv = d * (u - intr.cx) / intr.fx.max(1.0);
        let y_cv = d * (v - intr.cy) / intr.fy.max(1.0);
        let p_arkit = apply_4x4(cam_to_arkit_cv, [x_cv, y_cv, d]);
        let center = [p_arkit[0], -p_arkit[2], p_arkit[1]];
        Obb3D {
            center,
            size: [fallback[0] as f64, fallback[1] as f64, fallback[2] as f64],
            yaw_deg: compute_yaw(center),
            valid_depth_points: 0,
        }
    };

    let Some(depth_meta) = frame.depth.as_ref() else {
        return Some(fallback_raycast());
    };
    if depth_meta.encoding != "float32_meters_le_raw" {
        return Some(fallback_raycast());
    }

    let Ok(depth_bytes) = std::fs::read(pkg_dir.join(&depth_meta.depth_path)) else {
        return Some(fallback_raycast());
    };
    let expected_f32 = depth_meta.width * depth_meta.height;
    if depth_bytes.len() < expected_f32 * 4 {
        return Some(fallback_raycast());
    }
    let depths: Vec<f32> = depth_bytes
        .chunks_exact(4)
        .take(expected_f32)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();

    let confs: Option<Vec<u8>> = depth_meta
        .confidence_path
        .as_ref()
        .and_then(|rel| std::fs::read(pkg_dir.join(rel)).ok())
        .filter(|v| v.len() >= expected_f32);

    // Sample inner 70% of 2D box to suppress background wall bleed around edges.
    let pad_y = (ymax - ymin) * 0.15;
    let pad_x = (xmax - xmin) * 0.15;

    let dy0 = (((ymin + pad_y) * depth_meta.height as f64).floor() as usize).min(depth_meta.height - 1);
    let dy1 = (((ymax - pad_y) * depth_meta.height as f64).ceil() as usize).min(depth_meta.height);
    let dx0 = (((xmin + pad_x) * depth_meta.width as f64).floor() as usize).min(depth_meta.width - 1);
    let dx1 = (((xmax - pad_x) * depth_meta.width as f64).ceil() as usize).min(depth_meta.width);

    let mut samples: Vec<(f64, [f64; 3])> = Vec::new();
    for dy in dy0..dy1 {
        for dx in dx0..dx1 {
            let idx = dy * depth_meta.width + dx;
            let d = depths[idx] as f64;
            if !d.is_finite() || d < 0.25 || d > 5.0 {
                continue;
            }
            if let Some(ref c) = confs {
                if c[idx] < 1 {
                    continue;
                }
            }
            // Map depth pixel back to full RGB pixel coordinates matching K
            let u = ((dx as f64 + 0.5) / depth_meta.width as f64) * frame.image_width as f64;
            let v = ((dy as f64 + 0.5) / depth_meta.height as f64) * frame.image_height as f64;
            let x_cv = d * (u - intr.cx) / intr.fx;
            let y_cv = d * (v - intr.cy) / intr.fy;
            let z_cv = d;

            let p_arkit = apply_4x4(cam_to_arkit_cv, [x_cv, y_cv, z_cv]);
            // Canonical Building Z-up from ARKit Y-up: (x, y, z)_bldg = (x, -z, y)_arkit
            let p_bldg = [p_arkit[0], -p_arkit[2], p_arkit[1]];
            samples.push((d, p_bldg));
        }
    }

    if samples.len() < 4 {
        return Some(fallback_raycast());
    }

    // IQR / trimmed depth filter (keep 20th..80th depth percentile to strip foreground/background outliers)
    samples.sort_by(|a, b| a.0.total_cmp(&b.0));
    let lo = (samples.len() as f64 * 0.20) as usize;
    let hi = ((samples.len() as f64 * 0.80) as usize).max(lo + 1);
    let inliers = &samples[lo..hi];

    let mut min_p = [f64::INFINITY; 3];
    let mut max_p = [f64::NEG_INFINITY; 3];
    let mut sum = [0.0; 3];
    for (_, p) in inliers {
        for k in 0..3 {
            min_p[k] = min_p[k].min(p[k]);
            max_p[k] = max_p[k].max(p[k]);
            sum[k] += p[k];
        }
    }
    let n = inliers.len() as f64;
    let center = [sum[0] / n, sum[1] / n, sum[2] / n];

    // Blend measured LiDAR span with physical taxonomy floor/ceiling bounds
    let measured_x = (max_p[0] - min_p[0]).clamp(fallback[0] as f64 * 0.45, fallback[0] as f64 * 2.2);
    let measured_y = (max_p[1] - min_p[1]).clamp(fallback[1] as f64 * 0.45, fallback[1] as f64 * 2.2);
    let measured_z = (max_p[2] - min_p[2]).clamp(fallback[2] as f64 * 0.45, fallback[2] as f64 * 2.2);

    let yaw_deg = compute_yaw(center);

    Some(Obb3D {
        center,
        size: [measured_x, measured_y, measured_z],
        yaw_deg,
        valid_depth_points: inliers.len(),
    })
}

fn apply_4x4(m: [f64; 16], p: [f64; 3]) -> [f64; 3] {
    [
        m[0] * p[0] + m[1] * p[1] + m[2] * p[2] + m[3],
        m[4] * p[0] + m[5] * p[1] + m[6] * p[2] + m[7],
        m[8] * p[0] + m[9] * p[1] + m[10] * p[2] + m[11],
    ]
}
