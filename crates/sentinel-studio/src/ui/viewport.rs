use std::f32::consts::PI;

use gpui::prelude::FluentBuilder;
use gpui::*;
use sentinel_twin::theme::ThemePalette;

use crate::pbr_renderer::{PbrCameraParams, PbrRenderOptions};
use crate::state::{
    CameraHotspotHit, SentinelStudioView, ViewportHitTarget, ViewportProjection, ViewportTool,
};
use crate::ui::icons::{icon, IconKind};
use crate::ui::{card_shadow, keycap_shortcut};

/// Helper: convert `0xRRGGBB` + `alpha (0..=1)` into a GPUI `Rgba`.
#[inline]
pub fn hex_alpha(hex: u32, alpha: f32) -> Rgba {
    let r = ((hex >> 16) & 0xFF) as f32 / 255.0;
    let g = ((hex >> 8) & 0xFF) as f32 / 255.0;
    let b = (hex & 0xFF) as f32 / 255.0;
    Rgba { r, g, b, a: alpha }
}

/// Shade a `0xRRGGBB` color by a brightness factor (e.g., `0.65` dark side, `1.18` lit top).
#[inline]
fn shade_hex(hex: u32, factor: f32, alpha: f32) -> Rgba {
    let r = ((((hex >> 16) & 0xFF) as f32 / 255.0) * factor).clamp(0.0, 1.0);
    let g = ((((hex >> 8) & 0xFF) as f32 / 255.0) * factor).clamp(0.0, 1.0);
    let b = (((hex & 0xFF) as f32 / 255.0) * factor).clamp(0.0, 1.0);
    Rgba { r, g, b, a: alpha }
}

#[derive(Clone, Copy)]
struct Camera3D {
    mode: ViewportProjection,
    origin_x: f32,
    origin_y: f32,
    scale: f32,
    yaw_rad: f32,
    pitch_rad: f32,
    center: [f32; 3],
}

impl Camera3D {
    fn new(
        bounds: Bounds<Pixels>,
        mode: ViewportProjection,
        yaw_deg: f32,
        pitch_deg: f32,
        zoom: f32,
        pan_x: f32,
        pan_y: f32,
    ) -> Self {
        let bw: f32 = bounds.size.width.into();
        let bh: f32 = bounds.size.height.into();
        let base_fit = (bw / 6.2).min(bh / 5.2).max(52.0);
        Self {
            mode,
            origin_x: f32::from(bounds.origin.x) + bw * 0.5 + pan_x,
            origin_y: f32::from(bounds.origin.y) + bh * 0.5 + pan_y,
            scale: base_fit * zoom,
            yaw_rad: yaw_deg.to_radians(),
            pitch_rad: pitch_deg.to_radians(),
            center: match mode {
                ViewportProjection::Iso3D | ViewportProjection::Pbr3D => [2.1, 1.7, 0.85],
                ViewportProjection::Plan2D => [2.1, 1.7, 0.0],
            },
        }
    }

    /// Projects Building Z-up world coordinates `(x, y, z)` to `(screen_point, depth)`.
    /// Larger `depth` = closer to viewer (for Painter's Algorithm sorting).
    #[inline]
    fn project(&self, p: [f32; 3]) -> (Point<Pixels>, f32) {
        let dx = p[0] - self.center[0];
        let dy = p[1] - self.center[1];
        let dz = p[2] - self.center[2];

        match self.mode {
            ViewportProjection::Plan2D => {
                let sx = self.origin_x + dx * self.scale;
                let sy = self.origin_y - dy * self.scale;
                (point(px(sx), px(sy)), p[2])
            }
            ViewportProjection::Iso3D | ViewportProjection::Pbr3D => {
                let (syaw, cyaw) = self.yaw_rad.sin_cos();
                let (spitch, cpitch) = self.pitch_rad.sin_cos();

                // Rotate around world +Z by yaw
                let rx = dx * cyaw - dy * syaw;
                let ry = dx * syaw + dy * cyaw;

                // Isometric elevation: +Z goes UP (+screen_y -> smaller pixel Y)
                let screen_x = rx;
                let screen_y = ry * spitch + dz * cpitch;
                // Depth: closer to camera = larger value (painter's sort ascending)
                let depth = -ry * cpitch + dz * spitch;

                (
                    point(
                        px(self.origin_x + screen_x * self.scale),
                        px(self.origin_y - screen_y * self.scale),
                    ),
                    depth,
                )
            }
        }
    }
}

fn paint_stroke_polyline(
    window: &mut Window,
    pts: &[Point<Pixels>],
    width: f32,
    color: Rgba,
    dashed: bool,
) {
    if pts.len() < 2 {
        return;
    }
    let mut pb = PathBuilder::stroke(px(width));
    if dashed {
        pb = pb.dash_array(&[px(5.0), px(4.0)]);
    }
    pb.move_to(pts[0]);
    for &p in &pts[1..] {
        pb.line_to(p);
    }
    if let Ok(path) = pb.build() {
        window.paint_path(path, color);
    }
}

fn paint_filled_poly(window: &mut Window, pts: &[Point<Pixels>], fill: Rgba, stroke: Option<(f32, Rgba)>) {
    if pts.len() < 3 {
        return;
    }
    let mut pb = PathBuilder::fill();
    pb.add_polygon(pts, true);
    if let Ok(path) = pb.build() {
        window.paint_path(path, fill);
    }
    if let Some((w, sc)) = stroke {
        let mut sp = PathBuilder::stroke(px(w));
        sp.add_polygon(pts, true);
        if let Ok(path) = sp.build() {
            window.paint_path(path, sc);
        }
    }
}

fn paint_dot(window: &mut Window, center: Point<Pixels>, radius: f32, color: Rgba) {
    let mut pts = Vec::with_capacity(12);
    let cx: f32 = center.x.into();
    let cy: f32 = center.y.into();
    for i in 0..12 {
        let a = 2.0 * PI * (i as f32) / 12.0;
        pts.push(point(px(cx + radius * a.cos()), px(cy + radius * a.sin())));
    }
    paint_filled_poly(window, &pts, color, None);
}

fn rects_overlap(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[2] && a[2] > b[0] && a[1] < b[3] && a[3] > b[1]
}

fn paint_canvas_pill_label(
    window: &mut Window,
    cx: &mut App,
    center_anchor: Point<Pixels>,
    text: String,
    size_px: f32,
    fg_color: Rgba,
    bg_color: Rgba,
    border_color: Rgba,
    bold: bool,
) -> Option<[f32; 4]> {
    if text.is_empty() {
        return None;
    }
    let font = Font {
        family: ".SystemUIFont".into(),
        features: FontFeatures::default(),
        fallbacks: None,
        weight: if bold {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        },
        style: FontStyle::Normal,
    };
    let run = TextRun {
        len: text.len(),
        font,
        color: fg_color.into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window
        .text_system()
        .shape_line(text.into(), px(size_px), &[run], None);
    let tw: f32 = shaped.width.into();
    let pad_x = 7.0_f32;
    let pad_y = 3.0_f32;
    let bh = size_px + pad_y * 2.0;
    let bw = tw + pad_x * 2.0;
    let cx_px: f32 = center_anchor.x.into();
    let cy_px: f32 = center_anchor.y.into();
    let x0 = cx_px - bw * 0.5;
    let y0 = cy_px - bh * 0.5;

    window.paint_quad(PaintQuad {
        bounds: Bounds {
            origin: point(px(x0), px(y0)),
            size: gpui::size(px(bw), px(bh)),
        },
        corner_radii: Corners::all(px(6.0)),
        background: bg_color.into(),
        border_widths: Edges::all(px(1.0)),
        border_color: border_color.into(),
        border_style: BorderStyle::Solid,
    });
    let _ = shaped.paint(
        point(px(x0 + pad_x), px(y0 + pad_y - 0.5)),
        px(size_px * 1.2),
        TextAlign::Left,
        None,
        window,
        cx,
    );
    Some([x0 - 3.0, y0 - 2.0, x0 + bw + 3.0, y0 + bh + 2.0])
}

/// Paints a sleek clickable 3D inspection camera hotspot badge (`◎ Label`) and returns its screen hit bounds.
fn paint_camera_hotspot_pin(
    window: &mut Window,
    cx: &mut App,
    anchor: Point<Pixels>,
    label: &str,
    active: bool,
    t: &ThemePalette,
) -> (Bounds<Pixels>, [f32; 4]) {
    let text = format!("◎ {label}");
    let size_px = if active { 10.5 } else { 10.0 };
    let font = Font {
        family: ".SystemUIFont".into(),
        features: FontFeatures::default(),
        fallbacks: None,
        weight: FontWeight::SEMIBOLD,
        style: FontStyle::Normal,
    };
    let fg = if active {
        hex_alpha(t.bg0_h, 0.98)
    } else {
        hex_alpha(t.fg0, 0.95)
    };
    let bg = if active {
        hex_alpha(t.accent, 0.94)
    } else {
        hex_alpha(t.bg0_h, 0.84)
    };
    let border = if active {
        hex_alpha(t.fg0, 0.75)
    } else {
        hex_alpha(t.aqua, 0.70)
    };
    let run = TextRun {
        len: text.len(),
        font,
        color: fg.into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window
        .text_system()
        .shape_line(text.into(), px(size_px), &[run], None);
    let tw: f32 = shaped.width.into();
    let pad_x = 8.0_f32;
    let pad_y = 3.5_f32;
    let bh = size_px + pad_y * 2.0;
    let bw = tw + pad_x * 2.0;
    let cx_px: f32 = anchor.x.into();
    let cy_px: f32 = anchor.y.into();
    let x0 = cx_px - bw * 0.5;
    let y0 = cy_px - bh * 0.5;

    let bounds = Bounds {
        origin: point(px(x0), px(y0)),
        size: gpui::size(px(bw), px(bh)),
    };
    window.paint_quad(PaintQuad {
        bounds,
        corner_radii: Corners::all(px(99.0)),
        background: bg.into(),
        border_widths: Edges::all(px(1.2)),
        border_color: border.into(),
        border_style: BorderStyle::Solid,
    });
    let _ = shaped.paint(
        point(px(x0 + pad_x), px(y0 + pad_y - 0.5)),
        px(size_px * 1.2),
        TextAlign::Left,
        None,
        window,
        cx,
    );
    (bounds, [x0 - 4.0, y0 - 3.0, x0 + bw + 4.0, y0 + bh + 3.0])
}

fn short_callout_name(_eq_class: &str, full_name: &str) -> String {
    let trimmed = full_name.trim();
    if trimmed.chars().count() <= 22 {
        trimmed.to_string()
    } else {
        let mut s: String = trimmed.chars().take(21).collect();
        s.push('…');
        s
    }
}

fn rotate_local_z(lx: f32, ly: f32, yaw_rad: f32) -> (f32, f32) {
    let (s, c) = yaw_rad.sin_cos();
    (lx * c - ly * s, lx * s + ly * c)
}

fn build_box_corners(
    center: [f32; 3],
    size: [f32; 3],
    yaw_deg: f32,
) -> [[f32; 3]; 8] {
    let hx = size[0] * 0.5;
    let hy = size[1] * 0.5;
    let hz = size[2] * 0.5;
    let yaw = yaw_deg.to_radians();
    let raw = [
        [-hx, -hy, -hz],
        [hx, -hy, -hz],
        [hx, hy, -hz],
        [-hx, hy, -hz],
        [-hx, -hy, hz],
        [hx, -hy, hz],
        [hx, hy, hz],
        [-hx, hy, hz],
    ];
    let mut out = [[0.0; 3]; 8];
    for (i, r) in raw.iter().enumerate() {
        let (rx, ry) = rotate_local_z(r[0], r[1], yaw);
        out[i] = [center[0] + rx, center[1] + ry, center[2] + r[2]];
    }
    out
}

fn screen_winding_area(pts: &[Point<Pixels>]) -> f32 {
    let mut sum = 0.0_f32;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        let ax: f32 = a.x.into();
        let ay: f32 = a.y.into();
        let bx: f32 = b.x.into();
        let by: f32 = b.y.into();
        sum += (bx - ax) * (by + ay);
    }
    sum
}

/// Paints a 3D directional-lit extruded box with face shading and crisp edges.
fn paint_3d_box(
    window: &mut Window,
    cam: &Camera3D,
    center: [f32; 3],
    size: [f32; 3],
    yaw_deg: f32,
    base_hex: u32,
    edge_hex: u32,
    alpha: f32,
    edge_width: f32,
) -> (Bounds<Pixels>, f32) {
    let corners = build_box_corners(center, size, yaw_deg);
    let proj: Vec<(Point<Pixels>, f32)> = corners.iter().map(|&c| cam.project(c)).collect();

    // Compute screen bounding box
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut avg_d = 0.0_f32;
    for &(pt, d) in &proj {
        let x: f32 = pt.x.into();
        let y: f32 = pt.y.into();
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
        avg_d += d;
    }
    avg_d /= 8.0;

    // 6 faces with outward CCW indices + directional shade factor
    let faces: [([usize; 4], f32); 6] = [
        ([4, 5, 6, 7], 1.18), // Top (+Z) brightest
        ([0, 3, 2, 1], 0.55), // Bottom (-Z)
        ([0, 1, 5, 4], 0.92), // Front (-Y)
        ([2, 3, 7, 6], 0.72), // Back (+Y)
        ([1, 2, 6, 5], 0.80), // Right (+X)
        ([3, 0, 4, 7], 1.02), // Left (-X)
    ];

    let mut visible: Vec<(f32, [Point<Pixels>; 4], f32)> = Vec::new();
    for (idxs, shade) in faces {
        let pts = [
            proj[idxs[0]].0,
            proj[idxs[1]].0,
            proj[idxs[2]].0,
            proj[idxs[3]].0,
        ];
        // In screen coords (Y down), front-facing polygons have positive/negative consistent winding;
        // check both via world depth sorting for robustness across Iso3D & Plan2D.
        let face_d = (proj[idxs[0]].1 + proj[idxs[1]].1 + proj[idxs[2]].1 + proj[idxs[3]].1) * 0.25;
        if cam.mode == ViewportProjection::Plan2D {
            // Only paint top face in Plan2D
            if idxs == [4, 5, 6, 7] {
                visible.push((face_d, pts, shade));
            }
        } else if screen_winding_area(&pts) < 0.0 || alpha < 0.55 {
            visible.push((face_d, pts, shade));
        }
    }
    visible.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    for (_, pts, shade) in visible {
        paint_filled_poly(
            window,
            &pts,
            shade_hex(base_hex, shade, alpha),
            Some((edge_width, hex_alpha(edge_hex, (alpha + 0.15).min(1.0)))),
        );
    }

    let bounds = Bounds {
        origin: point(px(min_x - 4.0), px(min_y - 4.0)),
        size: gpui::size(px((max_x - min_x + 8.0).max(20.0)), px((max_y - min_y + 8.0).max(20.0))),
    };
    (bounds, avg_d)
}

/// Paints a smooth 16-segment shaded 3D cylinder (for Water Heater / Sump Pump).
fn paint_3d_cylinder(
    window: &mut Window,
    cam: &Camera3D,
    center: [f32; 3],
    radius: f32,
    height: f32,
    base_hex: u32,
    edge_hex: u32,
    alpha: f32,
    edge_width: f32,
) -> (Bounds<Pixels>, f32) {
    let segs = 18usize;
    let z_bot = center[2] - height * 0.5;
    let z_top = center[2] + height * 0.5;

    let mut bot_pts = Vec::with_capacity(segs);
    let mut top_pts = Vec::with_capacity(segs);
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut depth_sum = 0.0_f32;

    for i in 0..segs {
        let a = 2.0 * PI * (i as f32) / (segs as f32);
        let wx = center[0] + radius * a.cos();
        let wy = center[1] + radius * a.sin();
        let bp = cam.project([wx, wy, z_bot]);
        let tp = cam.project([wx, wy, z_top]);
        for &(pt, d) in &[bp, tp] {
            let x: f32 = pt.x.into();
            let y: f32 = pt.y.into();
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
            depth_sum += d;
        }
        bot_pts.push(bp);
        top_pts.push(tp);
    }

    if cam.mode == ViewportProjection::Iso3D {
        // Side quads depth-sorted
        let mut quads: Vec<(f32, [Point<Pixels>; 4], f32)> = Vec::with_capacity(segs);
        for i in 0..segs {
            let j = (i + 1) % segs;
            let a = 2.0 * PI * (i as f32 + 0.5) / (segs as f32);
            // Smooth directional light from (-0.6, -0.8)
            let light = 0.85 + 0.25 * (-a.cos() * 0.6 - a.sin() * 0.8);
            let d = (bot_pts[i].1 + bot_pts[j].1 + top_pts[j].1 + top_pts[i].1) * 0.25;
            quads.push((d, [bot_pts[i].0, bot_pts[j].0, top_pts[j].0, top_pts[i].0], light));
        }
        quads.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        for (_, q, light) in quads {
            paint_filled_poly(window, &q, shade_hex(base_hex, light, alpha), None);
        }
    }

    // Top circular cap
    let cap: Vec<Point<Pixels>> = top_pts.iter().map(|p| p.0).collect();
    paint_filled_poly(
        window,
        &cap,
        shade_hex(base_hex, 1.18, alpha),
        Some((edge_width, hex_alpha(edge_hex, 0.95))),
    );

    let bounds = Bounds {
        origin: point(px(min_x - 4.0), px(min_y - 4.0)),
        size: gpui::size(px((max_x - min_x + 8.0).max(20.0)), px((max_y - min_y + 8.0).max(20.0))),
    };
    (bounds, depth_sum / (segs as f32 * 2.0))
}

/// Paints a translucent camera FOV cone/wedge in world space.
fn paint_camera_fov(
    window: &mut Window,
    cam: &Camera3D,
    center: [f32; 3],
    yaw_deg: f32,
    color_hex: u32,
) {
    let range = 1.65_f32;
    let half_w = 0.88_f32;
    let half_h = 0.42_f32;
    let yaw = yaw_deg.to_radians();
    // Forward is +Y in local space rotated by yaw
    let corners_local = [
        [-half_w, range, half_h],
        [half_w, range, half_h],
        [half_w, range, -half_h],
        [-half_w, range, -half_h],
    ];
    let apex = cam.project(center).0;
    let far: Vec<Point<Pixels>> = corners_local
        .iter()
        .map(|l| {
            let (rx, ry) = rotate_local_z(l[0], l[1], yaw);
            cam.project([center[0] + rx, center[1] + ry, (center[2] + l[2]).max(0.05)]).0
        })
        .collect();

    if cam.mode == ViewportProjection::Plan2D {
        paint_filled_poly(
            window,
            &[apex, far[0], far[1]],
            hex_alpha(color_hex, 0.14),
            Some((1.0, hex_alpha(color_hex, 0.45))),
        );
    } else {
        for i in 0..4 {
            let j = (i + 1) % 4;
            paint_filled_poly(
                window,
                &[apex, far[i], far[j]],
                hex_alpha(color_hex, 0.08),
                Some((0.8, hex_alpha(color_hex, 0.28))),
            );
        }
    }
}

/// Paints a 3D XYZ Transform Gizmo on the currently selected equipment model.
fn paint_selection_gizmo(window: &mut Window, cam: &Camera3D, center: [f32; 3], t: &ThemePalette) {
    let o = cam.project(center).0;
    let x_end = cam.project([center[0] + 0.55, center[1], center[2]]).0;
    let y_end = cam.project([center[0], center[1] + 0.55, center[2]]).0;
    let z_end = cam.project([center[0], center[1], center[2] + 0.55]).0;
    let floor_pt = cam.project([center[0], center[1], 0.0]).0;

    // Elevation drop line to floor
    if cam.mode == ViewportProjection::Iso3D && center[2] > 0.1 {
        paint_stroke_polyline(window, &[o, floor_pt], 1.0, hex_alpha(t.accent, 0.45), true);
        paint_dot(window, floor_pt, 3.0, hex_alpha(t.accent, 0.75));
    }

    paint_stroke_polyline(window, &[o, x_end], 2.0, hex_alpha(t.red, 0.95), false);
    paint_dot(window, x_end, 3.2, hex_alpha(t.red, 0.95));

    paint_stroke_polyline(window, &[o, y_end], 2.0, hex_alpha(t.green, 0.95), false);
    paint_dot(window, y_end, 3.2, hex_alpha(t.green, 0.95));

    if cam.mode == ViewportProjection::Iso3D {
        paint_stroke_polyline(window, &[o, z_end], 2.0, hex_alpha(t.aqua, 0.95), false);
        paint_dot(window, z_end, 3.2, hex_alpha(t.aqua, 0.95));
    }
    paint_dot(window, o, 3.5, hex_alpha(t.fg0, 0.95));
}

impl SentinelStudioView {
    pub fn render_metal_viewport(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let scene = self.scene.clone();
        let detections = self.detections.clone();
        let selected_id = self.selected_asset_id.clone();
        let mode = self.viewport_mode;
        let yaw = self.cam_yaw_deg;
        let pitch = self.cam_pitch_deg;
        let zoom = self.cam_zoom;
        let pan_x = self.cam_pan_x;
        let pan_y = self.cam_pan_y;
        let cam_target_world = self.cam_target_world;
        let cam_dist_override = self.cam_dist_override;
        let active_floor_id = self.active_floor_id.clone();
        let active_vp_id = self.active_viewpoint_id.clone();
        let show_conns = self.show_connections_layer;
        let hidden_run_domains = self.hidden_run_domains.clone();
        let show_ai = self.show_ai_pending_layer;
        let show_outage = self.show_outage_overlay;
        let show_walls = self.show_walls_layer;
        let show_labels = self.show_labels_layer;
        let show_cameras = self.show_cameras_layer;
        let (offline_set, protected_set) = self.outage_status_sets();
        let hit_targets = self.hit_targets.clone();
        let camera_hit_targets = self.camera_hit_targets.clone();
        let all_viewpoints = self.camera_viewpoints();
        let bar_viewpoints: Vec<_> = all_viewpoints
            .iter()
            .filter(|vp| match active_floor_id.as_deref() {
                Some(fid) => vp.floor_id == Some(fid),
                None => vp.floor_id.is_none() || matches!(vp.id, "vp_breaker_wall" | "vp_service_room" | "vp_kitchen"),
            })
            .cloned()
            .collect();
        let canvas_viewpoints: Vec<_> = all_viewpoints
            .iter()
            .filter(|vp| match active_floor_id.as_deref() {
                Some(fid) => vp.floor_id == Some(fid),
                None => vp.floor_id.is_none(),
            })
            .cloned()
            .collect();
        let last_viewport_bounds = self.last_viewport_bounds.clone();
        let pbr_renderer = self.pbr_renderer.clone();
        let last_pbr_image = self.last_pbr_image.clone();
        let assets_dir = self.cfg.assets_dir.clone();
        let hidden_rooms = self.effective_hidden_rooms();
        let hidden_assets = self.effective_hidden_assets();
        let foliage_season = self.seasonal_mode.foliage_season_key();
        let night_mode = self.night_mode;
        let sun_sim_enabled = self.sun_sim_enabled;
        let sun_hour = self.sun_hour;
        let show_gps = self.show_gps_overlay;
        let gps_tracks = if show_gps { self.gps_tracks.clone() } else { Vec::new() };
        let gps_pins = if show_gps { self.gps_pins.clone() } else { Vec::new() };
        let selected_gps_pin = self.selected_gps_pin_idx;
        let show_wifi = self.show_wifi_heatmap;
        let wifi_band_ghz = self.wifi_band_ghz;
        let dyn_actors = self
            .active_event()
            .map(|ev| crate::state::sample_event_actors_at(ev, self.event_time_s))
            .unwrap_or_default();

        div()
            .id("metal-viewport-container")
            .relative()
            .flex_1()
            .h_full()
            .bg(rgb(t.bg0_h))
            .overflow_hidden()
            .cursor_grab()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus_handle, cx);
                    this.drag_moved_px = 0.0;
                    this.last_drag_pos = Some(ev.position);
                    let want_pan = this.viewport_mode == ViewportProjection::Plan2D
                        || this.viewport_tool == ViewportTool::Pan
                        || ev.modifiers.alt
                        || this.is_space_held;
                    let want_move = !want_pan
                        && (this.viewport_tool == ViewportTool::Move || ev.modifiers.shift);
                    if this.viewport_tool == ViewportTool::DropTree && !want_pan {
                        this.drop_tree_at_pointer(ev.position);
                        cx.notify();
                        return;
                    }
                    if want_pan {
                        this.is_dragging_pan = true;
                    } else if want_move {
                        // Select asset under pointer if clicking on one, capture undo snapshot, then drag it!
                        let _ = this.hit_test_viewport(ev.position);
                        if let Some(aid) = this.selected_asset_id.clone() {
                            this.pending_drag_snapshot = this.capture_asset_snapshot(&aid);
                            this.is_dragging_asset = true;
                        } else {
                            this.is_dragging_orbit = true;
                        }
                    } else {
                        this.is_dragging_orbit = true;
                    }
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    this.drag_moved_px = 0.0;
                    this.last_drag_pos = Some(ev.position);
                    this.is_dragging_pan = true;
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    this.drag_moved_px = 0.0;
                    this.last_drag_pos = Some(ev.position);
                    this.is_dragging_pan = true;
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                if this.is_dragging_pan || (this.is_dragging_orbit && this.is_space_held) {
                    if let Some(prev) = this.last_drag_pos {
                        let dx: f32 = (ev.position.x - prev.x).into();
                        let dy: f32 = (ev.position.y - prev.y).into();
                        this.drag_moved_px += dx.abs() + dy.abs();
                        this.pan_camera_by_screen_delta(dx, dy);
                    }
                    this.last_drag_pos = Some(ev.position);
                    cx.notify();
                    return;
                }
                if this.is_dragging_asset {
                    if let Some(prev) = this.last_drag_pos {
                        let dx: f32 = (ev.position.x - prev.x).into();
                        let dy: f32 = (ev.position.y - prev.y).into();
                        this.drag_moved_px += dx.abs() + dy.abs();
                    }
                    this.last_drag_pos = Some(ev.position);
                    this.drag_selected_asset_to_pointer(ev.position);
                    cx.notify();
                    return;
                }
                if !this.is_dragging_orbit {
                    return;
                }
                if let Some(prev) = this.last_drag_pos {
                    let dx: f32 = (ev.position.x - prev.x).into();
                    let dy: f32 = (ev.position.y - prev.y).into();
                    this.drag_moved_px += dx.abs() + dy.abs();
                    if this.viewport_mode != ViewportProjection::Plan2D {
                        this.cam_yaw_deg = (this.cam_yaw_deg + dx * 0.45) % 360.0;
                        this.cam_pitch_deg = (this.cam_pitch_deg + dy * 0.35).clamp(8.0, 86.0);
                    } else {
                        this.cam_pan_x += dx;
                        this.cam_pan_y += dy;
                    }
                    this.last_drag_pos = Some(ev.position);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, _, cx| {
                    if this.is_dragging_pan {
                        this.is_dragging_pan = false;
                        this.last_drag_pos = None;
                        cx.notify();
                        return;
                    }
                    if this.is_dragging_asset {
                        let moved = this.drag_moved_px >= 4.0;
                        this.is_dragging_asset = false;
                        this.last_drag_pos = None;
                        let snap = this.pending_drag_snapshot.take();
                        if moved {
                            if let Some(s) = snap {
                                this.push_undo_snapshot(s);
                            }
                            this.persist_dragged_asset_pose();
                        }
                        cx.notify();
                        return;
                    }
                    let was_click = this.is_dragging_orbit && this.drag_moved_px < 5.0;
                    this.is_dragging_orbit = false;
                    this.last_drag_pos = None;
                    if was_click {
                        this.hit_test_viewport(ev.position);
                    }
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    this.is_dragging_pan = false;
                    this.last_drag_pos = None;
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, _, _, cx| {
                    this.is_dragging_pan = false;
                    this.last_drag_pos = None;
                    cx.notify();
                }),
            )
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| {
                if this.show_command_palette
                    || this.show_shortcuts_modal
                    || this.show_theme_drawer
                    || this.show_houses_popover
                {
                    return;
                }
                let (dx, dy): (f32, f32) = match ev.delta {
                    ScrollDelta::Pixels(p) => (p.x.into(), p.y.into()),
                    ScrollDelta::Lines(l) => (l.x * 24.0, l.y * 24.0),
                };
                if ev.modifiers.shift {
                    // Shift + two-finger scroll pans smoothly across the floor/property
                    this.pan_camera_by_screen_delta(dx * 1.4, dy * 1.4);
                } else {
                    // Smooth exponential zoom across 20%..2800% (full 70m property down to 1.2m close-up!)
                    let factor = (dy * 0.014).clamp(-0.35, 0.35).exp();
                    this.zoom_camera_by_factor(factor);
                }
                cx.notify();
            }))
            // Native Metal Vector & 3D Shaded Canvas
            .child(
                canvas(
                    |_bounds, _window, _cx| (),
                    move |bounds, _, window, cx| {
                        *last_viewport_bounds.borrow_mut() = Some(bounds);

                        // Native Metal wgpu PBR .glb Renderer (2x Retina MSAA Perspective PBR 3D, CAD Iso & Top-Down 2D Floor Plan!)
                        {
                            let bw: f32 = bounds.size.width.into();
                            let bh: f32 = bounds.size.height.into();
                            let render_w = ((bw * 2.0).round() as u32).clamp(320, 2400);
                            let render_h = ((bh * 2.0).round() as u32).clamp(240, 1600);
                            let is_ortho = mode != ViewportProjection::Pbr3D;
                            let eff_yaw = if mode == ViewportProjection::Plan2D { 0.0 } else { yaw };
                            let eff_pitch = if mode == ViewportProjection::Plan2D { 89.8 } else { pitch };

                            let mut rend_borrow = pbr_renderer.borrow_mut();
                            if let Some(ref mut renderer) = *rend_borrow {
                                let opts = PbrRenderOptions {
                                    width: render_w,
                                    height: render_h,
                                    camera: PbrCameraParams {
                                        yaw_deg: eff_yaw,
                                        pitch_deg: eff_pitch,
                                        zoom,
                                        pan_x,
                                        pan_y,
                                        target_world_gltf: if is_ortho { None } else { cam_target_world },
                                        dist_override: if is_ortho { None } else { cam_dist_override },
                                    },
                                    orthographic: is_ortho,
                                    theme: t,
                                    selected_asset_id: selected_id.as_deref(),
                                    show_walls,
                                    show_connections: show_conns,
                                    hidden_run_domains: &hidden_run_domains,
                                    show_outage_overlay: show_outage,
                                    offline_assets: &offline_set,
                                    protected_assets: &protected_set,
                                    hidden_rooms: &hidden_rooms,
                                    hidden_assets: &hidden_assets,
                                    night_mode,
                                    frame_full_site: active_floor_id.is_none()
                                        || active_floor_id.as_deref() == Some("fl_site"),
                                    foliage_season,
                                    sun_hour: if sun_sim_enabled { Some(sun_hour) } else { None },
                                    dynamic_actors: &dyn_actors,
                                };
                                if let Ok(frame_img) = renderer.render_scene(&scene, &assets_dir, &opts) {
                                    if let Some(prev) = last_pbr_image.borrow_mut().replace(frame_img.clone()) {
                                        let _ = window.drop_image(prev);
                                    }
                                    let _ = window.paint_image(bounds, bounds, Corners::default(), frame_img, 0, false);

                                    let mut placed_rects: Vec<[f32; 4]> = Vec::new();
                                    let mut new_cam_hits: Vec<CameraHotspotHit> = Vec::new();

                                    // 1. Clickable 3D Camera Hotspots (top visual & click priority!)
                                    if show_cameras {
                                        for vp in &canvas_viewpoints {
                                            let is_active = active_vp_id.as_deref() == Some(vp.id);
                                            // Float pin cleanly above the inspection spot
                                            let pin_world = [
                                                vp.anchor_bldg[0],
                                                vp.anchor_bldg[2] + 0.85,
                                                -vp.anchor_bldg[1],
                                            ];
                                            if let Some(pt) = renderer.project_world_to_viewport(pin_world, bounds) {
                                                let (hit_bounds, rect) = paint_camera_hotspot_pin(
                                                    window, cx, pt, vp.label, is_active, t,
                                                );
                                                placed_rects.push(rect);
                                                new_cam_hits.push(CameraHotspotHit {
                                                    viewpoint: vp.clone(),
                                                    screen_bounds: hit_bounds,
                                                });
                                            }
                                        }
                                    }
                                    *camera_hit_targets.borrow_mut() = new_cam_hits;

                                    // 1b. Uploaded iPhone GPS Breadcrumb Trails & Clickable Photo Pins
                                    if show_gps {
                                        for track in &gps_tracks {
                                            let mut screen_pts: Vec<Point<Pixels>> = Vec::with_capacity(track.points_bldg.len());
                                            for p in &track.points_bldg {
                                                if let Some(sp) = renderer.project_world_to_viewport([p[0], p[2] + 0.25, -p[1]], bounds) {
                                                    screen_pts.push(sp);
                                                }
                                            }
                                            paint_stroke_polyline(window, &screen_pts, 2.2, hex_alpha(t.aqua, 0.85), false);
                                        }
                                        for (pi, pin) in gps_pins.iter().enumerate() {
                                            let wpos = [pin.pos_bldg[0], pin.pos_bldg[2] + 0.55, -pin.pos_bldg[1]];
                                            if let Some(sp) = renderer.project_world_to_viewport(wpos, bounds) {
                                                let is_sel = selected_gps_pin == Some(pi);
                                                let col = if is_sel { t.green } else { t.accent };
                                                paint_dot(window, sp, if is_sel { 6.5 } else { 4.8 }, hex_alpha(col, 0.95));
                                                if let Some(rect) = paint_canvas_pill_label(
                                                    window,
                                                    cx,
                                                    point(sp.x, sp.y - px(14.0)),
                                                    pin.label.clone(),
                                                    9.5,
                                                    hex_alpha(t.bg0_h, 1.0),
                                                    hex_alpha(col, 0.92),
                                                    hex_alpha(t.bg0_h, 0.4),
                                                    is_sel,
                                                ) {
                                                    placed_rects.push(rect);
                                                }
                                            }
                                        }
                                    }

                                    // 1c. Live ITU-R P.2040 Wi-Fi Signal Heatmap Overlay (2.4 / 5 / 6 GHz)
                                    if show_wifi {
                                        let aps: Vec<[f32; 3]> = scene
                                            .equipment
                                            .iter()
                                            .filter(|e| e.model.equipment_class == "wifi_ap")
                                            .map(|e| [e.model.center_x as f32, e.model.center_y as f32, e.model.center_z as f32])
                                            .collect();
                                        if !aps.is_empty() {
                                            // Free-space path loss constant + band attenuation factor
                                            let fspl_1m: f32 = if wifi_band_ghz < 3.0 {
                                                40.0
                                            } else if wifi_band_ghz < 5.5 {
                                                46.5
                                            } else {
                                                48.5
                                            };
                                            let wall_loss_per_m: f32 = if wifi_band_ghz < 3.0 {
                                                0.45
                                            } else if wifi_band_ghz < 5.5 {
                                                0.78
                                            } else {
                                                1.05
                                            };
                                            let tx_eirp = 25.0_f32;
                                            let z_plane = match active_floor_id.as_deref() {
                                                Some("fl_lower") => 0.85_f32,
                                                _ => 3.55_f32,
                                            };
                                            let step = 1.6_f32;
                                            let mut gx = -1.0_f32;
                                            while gx <= 27.5 {
                                                let mut gy = -1.0_f32;
                                                while gy <= 12.0 {
                                                    let mut best_rssi = -98.0_f32;
                                                    for ap in &aps {
                                                        let dx = gx - ap[0];
                                                        let dy = gy - ap[1];
                                                        let dz = (z_plane - ap[2]).abs();
                                                        let d = (dx * dx + dy * dy + dz * dz).sqrt().max(0.6);
                                                        let floor_pen = if dz > 2.0 { 9.5 } else { 0.0 };
                                                        let rssi = tx_eirp - (fspl_1m + 20.0 * d.log10() + d * wall_loss_per_m + floor_pen);
                                                        if rssi > best_rssi {
                                                            best_rssi = rssi;
                                                        }
                                                    }
                                                    let (hex, alpha) = if best_rssi >= -55.0 {
                                                        (0x22C55E_u32, 0.38_f32)
                                                    } else if best_rssi >= -67.0 {
                                                        (0x84CC16_u32, 0.34_f32)
                                                    } else if best_rssi >= -75.0 {
                                                        (0xF59E0B_u32, 0.32_f32)
                                                    } else {
                                                        (0xEF4444_u32, 0.28_f32)
                                                    };
                                                    let corners = [
                                                        [gx - step * 0.48, z_plane, -(gy - step * 0.48)],
                                                        [gx + step * 0.48, z_plane, -(gy - step * 0.48)],
                                                        [gx + step * 0.48, z_plane, -(gy + step * 0.48)],
                                                        [gx - step * 0.48, z_plane, -(gy + step * 0.48)],
                                                    ];
                                                    let proj: Vec<Point<Pixels>> = corners
                                                        .iter()
                                                        .filter_map(|c| renderer.project_world_to_viewport(*c, bounds))
                                                        .collect();
                                                    if proj.len() == 4 {
                                                        paint_filled_poly(window, &proj, hex_alpha(hex, alpha), None);
                                                    }
                                                    gy += step;
                                                }
                                                gx += step;
                                            }
                                        }
                                    }

                                    // 2. Crisp centered room labels (skip interior rooms when viewing solid closed exterior!)
                                    let is_exterior_surface = show_walls
                                        && (active_floor_id.is_none()
                                            || matches!(active_floor_id.as_deref(), Some("fl_exterior") | Some("fl_site")));
                                    let is_close_view = cam_dist_override.is_some()
                                        || if is_exterior_surface {
                                            zoom >= 0.70
                                        } else if active_floor_id.is_some() {
                                            zoom >= 1.05
                                        } else {
                                            zoom >= 1.40
                                        };
                                    let room_floor_map: std::collections::HashMap<&str, Option<&str>> = scene
                                        .rooms
                                        .iter()
                                        .map(|r| (r.id.as_str(), r.parent_id.as_deref()))
                                        .collect();
                                    let is_active_floor_room = |rid: &str| -> bool {
                                        match active_floor_id.as_deref() {
                                            Some("fl_main") => room_floor_map.get(rid).copied().flatten() == Some("fl_main"),
                                            Some("fl_lower") => room_floor_map.get(rid).copied().flatten() == Some("fl_lower"),
                                            _ => true,
                                        }
                                    };
                                    if show_labels && !is_exterior_surface && (mode == ViewportProjection::Plan2D || !is_close_view) {
                                        for shell in &scene.room_shells {
                                            if hidden_rooms.contains(&shell.room_id)
                                                || !is_active_floor_room(&shell.room_id)
                                                || shell.room_id.contains("site")
                                                || shell.room_id.contains("exterior")
                                                || shell.room_id.contains("foundation")
                                                || shell.room_id.contains("framing")
                                            {
                                                continue;
                                            }
                                            if let Some(center_gltf) = renderer.room_top_center_world(&shell.room_id) {
                                                if let Some(pt) = renderer.project_world_to_viewport(center_gltf, bounds) {
                                                    let cx_p: f32 = pt.x.into();
                                                    let cy_p: f32 = pt.y.into();
                                                    let est_w = (shell.name.len() as f32 * 5.8) + 18.0;
                                                    let est = [cx_p - est_w * 0.5, cy_p - 10.0, cx_p + est_w * 0.5, cy_p + 10.0];
                                                    if placed_rects.iter().any(|r| rects_overlap(*r, est)) {
                                                        continue;
                                                    }
                                                    if let Some(r) = paint_canvas_pill_label(
                                                        window,
                                                        cx,
                                                        pt,
                                                        shell.name.clone(),
                                                        9.5,
                                                        hex_alpha(t.fg0, 0.90),
                                                        hex_alpha(t.bg0_h, 0.68),
                                                        hex_alpha(t.fg1, 0.16),
                                                        false,
                                                    ) {
                                                        placed_rects.push(r);
                                                    }
                                                }
                                            }
                                        }
                                    }

                                    // 3. Decluttered Equipment Callouts: ALWAYS show selected asset; prioritize exterior utilities/cameras on closed exterior!
                                    if show_labels {
                                        let eq_priority = |eq: &sentinel_twin::models::SceneEquipmentItem, is_sel: bool| -> u8 {
                                            if is_sel {
                                                return 0;
                                            }
                                            match eq.model.equipment_class.as_str() {
                                                "hvac_condenser" | "security_camera" | "doorbell_camera"
                                                | "electric_meter" | "septic_tank" | "water_well" | "septic_field" => 1,
                                                "electrical_panel" | "hvac_air_handler" | "network_rack"
                                                | "water_heater" | "water_softener" | "well_pressure_tank"
                                                | "seasonal_light" | "seasonal_decor" => 2,
                                                "light_fixture" => 3,
                                                _ => 4,
                                            }
                                        };
                                        let mut ordered_eq: Vec<(&sentinel_twin::models::SceneEquipmentItem, bool)> = scene
                                            .equipment
                                            .iter()
                                            .filter(|eq| {
                                                if hidden_assets.contains(&eq.asset.id) {
                                                    return false;
                                                }
                                                let rid_opt = eq.asset.room_id.as_deref();
                                                let vis = rid_opt
                                                    .map(|rid| !hidden_rooms.contains(rid))
                                                    .unwrap_or(true);
                                                let is_sel = selected_id.as_deref() == Some(eq.asset.id.as_str());
                                                let is_ext_or_site = matches!(rid_opt, Some("rm_exterior_shell") | Some("rm_site_terrain"));
                                                // On peeled interior floors (`1st Floor` / `Lower`), only show equipment callouts on that active floor!
                                                if let Some(rid) = rid_opt {
                                                    if !is_sel && matches!(active_floor_id.as_deref(), Some("fl_main") | Some("fl_lower")) && !is_active_floor_room(rid) {
                                                        return false;
                                                    }
                                                }
                                                // In solid closed exterior view, don't let occluded interior assets bleed through and cull exterior labels!
                                                if is_exterior_surface && !is_ext_or_site && !is_sel {
                                                    return false;
                                                }
                                                vis && (is_sel || is_close_view || is_ext_or_site)
                                            })
                                            .map(|eq| (eq, selected_id.as_deref() == Some(eq.asset.id.as_str())))
                                            .collect();
                                        ordered_eq.sort_by_key(|(eq, is_sel)| eq_priority(eq, *is_sel));

                                        for (eq, is_sel) in ordered_eq {
                                            let m = &eq.model;
                                            let anchor_world = [
                                                m.center_x as f32,
                                                (m.center_z + m.size_z * 0.5) as f32 + 0.16,
                                                -(m.center_y as f32),
                                            ];
                                            if let Some(pt) = renderer.project_world_to_viewport(anchor_world, bounds) {
                                                let lbl = short_callout_name(&m.equipment_class, &eq.asset.name);
                                                let cx_p: f32 = pt.x.into();
                                                let cy_p: f32 = pt.y.into();
                                                let est_w = (lbl.len() as f32 * 5.8) + 18.0;
                                                let est = [cx_p - est_w * 0.5, cy_p - 10.0, cx_p + est_w * 0.5, cy_p + 10.0];
                                                if !is_sel && placed_rects.iter().any(|r| rects_overlap(*r, est)) {
                                                    continue;
                                                }
                                                let col = t.domain_hex(&eq.asset.asset_category);
                                                if let Some(r) = paint_canvas_pill_label(
                                                    window,
                                                    cx,
                                                    pt,
                                                    lbl,
                                                    if is_sel { 10.5 } else { 9.5 },
                                                    if is_sel { hex_alpha(t.fg0, 0.98) } else { hex_alpha(t.fg1, 0.88) },
                                                    hex_alpha(t.bg0_h, if is_sel { 0.90 } else { 0.74 }),
                                                    if is_sel { hex_alpha(col, 0.92) } else { hex_alpha(col, 0.35) },
                                                    is_sel,
                                                ) {
                                                    placed_rects.push(r);
                                                }
                                            }
                                        }
                                    }
                                    return;
                                }
                            }
                        }

                        let cam = Camera3D::new(bounds, mode, yaw, pitch, zoom, pan_x, pan_y);
                        let room_w = 4.2_f32;
                        let room_d = 3.4_f32;
                        let room_h = 2.5_f32;

                        // 1. Subtle architectural engineering floor grid (extend -1m..+1m around room)
                        for gx in -2..=10 {
                            let x = gx as f32 * 0.5;
                            let is_major = gx % 2 == 0;
                            let p0 = cam.project([x, -1.0, 0.0]).0;
                            let p1 = cam.project([x, room_d + 1.0, 0.0]).0;
                            paint_stroke_polyline(
                                window,
                                &[p0, p1],
                                if is_major { 1.0 } else { 0.6 },
                                hex_alpha(t.fg1, if is_major { 0.07 } else { 0.03 }),
                                false,
                            );
                        }
                        for gy in -2..=8 {
                            let y = gy as f32 * 0.5;
                            let is_major = gy % 2 == 0;
                            let p0 = cam.project([-1.0, y, 0.0]).0;
                            let p1 = cam.project([room_w + 1.0, y, 0.0]).0;
                            paint_stroke_polyline(
                                window,
                                &[p0, p1],
                                if is_major { 1.0 } else { 0.6 },
                                hex_alpha(t.fg1, if is_major { 0.07 } else { 0.03 }),
                                false,
                            );
                        }

                        // 2. Floor plinth slab (3D extruded 0.08m architectural foundation base!)
                        if mode == ViewportProjection::Iso3D {
                            paint_3d_box(
                                window,
                                &cam,
                                [room_w * 0.5, room_d * 0.5, -0.045],
                                [room_w + 0.24, room_d + 0.24, 0.09],
                                0.0,
                                t.bg0,
                                t.bg2,
                                0.98,
                                1.0,
                            );
                        }
                        let floor_pts = [
                            cam.project([0.0, 0.0, 0.0]).0,
                            cam.project([room_w, 0.0, 0.0]).0,
                            cam.project([room_w, room_d, 0.0]).0,
                            cam.project([0.0, room_d, 0.0]).0,
                        ];
                        paint_filled_poly(
                            window,
                            &floor_pts,
                            hex_alpha(t.bg0, 0.96),
                            Some((1.2, hex_alpha(t.bg2, 0.85))),
                        );

                        // Subtle 0.5m interior tile grid on floor slab
                        for i in 1..8 {
                            let x = i as f32 * 0.5;
                            if x < room_w {
                                paint_stroke_polyline(
                                    window,
                                    &[cam.project([x, 0.0, 0.002]).0, cam.project([x, room_d, 0.002]).0],
                                    0.7,
                                    hex_alpha(t.fg1, 0.06),
                                    false,
                                );
                            }
                        }
                        for j in 1..7 {
                            let y = j as f32 * 0.5;
                            if y < room_d {
                                paint_stroke_polyline(
                                    window,
                                    &[cam.project([0.0, y, 0.002]).0, cam.project([room_w, y, 0.002]).0],
                                    0.7,
                                    hex_alpha(t.fg1, 0.06),
                                    false,
                                );
                            }
                        }

                        // 3. Architectural Walls (Cutaway 3D translucent shells OR 2D CAD poche + doorway swing)
                        if show_walls {
                            let wt = 0.12_f32;
                            if mode == ViewportProjection::Iso3D {
                                // Back North wall & West/East walls (translucent cutaway so interior is super legible)
                                let wall_alpha = 0.24_f32;
                                paint_3d_box(
                                    window,
                                    &cam,
                                    [room_w * 0.5, room_d + wt * 0.5, room_h * 0.5],
                                    [room_w + wt * 2.0, wt, room_h],
                                    0.0,
                                    t.bg2,
                                    t.muted,
                                    wall_alpha,
                                    0.8,
                                );
                                paint_3d_box(
                                    window,
                                    &cam,
                                    [-wt * 0.5, room_d * 0.5, room_h * 0.5],
                                    [wt, room_d, room_h],
                                    0.0,
                                    t.bg2,
                                    t.muted,
                                    wall_alpha,
                                    0.8,
                                );
                                paint_3d_box(
                                    window,
                                    &cam,
                                    [room_w + wt * 0.5, room_d * 0.5, room_h * 0.5],
                                    [wt, room_d, room_h],
                                    0.0,
                                    t.bg2,
                                    t.muted,
                                    wall_alpha * 0.7,
                                    0.7,
                                );
                            } else {
                                // 2D CAD Architectural Wall Poche (solid wall thickness + doorway swing arc)
                                let wall_fill = hex_alpha(t.bg2, 0.95);
                                let wall_edge = Some((1.1, hex_alpha(t.muted, 0.9)));
                                let wall_rects = [
                                    // North wall
                                    ([-wt, room_d], [room_w + wt, room_d + wt]),
                                    // West wall
                                    ([-wt, 0.0], [0.0, room_d]),
                                    // East wall
                                    ([room_w, 0.0], [room_w + wt, room_d]),
                                    // South wall left of doorway
                                    ([-wt, -wt], [0.55, 0.0]),
                                    // South wall right of doorway (0.92m opening)
                                    ([1.47, -wt], [room_w + wt, 0.0]),
                                ];
                                for (a, b) in wall_rects {
                                    let poly = [
                                        cam.project([a[0], a[1], 0.0]).0,
                                        cam.project([b[0], a[1], 0.0]).0,
                                        cam.project([b[0], b[1], 0.0]).0,
                                        cam.project([a[0], b[1], 0.0]).0,
                                    ];
                                    paint_filled_poly(window, &poly, wall_fill, wall_edge);
                                }
                                // Door leaf + 90-degree architectural swing arc at (0.55, 0.0)
                                let hinge = cam.project([0.55, 0.0, 0.0]).0;
                                let leaf_tip = cam.project([0.55, 0.92, 0.0]).0;
                                paint_stroke_polyline(window, &[hinge, leaf_tip], 2.0, hex_alpha(t.fg1, 0.7), false);
                                let mut arc_pts = Vec::with_capacity(17);
                                for k in 0..=16 {
                                    let ang = (PI * 0.5) * (k as f32) / 16.0;
                                    arc_pts.push(
                                        cam.project([0.55 + 0.92 * ang.cos(), 0.92 * ang.sin(), 0.0]).0,
                                    );
                                }
                                paint_stroke_polyline(window, &arc_pts, 1.0, hex_alpha(t.muted, 0.65), true);

                                // Architectural dimension callouts (North 4.20 m, West 3.40 m)
                                let n0 = cam.project([0.0, room_d + 0.38, 0.0]).0;
                                let n1 = cam.project([room_w, room_d + 0.38, 0.0]).0;
                                paint_stroke_polyline(window, &[n0, n1], 1.0, hex_alpha(t.muted, 0.55), false);
                                let n_mid = cam.project([room_w * 0.5, room_d + 0.52, 0.0]).0;
                                paint_canvas_pill_label(window, cx, n_mid, "4.20 m".into(), 10.5, hex_alpha(t.fg1, 0.9), hex_alpha(t.bg0_h, 0.85), hex_alpha(t.fg1, 0.12), false);

                                let w0 = cam.project([-0.38, 0.0, 0.0]).0;
                                let w1 = cam.project([-0.38, room_d, 0.0]).0;
                                paint_stroke_polyline(window, &[w0, w1], 1.0, hex_alpha(t.muted, 0.55), false);
                                let w_mid = cam.project([-0.72, room_d * 0.5, 0.0]).0;
                                paint_canvas_pill_label(window, cx, w_mid, "3.40 m".into(), 10.5, hex_alpha(t.fg1, 0.9), hex_alpha(t.bg0_h, 0.85), hex_alpha(t.fg1, 0.12), false);
                            }
                        }

                        // 4. World Origin Axis Triad (0, 0, 0)
                        let orig = cam.project([0.0, 0.0, 0.01]).0;
                        paint_stroke_polyline(window, &[orig, cam.project([0.65, 0.0, 0.01]).0], 1.6, hex_alpha(t.red, 0.7), false);
                        paint_stroke_polyline(window, &[orig, cam.project([0.0, 0.65, 0.01]).0], 1.6, hex_alpha(t.green, 0.7), false);
                        if mode == ViewportProjection::Iso3D {
                            paint_stroke_polyline(window, &[orig, cam.project([0.0, 0.0, 0.65]).0], 1.6, hex_alpha(t.aqua, 0.7), false);
                        }

                        // 5. Depth-sorted 3D Equipment Solids
                        let mut sorted_eq: Vec<(f32, usize)> = scene
                            .equipment
                            .iter()
                            .enumerate()
                            .map(|(i, item)| {
                                let m = &item.model;
                                let (_, d) = cam.project([m.center_x as f32, m.center_y as f32, m.center_z as f32]);
                                (d, i)
                            })
                            .collect();
                        sorted_eq.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

                        let mut new_hits: Vec<ViewportHitTarget> = Vec::new();
                        let mut selected_center: Option<[f32; 3]> = None;
                        let mut deferred_labels: Vec<(Point<Pixels>, String, u32, bool)> = Vec::new();

                        for (_, idx) in sorted_eq {
                            let item = &scene.equipment[idx];
                            let m = &item.model;
                            let is_sel = selected_id.as_deref() == Some(item.asset.id.as_str());
                            let center = [m.center_x as f32, m.center_y as f32, m.center_z as f32];
                            let size = [m.size_x as f32, m.size_y as f32, m.size_z as f32];
                            let yaw_eq = m.yaw_deg as f32;

                            let dom_col = t.domain_hex(&item.asset.asset_category);
                            let fill_col = if show_outage {
                                if protected_set.contains(&item.asset.id) {
                                    t.green
                                } else if offline_set.contains(&item.asset.id) {
                                    t.red
                                } else {
                                    dom_col
                                }
                            } else {
                                dom_col
                            };
                            let edge_col = if is_sel { t.fg0 } else { fill_col };
                            let edge_w = if is_sel { 2.0 } else { 1.1 };

                            // Camera FOV frustum behind camera solid
                            if m.equipment_class == "security_camera" {
                                paint_camera_fov(window, &cam, center, yaw_eq, fill_col);
                            }

                            let (screen_bounds, depth) = if matches!(
                                m.equipment_class.as_str(),
                                "water_heater" | "sump_pump" | "well_pressure_tank"
                            ) {
                                let r = (size[0].min(size[1])) * 0.48;
                                paint_3d_cylinder(
                                    window,
                                    &cam,
                                    center,
                                    r,
                                    size[2],
                                    fill_col,
                                    edge_col,
                                    0.92,
                                    edge_w,
                                )
                            } else {
                                paint_3d_box(
                                    window,
                                    &cam,
                                    center,
                                    size,
                                    yaw_eq,
                                    fill_col,
                                    edge_col,
                                    0.92,
                                    edge_w,
                                )
                            };

                            if is_sel {
                                selected_center = Some(center);
                            }

                            new_hits.push(ViewportHitTarget {
                                asset_id: item.asset.id.clone(),
                                is_pending_ai: false,
                                screen_bounds,
                                depth,
                            });

                            if show_labels {
                                let top_anchor = cam
                                    .project([center[0], center[1], center[2] + size[2] * 0.5 + 0.16])
                                    .0;
                                let short_lbl = short_callout_name(&m.equipment_class, &item.asset.name);
                                deferred_labels.push((top_anchor, short_lbl, fill_col, is_sel));
                            }
                        }

                        // 6. 3D System Connection Conduits & Pipes (`system_edges`)
                        if show_conns {
                            for conn in &scene.connections {
                                if hidden_run_domains.contains(&conn.domain) {
                                    continue;
                                }
                                let col = t.domain_hex(&conn.domain);
                                let is_inferred = conn.verification_tier == "inferred";
                                let pts: Vec<Point<Pixels>> = conn
                                    .points_bldg_z_up
                                    .iter()
                                    .map(|p| cam.project([p[0] as f32, p[1] as f32, p[2] as f32]).0)
                                    .collect();
                                // Outer subtle glow halo
                                paint_stroke_polyline(window, &pts, 4.5, hex_alpha(col, 0.18), false);
                                // Crisp core conduit line
                                paint_stroke_polyline(window, &pts, 1.8, hex_alpha(col, 0.92), is_inferred);
                                // Junction nodes at endpoints & elbows
                                for &pt in &pts {
                                    paint_dot(window, pt, 2.4, hex_alpha(col, 0.95));
                                }
                            }
                        }

                        // 7. Pending AI Detection 3D Wireframe OBBs
                        if show_ai {
                            for det in detections.iter().filter(|d| d.review_status == "pending_review") {
                                let Some(obb_str) = det.obb_3d_json.as_deref() else { continue };
                                let Ok(v) = serde_json::from_str::<serde_json::Value>(obb_str) else { continue };
                                let (Some(c), Some(s)) = (v["center"].as_array(), v["size"].as_array()) else {
                                    continue;
                                };
                                let center = [
                                    c.first().and_then(|x| x.as_f64()).unwrap_or(2.0) as f32,
                                    c.get(1).and_then(|x| x.as_f64()).unwrap_or(1.5) as f32,
                                    c.get(2).and_then(|x| x.as_f64()).unwrap_or(0.5) as f32,
                                ];
                                let sz = [
                                    s.first().and_then(|x| x.as_f64()).unwrap_or(0.45) as f32,
                                    s.get(1).and_then(|x| x.as_f64()).unwrap_or(0.35) as f32,
                                    s.get(2).and_then(|x| x.as_f64()).unwrap_or(0.50) as f32,
                                ];
                                let yaw_d = v["yaw_deg"].as_f64().unwrap_or(0.0) as f32;
                                let corners = build_box_corners(center, sz, yaw_d);
                                let p: Vec<Point<Pixels>> = corners.iter().map(|&pt| cam.project(pt).0).collect();

                                let edges = [
                                    (0, 1), (1, 2), (2, 3), (3, 0),
                                    (4, 5), (5, 6), (6, 7), (7, 4),
                                    (0, 4), (1, 5), (2, 6), (3, 7),
                                ];
                                for (a, b) in edges {
                                    paint_stroke_polyline(window, &[p[a], p[b]], 1.4, hex_alpha(t.yellow, 0.85), true);
                                }

                                // Hit target & AI badge label
                                let mut min_x = f32::INFINITY;
                                let mut min_y = f32::INFINITY;
                                let mut max_x = f32::NEG_INFINITY;
                                let mut max_y = f32::NEG_INFINITY;
                                for &pt in &p {
                                    let x: f32 = pt.x.into();
                                    let y: f32 = pt.y.into();
                                    min_x = min_x.min(x);
                                    min_y = min_y.min(y);
                                    max_x = max_x.max(x);
                                    max_y = max_y.max(y);
                                }
                                new_hits.push(ViewportHitTarget {
                                    asset_id: det.id.clone(),
                                    is_pending_ai: true,
                                    screen_bounds: Bounds {
                                        origin: point(px(min_x - 6.0), px(min_y - 6.0)),
                                        size: gpui::size(px((max_x - min_x + 12.0).max(28.0)), px((max_y - min_y + 12.0).max(28.0))),
                                    },
                                    depth: 99.0,
                                });
                                let top_pt = cam.project([center[0], center[1], center[2] + sz[2] * 0.5 + 0.16]).0;
                                deferred_labels.push((
                                    top_pt,
                                    format!("AI? {}", det.equipment_class.replace('_', " ")),
                                    t.yellow,
                                    false,
                                ));
                            }
                        }

                        // 8. Selected Asset 3D Transform Gizmo
                        if let Some(sc) = selected_center {
                            paint_selection_gizmo(window, &cam, sc, t);
                        }

                        // 9. Crisp Pill Callout Labels painted cleanly on top of all 3D geometry
                        for (anchor, label, accent, is_sel) in deferred_labels {
                            paint_canvas_pill_label(
                                window,
                                cx,
                                point(anchor.x, px(f32::from(anchor.y) - 6.0)),
                                label,
                                if is_sel { 11.0 } else { 10.0 },
                                if is_sel {
                                    hex_alpha(t.fg0, 0.98)
                                } else {
                                    hex_alpha(t.fg1, 0.88)
                                },
                                hex_alpha(t.bg0_h, if is_sel { 0.92 } else { 0.78 }),
                                if is_sel {
                                    hex_alpha(accent, 0.85)
                                } else {
                                    hex_alpha(accent, 0.35)
                                },
                                is_sel,
                            );
                        }

                        *hit_targets.borrow_mut() = new_hits;
                    },
                )
                .size_full(),
            )
            // Floating Top-Center Translucent Glass Viewport Toolbar
            .child(
                div()
                    .absolute()
                    .top(px(14.0))
                    .left(px(14.0))
                    .right(px(14.0))
                    .flex()
                    .items_start()
                    .justify_between()
                    // Left: Projection Presets + Interactive Orbit/Move Tool Switcher
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .h(px(30.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(2.0))
                                    .p(px(3.0))
                                    .rounded(px(8.0))
                                    .bg(hex_alpha(t.bg0, 0.86))
                                    .border_1()
                                    .border_color(hex_alpha(t.fg1, 0.08))
                                    .shadow(card_shadow())
                                    .child(self.vp_seg_btn(
                                        "vp-pbr",
                                        "3D",
                                        self.viewport_mode == ViewportProjection::Pbr3D,
                                        cx.listener(|this, _, _, cx| {
                                            this.set_camera_preset(ViewportProjection::Pbr3D, -24.0, 28.0);
                                            cx.notify();
                                        }),
                                    ))
                                    .child(self.vp_seg_btn(
                                        "vp-iso",
                                        "Iso",
                                        self.viewport_mode == ViewportProjection::Iso3D,
                                        cx.listener(|this, _, _, cx| {
                                            this.set_camera_preset(ViewportProjection::Iso3D, -36.0, 30.0);
                                            cx.notify();
                                        }),
                                    ))
                                    .child(self.vp_seg_btn(
                                        "vp-plan",
                                        "2D",
                                        self.viewport_mode == ViewportProjection::Plan2D,
                                        cx.listener(|this, _, _, cx| {
                                            if this.active_floor_id.is_none() {
                                                // Auto-isolate 1st Floor when entering 2D Plan from All so the roof doesn't cover the floor plan!
                                                if let Some(fl) = this.scene.floors.iter().find(|f| f.id == "fl_main" || f.layer == "architectural") {
                                                    this.active_floor_id = Some(fl.id.clone());
                                                }
                                            }
                                            this.set_camera_preset(ViewportProjection::Plan2D, 0.0, 89.8);
                                            this.status_line = "2D Plan".into();
                                            cx.notify();
                                        }),
                                    )),
                            )
                            // Orbit vs Pan vs Move 3D Manipulation Tool Pill (exact 30px outer / 24px inner height)
                            .child(
                                div()
                                    .h(px(30.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(2.0))
                                    .p(px(3.0))
                                    .rounded(px(8.0))
                                    .bg(hex_alpha(t.bg0, 0.86))
                                    .border_1()
                                    .border_color(hex_alpha(t.fg1, 0.08))
                                    .shadow(card_shadow())
                                    .child(
                                        div()
                                            .id("tool-orbit")
                                            .h(px(24.0))
                                            .px(px(9.0))
                                            .rounded(px(5.5))
                                            .bg(if self.viewport_tool == ViewportTool::Orbit {
                                                rgb(t.bg2)
                                            } else {
                                                hex_alpha(t.bg0, 0.0)
                                            })
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .text_xs()
                                            .text_color(if self.viewport_tool == ViewportTool::Orbit {
                                                rgb(t.fg0)
                                            } else {
                                                rgb(t.muted)
                                            })
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.viewport_tool = ViewportTool::Orbit;
                                                this.status_line = "Orbit mode — drag to rotate camera · hold Shift+Drag to slide equipment".into();
                                                cx.notify();
                                            }))
                                            .child(icon(IconKind::Orbit, 12.0, if self.viewport_tool == ViewportTool::Orbit { t.accent } else { t.muted }))
                                            .child("Orbit"),
                                    )
                                    .child(
                                        div()
                                            .id("tool-pan")
                                            .h(px(24.0))
                                            .px(px(9.0))
                                            .rounded(px(5.5))
                                            .bg(if self.viewport_tool == ViewportTool::Pan {
                                                rgb(t.bg2)
                                            } else {
                                                hex_alpha(t.bg0, 0.0)
                                            })
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .text_xs()
                                            .text_color(if self.viewport_tool == ViewportTool::Pan {
                                                rgb(t.fg0)
                                            } else {
                                                rgb(t.muted)
                                            })
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.viewport_tool = ViewportTool::Pan;
                                                this.status_line = "Pan mode — drag to pan (or Right-Drag / Option+Drag / WASD anytime)".into();
                                                cx.notify();
                                            }))
                                            .child("Pan"),
                                    )
                                    .child(
                                        div()
                                            .id("tool-move")
                                            .h(px(24.0))
                                            .px(px(9.0))
                                            .rounded(px(5.5))
                                            .bg(if self.viewport_tool == ViewportTool::Move {
                                                rgb(t.accent)
                                            } else {
                                                hex_alpha(t.bg0, 0.0)
                                            })
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .text_xs()
                                            .font_weight(if self.viewport_tool == ViewportTool::Move {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if self.viewport_tool == ViewportTool::Move {
                                                rgb(t.bg0_h)
                                            } else {
                                                rgb(t.muted)
                                            })
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.viewport_tool = ViewportTool::Move;
                                                this.status_line = "Move mode — drag any equipment model directly across the 3D floor (2 cm snap)".into();
                                                cx.notify();
                                            }))
                                            .child(icon(IconKind::Move, 12.0, if self.viewport_tool == ViewportTool::Move { t.bg0_h } else { t.muted }))
                                            .child("Move"),
                                    )
                                    .child(
                                        div()
                                            .id("tool-drop-tree")
                                            .h(px(24.0))
                                            .px(px(9.0))
                                            .rounded(px(5.5))
                                            .bg(if self.viewport_tool == ViewportTool::DropTree {
                                                rgb(t.green)
                                            } else {
                                                hex_alpha(t.bg0, 0.0)
                                            })
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .text_xs()
                                            .font_weight(if self.viewport_tool == ViewportTool::DropTree {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if self.viewport_tool == ViewportTool::DropTree {
                                                rgb(t.bg0_h)
                                            } else {
                                                rgb(t.muted)
                                            })
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.viewport_tool = if this.viewport_tool == ViewportTool::DropTree {
                                                    ViewportTool::Orbit
                                                } else {
                                                    ViewportTool::DropTree
                                                };
                                                this.status_line = if this.viewport_tool == ViewportTool::DropTree {
                                                    "Plant Tree tool ON — click anywhere on the 3D yard to drop a selectable 4-season tree".into()
                                                } else {
                                                    "Orbit mode".into()
                                                };
                                                cx.notify();
                                            }))
                                            .child("+ Tree"),
                                    ),
                            )
                            .when(self.viewport_tool == ViewportTool::DropTree, |d| {
                                let cur_sp = sentinel_twin::tree_catalog::lookup_tree_species(&self.drop_tree_species)
                                    .map(|s| s.display_name)
                                    .unwrap_or("Pitch Pine");
                                d.child(
                                    div()
                                        .h(px(30.0))
                                        .px(px(8.0))
                                        .rounded(px(8.0))
                                        .bg(hex_alpha(t.bg0, 0.88))
                                        .border_1()
                                        .border_color(hex_alpha(t.green, 0.45))
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .id("drop-tree-cycle-sp")
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(t.green))
                                                .cursor_pointer()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    let all = sentinel_twin::tree_catalog::TREE_SPECIES;
                                                    let cur_idx = all.iter().position(|s| s.id == this.drop_tree_species).unwrap_or(0);
                                                    let next = &all[(cur_idx + 1) % all.len()];
                                                    this.drop_tree_species = next.id.to_string();
                                                    cx.notify();
                                                }))
                                                .child(format!("{cur_sp} ↻")),
                                        )
                                        .child(
                                            div()
                                                .id("drop-tree-toggle-stage")
                                                .px(px(6.0))
                                                .py(px(2.0))
                                                .rounded(px(5.0))
                                                .bg(rgb(t.bg1))
                                                .text_xs()
                                                .text_color(rgb(t.fg0))
                                                .cursor_pointer()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.drop_tree_sapling = !this.drop_tree_sapling;
                                                    cx.notify();
                                                }))
                                                .child(if self.drop_tree_sapling { "Sapling" } else { "Mature" }),
                                        ),
                                )
                            })
                            // Undo pill with real physical keycaps (exact 30px height)
                            .when(!self.undo_stack.is_empty(), |d| {
                                d.child(
                                    div()
                                        .id("vp-undo-btn")
                                        .h(px(30.0))
                                        .px(px(9.0))
                                        .rounded(px(8.0))
                                        .bg(hex_alpha(t.bg0, 0.86))
                                        .border_1()
                                        .border_color(hex_alpha(t.fg1, 0.08))
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .text_xs()
                                        .text_color(rgb(t.fg1))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(t.bg1)).text_color(rgb(t.fg0)))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.undo_last_action();
                                            cx.notify();
                                        }))
                                        .child("Undo")
                                        .child(keycap_shortcut(t, "⌘Z")),
                                )
                            })
                            .when(!self.redo_stack.is_empty(), |bar| {
                                bar.child(
                                    div()
                                        .id("btn-vp-redo")
                                        .h(px(30.0))
                                        .px(px(9.0))
                                        .rounded(px(8.0))
                                        .bg(hex_alpha(t.bg0, 0.86))
                                        .border_1()
                                        .border_color(hex_alpha(t.fg1, 0.08))
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .text_xs()
                                        .text_color(rgb(t.fg1))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(t.bg1)).text_color(rgb(t.fg0)))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.redo_last_action();
                                            cx.notify();
                                        }))
                                        .child("Redo")
                                        .child(keycap_shortcut(t, "⇧⌘Z")),
                                )
                            }),
                    )
                    // Right: Minimal Frosted Layer Bar (+ per-domain MEP sub-bar when MEP is ON)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_end()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .h(px(30.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(2.0))
                                    .p(px(3.0))
                                    .rounded(px(8.0))
                                    .bg(hex_alpha(t.bg0, 0.86))
                                    .border_1()
                                    .border_color(hex_alpha(t.fg1, 0.08))
                                    .shadow(card_shadow())
                                    .child(self.vp_layer_chip(
                                        "lyr-night",
                                        if self.night_mode { "Night" } else { "Day" },
                                        self.night_mode,
                                        t.accent,
                                        cx.listener(|this, _, _, cx| {
                                            this.night_mode = !this.night_mode;
                                            this.status_line = if this.night_mode {
                                                "Night / Dusk Glow mode ON (press N for Day)".into()
                                            } else {
                                                "Daylight architectural mode ON (press N for Night)".into()
                                            };
                                            cx.notify();
                                        }),
                                    ))
                                    .child(self.vp_layer_chip(
                                        "lyr-season",
                                        match self.seasonal_mode {
                                            crate::state::SeasonalFilterMode::All => "All",
                                            crate::state::SeasonalFilterMode::Spring => "Spring",
                                            crate::state::SeasonalFilterMode::Summer => "Summer",
                                            crate::state::SeasonalFilterMode::Autumn => "Autumn",
                                            crate::state::SeasonalFilterMode::Winter => "Winter",
                                            crate::state::SeasonalFilterMode::Off => "No Decor",
                                        },
                                        self.seasonal_mode != crate::state::SeasonalFilterMode::All,
                                        t.accent,
                                        cx.listener(|this, _, _, cx| {
                                            this.seasonal_mode = this.seasonal_mode.next();
                                            this.status_line = format!(
                                                "Seasonal display → {}",
                                                this.seasonal_mode.label()
                                            );
                                            cx.notify();
                                        }),
                                    ))
                                    .child(self.vp_layer_chip(
                                        "lyr-sun",
                                        if self.sun_sim_enabled { "Sun ON" } else { "Sun" },
                                        self.sun_sim_enabled,
                                        t.yellow,
                                        cx.listener(|this, _, _, cx| {
                                            this.sun_sim_enabled = !this.sun_sim_enabled;
                                            this.status_line = if this.sun_sim_enabled {
                                                format!("Live Solar Shadow Simulator ON ({:.1}h)", this.sun_hour)
                                            } else {
                                                "Studio architectural key light".into()
                                            };
                                            cx.notify();
                                        }),
                                    ))
                                    .child(self.vp_layer_chip(
                                        "lyr-wifi",
                                        if self.show_wifi_heatmap {
                                            if self.wifi_band_ghz < 3.0 { "WiFi 2.4" } else if self.wifi_band_ghz < 5.5 { "WiFi 5G" } else { "WiFi 6G" }
                                        } else {
                                            "WiFi"
                                        },
                                        self.show_wifi_heatmap,
                                        t.green,
                                        cx.listener(|this, _, _, cx| {
                                            if !this.show_wifi_heatmap {
                                                this.show_wifi_heatmap = true;
                                                this.wifi_band_ghz = 5.0;
                                            } else if this.wifi_band_ghz < 3.0 {
                                                this.show_wifi_heatmap = false;
                                            } else if this.wifi_band_ghz < 5.5 {
                                                this.wifi_band_ghz = 6.0;
                                            } else {
                                                this.wifi_band_ghz = 2.4;
                                            }
                                            cx.notify();
                                        }),
                                    ))
                                    .child(self.vp_layer_chip(
                                        "lyr-gps",
                                        "GPS",
                                        self.show_gps_overlay,
                                        t.aqua,
                                        cx.listener(|this, _, _, cx| {
                                            this.show_gps_overlay = !this.show_gps_overlay;
                                            this.status_line = format!(
                                                "iPhone GPS overlay {} ({} tracks, {} pins)",
                                                if this.show_gps_overlay { "ON" } else { "OFF" },
                                                this.gps_tracks.len(),
                                                this.gps_pins.len()
                                            );
                                            cx.notify();
                                        }),
                                    ))
                                    .child(self.vp_layer_chip(
                                        "lyr-events",
                                        "Santa",
                                        self.active_event_id.is_some(),
                                        t.red,
                                        cx.listener(|this, _, _, cx| {
                                            if this.active_event_id.is_some() {
                                                this.activate_event(None, cx);
                                            } else {
                                                let first = this.available_events.first().map(|e| e.event_id.clone());
                                                this.activate_event(first, cx);
                                            }
                                            cx.notify();
                                        }),
                                    ))
                                    .child(self.vp_layer_chip(
                                        "lyr-walls",
                                        "Walls",
                                        self.show_walls_layer,
                                        t.fg1,
                                        cx.listener(|this, _, _, cx| {
                                            this.show_walls_layer = !this.show_walls_layer;
                                            cx.notify();
                                        }),
                                    ))
                                    .child(self.vp_layer_chip(
                                        "lyr-runs",
                                        "MEP",
                                        self.show_connections_layer,
                                        t.aqua,
                                        cx.listener(|this, _, _, cx| {
                                            this.show_connections_layer = !this.show_connections_layer;
                                            cx.notify();
                                        }),
                                    ))
                                    .child(self.vp_layer_chip(
                                        "lyr-cameras",
                                        "Pins",
                                        self.show_cameras_layer,
                                        t.accent,
                                        cx.listener(|this, _, _, cx| {
                                            this.show_cameras_layer = !this.show_cameras_layer;
                                            cx.notify();
                                        }),
                                    ))
                                    .child(self.vp_layer_chip(
                                        "lyr-labels",
                                        "Labels",
                                        self.show_labels_layer,
                                        t.fg0,
                                        cx.listener(|this, _, _, cx| {
                                            this.show_labels_layer = !this.show_labels_layer;
                                            cx.notify();
                                        }),
                                    ))
                                    .when(self.show_outage_overlay, |d| {
                                        d.child(self.vp_layer_chip(
                                            "lyr-outage",
                                            "Outage",
                                            true,
                                            t.red,
                                            cx.listener(|this, _, _, cx| {
                                                this.show_outage_overlay = false;
                                                cx.notify();
                                            }),
                                        ))
                                    }),
                            )
                            .when(self.show_connections_layer, |col| {
                                col.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(3.0))
                                        .p(px(2.5))
                                        .rounded(px(7.0))
                                        .bg(hex_alpha(t.bg0, 0.86))
                                        .border_1()
                                        .border_color(hex_alpha(t.fg1, 0.08))
                                        .child(self.vp_layer_chip(
                                            "wire-elec",
                                            "Elec",
                                            !self.hidden_run_domains.contains("electrical"),
                                            t.domain_hex("electrical"),
                                            cx.listener(|this, _, _, cx| {
                                                this.toggle_run_domain("electrical");
                                                cx.notify();
                                            }),
                                        ))
                                        .child(self.vp_layer_chip(
                                            "wire-plmb",
                                            "Plmb",
                                            !self.hidden_run_domains.contains("plumbing"),
                                            t.domain_hex("plumbing"),
                                            cx.listener(|this, _, _, cx| {
                                                this.toggle_run_domain("plumbing");
                                                cx.notify();
                                            }),
                                        ))
                                        .child(self.vp_layer_chip(
                                            "wire-net",
                                            "Net",
                                            !self.hidden_run_domains.contains("networking"),
                                            t.domain_hex("networking"),
                                            cx.listener(|this, _, _, cx| {
                                                this.toggle_run_domain("networking");
                                                cx.notify();
                                            }),
                                        ))
                                        .child(self.vp_layer_chip(
                                            "wire-site",
                                            "Site",
                                            !self.hidden_run_domains.contains("environmental"),
                                            t.domain_hex("environmental"),
                                            cx.listener(|this, _, _, cx| {
                                                this.toggle_run_domain("environmental");
                                                cx.notify();
                                            }),
                                        )),
                                )
                            })
                            .when(self.sun_sim_enabled, |col| {
                                let hr = self.sun_hour;
                                col.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .p(px(3.0))
                                        .rounded(px(7.0))
                                        .bg(hex_alpha(t.bg0, 0.88))
                                        .border_1()
                                        .border_color(hex_alpha(t.yellow, 0.35))
                                        .children([
                                            (7.5_f32, "7:30a"),
                                            (10.0_f32, "10a"),
                                            (12.5_f32, "12:30p"),
                                            (15.5_f32, "3:30p"),
                                            (18.0_f32, "6p"),
                                        ].into_iter().enumerate().map(|(i, (val, lbl))| {
                                            let active = (hr - val).abs() < 0.75;
                                            div()
                                                .id(("sun-hr", i))
                                                .px(px(6.0))
                                                .py(px(2.0))
                                                .rounded(px(5.0))
                                                .bg(if active { rgb(t.yellow) } else { hex_alpha(t.bg1, 0.6) })
                                                .text_xs()
                                                .text_color(if active { rgb(t.bg0_h) } else { rgb(t.fg1) })
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.sun_hour = val;
                                                    cx.notify();
                                                }))
                                                .child(lbl)
                                        })),
                                )
                            }),
                    ),
            )
            // Floating Santa Tracker & Seasonal Events Playback / MP4 Clip Recorder Bar
            .when_some(self.active_event().cloned(), |d, ev| {
                let pct = if ev.duration_s > 0.1 {
                    (self.event_time_s / ev.duration_s * 100.0).clamp(0.0, 100.0)
                } else {
                    0.0
                };
                let events_list = self.available_events.clone();
                let active_id = ev.event_id.clone();
                d.child(
                    div()
                        .absolute()
                        .bottom(px(96.0))
                        .left(px(14.0))
                        .right(px(14.0))
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .px(px(12.0))
                                .py(px(8.0))
                                .rounded(px(12.0))
                                .bg(hex_alpha(t.bg0_h, 0.92))
                                .border_1()
                                .border_color(hex_alpha(t.accent, 0.45))
                                .shadow(card_shadow())
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .children(events_list.into_iter().enumerate().map(|(i, item)| {
                                            let sel = item.event_id == active_id;
                                            let eid = item.event_id.clone();
                                            div()
                                                .id(("ev-pick", i))
                                                .px(px(8.0))
                                                .py(px(3.0))
                                                .rounded(px(6.0))
                                                .bg(if sel { rgb(t.accent) } else { rgb(t.bg1) })
                                                .text_xs()
                                                .font_weight(if sel { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                                .text_color(if sel { rgb(t.bg0_h) } else { rgb(t.fg1) })
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.activate_event(Some(eid.clone()), cx);
                                                    cx.notify();
                                                }))
                                                .child(item.title)
                                        })),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .id("ev-play-pause")
                                                .px(px(10.0))
                                                .py(px(4.0))
                                                .rounded(px(6.0))
                                                .bg(rgb(t.green))
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(t.bg0_h))
                                                .cursor_pointer()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.toggle_event_playback(cx);
                                                    cx.notify();
                                                }))
                                                .child(if self.event_playing { "Pause" } else { "Play" }),
                                        )
                                        .child(
                                            div()
                                                .w(px(220.0))
                                                .h(px(6.0))
                                                .rounded(px(3.0))
                                                .bg(rgb(t.bg2))
                                                .overflow_hidden()
                                                .child(
                                                    div()
                                                        .h_full()
                                                        .w(relative(pct / 100.0))
                                                        .bg(rgb(t.accent)),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(t.fg1))
                                                .child(format!("{:.1}s / {:.0}s", self.event_time_s, ev.duration_s)),
                                        )
                                        .child(
                                            div()
                                                .id("ev-export-clip")
                                                .px(px(10.0))
                                                .py(px(4.0))
                                                .rounded(px(6.0))
                                                .bg(if self.event_clip_busy { rgb(t.bg2) } else { rgb(t.accent) })
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(if self.event_clip_busy { rgb(t.muted) } else { rgb(t.bg0_h) })
                                                .cursor_pointer()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.export_active_event_clip(cx);
                                                    cx.notify();
                                                }))
                                                .child(if self.event_clip_busy { "Rendering MP4…" } else { "Export MP4 Clip" }),
                                        )
                                        .child(
                                            div()
                                                .id("ev-close")
                                                .px(px(7.0))
                                                .py(px(4.0))
                                                .rounded(px(6.0))
                                                .bg(rgb(t.bg1))
                                                .text_xs()
                                                .text_color(rgb(t.muted))
                                                .cursor_pointer()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.activate_event(None, cx);
                                                    cx.notify();
                                                }))
                                                .child("✕"),
                                        ),
                                ),
                        ),
                )
            })
            // Floating Camera Viewpoints Strip (one-click curated inspection perspectives!)
            .when(!bar_viewpoints.is_empty(), |d| {
                let active_vp = self.active_viewpoint_id.clone();
                let has_focus = self.cam_target_world.is_some();
                d.child(
                    div()
                        .absolute()
                        .bottom(px(56.0))
                        .left(px(14.0))
                        .right(px(14.0))
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(3.0))
                                .p(px(3.0))
                                .rounded(px(9.0))
                                .bg(hex_alpha(t.bg0, 0.88))
                                .border_1()
                                .border_color(hex_alpha(t.fg1, 0.10))
                                .shadow(card_shadow())
                                .children(bar_viewpoints.into_iter().enumerate().map(|(vi, vp)| {
                                    let is_on = active_vp.as_deref() == Some(vp.id);
                                    let vp_clone = vp.clone();
                                    div()
                                        .id(("cam-vp-pill", vi))
                                        .px(px(8.5))
                                        .py(px(3.5))
                                        .rounded(px(6.0))
                                        .bg(if is_on {
                                            rgb(t.accent)
                                        } else {
                                            hex_alpha(t.bg0, 0.0)
                                        })
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .text_xs()
                                        .font_weight(if is_on {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if is_on {
                                            rgb(t.bg0_h)
                                        } else {
                                            rgb(t.fg1)
                                        })
                                        .cursor_pointer()
                                        .hover(|s| {
                                            if is_on {
                                                s
                                            } else {
                                                s.bg(rgb(t.bg1)).text_color(rgb(t.fg0))
                                            }
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.apply_camera_viewpoint(&vp_clone);
                                            cx.notify();
                                        }))
                                        .child(format!("◎ {}", vp.label))
                                }))
                                .when(has_focus, |strip| {
                                    strip.child(
                                        div()
                                            .id("cam-vp-overview")
                                            .px(px(8.0))
                                            .py(px(3.5))
                                            .rounded(px(6.0))
                                            .bg(hex_alpha(t.bg2, 0.75))
                                            .text_xs()
                                            .text_color(rgb(t.fg1))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgb(t.bg2)).text_color(rgb(t.fg0)))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let cur_fl = this.active_floor_id.clone();
                                                this.isolate_floor(cur_fl);
                                                cx.notify();
                                            }))
                                            .child("✕"),
                                    )
                                }),
                        ),
                )
            })
            // Floating Bottom-Left Camera Telemetry HUD + Scale Indicator
            .child(
                div()
                    .absolute()
                    .bottom(px(14.0))
                    .left(px(14.0))
                    .right(px(14.0))
                    .flex()
                    .items_end()
                    .justify_between()
                    .child(
                        div()
                            .h(px(30.0))
                            .px(px(10.0))
                            .rounded(px(8.0))
                            .bg(hex_alpha(t.bg0, 0.86))
                            .border_1()
                            .border_color(hex_alpha(t.fg1, 0.08))
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .text_xs()
                            .text_color(rgb(t.muted))
                            .child(format!(
                                "{} · {:.0}%",
                                match self.viewport_mode {
                                    ViewportProjection::Pbr3D => "PBR",
                                    ViewportProjection::Iso3D => "Iso",
                                    ViewportProjection::Plan2D => "2D",
                                },
                                self.cam_zoom * 100.0
                            )),
                    )
                    // Floating Center Onion-Peel Layer Switcher Pills (All | Exterior | Frame | 1st Floor | Lower | Site)
                    .when(!self.scene.floors.is_empty(), |d| {
                        let mut floors = self.scene.floors.clone();
                        let onion_rank = |id: &str| match id {
                            "fl_exterior" => 0,
                            "fl_framing" => 1,
                            "fl_main" => 2,
                            "fl_lower" => 3,
                            "fl_site" => 4,
                            _ => 5,
                        };
                        floors.sort_by_key(|f| onion_rank(&f.id));
                        let active_fl = self.active_floor_id.clone();
                        d.child(
                            div()
                                .h(px(30.0))
                                .flex()
                                .items_center()
                                .gap(px(2.0))
                                .p(px(3.0))
                                .rounded(px(8.0))
                                .bg(hex_alpha(t.bg0, 0.86))
                                .border_1()
                                .border_color(hex_alpha(t.fg1, 0.08))
                                .shadow(card_shadow())
                                .child(
                                    div()
                                        .id("fl-pill-all")
                                        .h(px(24.0))
                                        .px(px(9.0))
                                        .rounded(px(5.5))
                                        .bg(if active_fl.is_none() {
                                            rgb(t.bg2)
                                        } else {
                                            hex_alpha(t.bg0, 0.0)
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_xs()
                                        .font_weight(if active_fl.is_none() {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if active_fl.is_none() {
                                            rgb(t.fg0)
                                        } else {
                                            rgb(t.muted)
                                        })
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(rgb(t.fg0)))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.isolate_floor(None);
                                            cx.notify();
                                        }))
                                        .child("All"),
                                )
                                .children(floors.into_iter().enumerate().map(|(fi, fl)| {
                                    let is_on = active_fl.as_deref() == Some(fl.id.as_str());
                                    let fid = fl.id.clone();
                                    div()
                                        .id(("fl-pill", fi))
                                        .h(px(24.0))
                                        .px(px(9.0))
                                        .rounded(px(5.5))
                                        .bg(if is_on {
                                            rgb(t.bg2)
                                        } else {
                                            hex_alpha(t.bg0, 0.0)
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_xs()
                                        .font_weight(if is_on {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if is_on {
                                            rgb(t.fg0)
                                        } else {
                                            rgb(t.muted)
                                        })
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(rgb(t.fg0)))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.isolate_floor(Some(fid.clone()));
                                            cx.notify();
                                        }))
                                        .child(fl.name)
                                })),
                        )
                    })
                    .child(
                        div()
                            .h(px(30.0))
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .p(px(3.0))
                            .rounded(px(8.0))
                            .bg(hex_alpha(t.bg0, 0.86))
                            .border_1()
                            .border_color(hex_alpha(t.fg1, 0.08))
                            .child(
                                div()
                                    .id("vp-zoom-out")
                                    .h(px(24.0))
                                    .w(px(24.0))
                                    .rounded(px(5.5))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_xs()
                                    .text_color(rgb(t.fg1))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(t.bg1)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.zoom_camera_by_factor(0.76);
                                        cx.notify();
                                    }))
                                    .child("−"),
                            )
                            .child(
                                div()
                                    .id("vp-zoom-reset")
                                    .h(px(24.0))
                                    .px(px(8.0))
                                    .rounded(px(5.5))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_xs()
                                    .text_color(rgb(t.muted))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(t.bg1)).text_color(rgb(t.fg0)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_camera_preset(
                                            this.viewport_mode,
                                            if this.viewport_mode == ViewportProjection::Plan2D { 0.0 } else { -36.0 },
                                            match this.viewport_mode {
                                                ViewportProjection::Pbr3D => 28.0,
                                                ViewportProjection::Iso3D => 30.0,
                                                ViewportProjection::Plan2D => 90.0,
                                            },
                                        );
                                        cx.notify();
                                    }))
                                    .child("Reset"),
                            )
                            .child(
                                div()
                                    .id("vp-zoom-in")
                                    .h(px(24.0))
                                    .w(px(24.0))
                                    .rounded(px(5.5))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_xs()
                                    .text_color(rgb(t.fg1))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(t.bg1)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.zoom_camera_by_factor(1.32);
                                        cx.notify();
                                    }))
                                    .child("+"),
                            ),
                    ),
            )
    }

    fn vp_seg_btn(
        &self,
        id: &'static str,
        label: &'static str,
        active: bool,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        let t = self.theme;
        div()
            .id(id)
            .h(px(24.0))
            .px(px(9.0))
            .rounded(px(5.5))
            .bg(if active {
                hex_alpha(t.bg2, 0.95)
            } else {
                hex_alpha(t.bg0, 0.0)
            })
            .flex()
            .items_center()
            .justify_center()
            .text_xs()
            .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
            .text_color(if active { rgb(t.fg0) } else { rgb(t.muted) })
            .cursor_pointer()
            .hover(|s| s.text_color(rgb(t.fg0)))
            .on_click(on_click)
            .child(label)
    }

    fn vp_layer_chip(
        &self,
        id: &'static str,
        label: &'static str,
        active: bool,
        dot_hex: u32,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        let t = self.theme;
        div()
            .id(id)
            .h(px(24.0))
            .px(px(8.5))
            .rounded(px(5.5))
            .bg(if active {
                hex_alpha(t.bg1, 0.95)
            } else {
                hex_alpha(t.bg0, 0.0)
            })
            .flex()
            .items_center()
            .gap(px(5.0))
            .text_xs()
            .text_color(if active { rgb(t.fg0) } else { rgb(t.muted) })
            .cursor_pointer()
            .hover(|s| s.bg(hex_alpha(t.bg1, 0.6)))
            .on_click(on_click)
            .when(active, |d| {
                d.child(div().size(px(5.5)).rounded(px(99.0)).bg(rgb(dot_hex)))
            })
            .child(label)
    }
}
