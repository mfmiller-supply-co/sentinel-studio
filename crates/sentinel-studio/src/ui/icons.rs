use std::f32::consts::PI;

use gpui::*;

use crate::ui::viewport::hex_alpha;

#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IconKind {
    Cube,
    Zap,
    Sparkles,
    Compass,
    Smartphone,
    Upload,
    Eye,
    EyeOff,
    Move,
    Orbit,
    Droplet,
    Wind,
    Wifi,
    Camera,
    Plus,
    Trash,
    Check,
    Sliders,
    Layers,
    Folder,
    Pencil,
    ExternalLink,
    Refresh,
}

/// Renders a razor-sharp stroked vector icon directly on Metal GPU via GPUI `canvas()` + `PathBuilder`.
pub fn icon(kind: IconKind, size_px: f32, color_hex: u32) -> impl IntoElement {
    let col = hex_alpha(color_hex, 0.95);
    div()
        .w(px(size_px))
        .h(px(size_px))
        .flex_shrink_0()
        .child(
            canvas(
                |_bounds, _window, _cx| (),
                move |bounds, _, window, _cx| {
                    let ox: f32 = bounds.origin.x.into();
                    let oy: f32 = bounds.origin.y.into();
                    let s: f32 = bounds.size.width.into();
                    let p = |nx: f32, ny: f32| point(px(ox + nx * s), px(oy + ny * s));
                    let stroke_w = (s * 0.11).clamp(1.2, 1.8);

                    let draw_poly = |window: &mut Window, pts: &[Point<Pixels>], closed: bool| {
                        if pts.len() < 2 {
                            return;
                        }
                        let mut pb = PathBuilder::stroke(px(stroke_w));
                        pb.move_to(pts[0]);
                        for &pt in &pts[1..] {
                            pb.line_to(pt);
                        }
                        if closed {
                            pb.close();
                        }
                        if let Ok(path) = pb.build() {
                            window.paint_path(path, col);
                        }
                    };

                    let draw_circle = |window: &mut Window, cx: f32, cy: f32, r: f32| {
                        let mut pts = Vec::with_capacity(17);
                        for i in 0..=16 {
                            let a = 2.0 * PI * (i as f32) / 16.0;
                            pts.push(p(cx + r * a.cos(), cy + r * a.sin()));
                        }
                        draw_poly(window, &pts, false);
                    };

                    match kind {
                        IconKind::Cube => {
                            // Isometric 3D cube outline + inner Y edges
                            draw_poly(
                                window,
                                &[p(0.50, 0.10), p(0.86, 0.30), p(0.86, 0.70), p(0.50, 0.90), p(0.14, 0.70), p(0.14, 0.30)],
                                true,
                            );
                            draw_poly(window, &[p(0.14, 0.30), p(0.50, 0.50), p(0.86, 0.30)], false);
                            draw_poly(window, &[p(0.50, 0.50), p(0.50, 0.90)], false);
                        }
                        IconKind::Zap => {
                            draw_poly(
                                window,
                                &[p(0.56, 0.10), p(0.20, 0.54), p(0.50, 0.54), p(0.44, 0.90), p(0.80, 0.46), p(0.50, 0.46)],
                                true,
                            );
                        }
                        IconKind::Sparkles => {
                            draw_poly(
                                window,
                                &[p(0.45, 0.12), p(0.55, 0.42), p(0.85, 0.50), p(0.55, 0.58), p(0.45, 0.88), p(0.35, 0.58), p(0.10, 0.50), p(0.35, 0.42)],
                                true,
                            );
                            draw_poly(window, &[p(0.78, 0.14), p(0.78, 0.28)], false);
                            draw_poly(window, &[p(0.71, 0.21), p(0.85, 0.21)], false);
                        }
                        IconKind::Compass => {
                            draw_circle(window, 0.50, 0.50, 0.38);
                            draw_poly(window, &[p(0.65, 0.35), p(0.56, 0.56), p(0.35, 0.65), p(0.44, 0.44)], true);
                        }
                        IconKind::Smartphone => {
                            draw_poly(window, &[p(0.26, 0.10), p(0.74, 0.10), p(0.74, 0.90), p(0.26, 0.90)], true);
                            draw_poly(window, &[p(0.44, 0.78), p(0.56, 0.78)], false);
                        }
                        IconKind::Upload => {
                            draw_poly(window, &[p(0.50, 0.66), p(0.50, 0.18)], false);
                            draw_poly(window, &[p(0.30, 0.36), p(0.50, 0.18), p(0.70, 0.36)], false);
                            draw_poly(window, &[p(0.16, 0.66), p(0.16, 0.84), p(0.84, 0.84), p(0.84, 0.66)], false);
                        }
                        IconKind::Eye => {
                            draw_poly(window, &[p(0.10, 0.50), p(0.30, 0.26), p(0.70, 0.26), p(0.90, 0.50), p(0.70, 0.74), p(0.30, 0.74)], true);
                            draw_circle(window, 0.50, 0.50, 0.12);
                        }
                        IconKind::EyeOff => {
                            draw_poly(window, &[p(0.12, 0.50), p(0.32, 0.28), p(0.68, 0.28), p(0.88, 0.50)], false);
                            draw_poly(window, &[p(0.16, 0.16), p(0.84, 0.84)], false);
                        }
                        IconKind::Move => {
                            draw_poly(window, &[p(0.50, 0.14), p(0.50, 0.86)], false);
                            draw_poly(window, &[p(0.14, 0.50), p(0.86, 0.50)], false);
                            draw_poly(window, &[p(0.38, 0.24), p(0.50, 0.14), p(0.62, 0.24)], false);
                            draw_poly(window, &[p(0.38, 0.76), p(0.50, 0.86), p(0.62, 0.76)], false);
                            draw_poly(window, &[p(0.24, 0.38), p(0.14, 0.50), p(0.24, 0.62)], false);
                            draw_poly(window, &[p(0.76, 0.38), p(0.86, 0.50), p(0.76, 0.62)], false);
                        }
                        IconKind::Orbit => {
                            draw_circle(window, 0.50, 0.50, 0.14);
                            let mut pts = Vec::with_capacity(17);
                            for i in 0..=16 {
                                let a = 2.0 * PI * (i as f32) / 16.0;
                                pts.push(p(0.50 + 0.40 * a.cos(), 0.50 + 0.22 * a.sin()));
                            }
                            draw_poly(window, &pts, false);
                        }
                        IconKind::Droplet => {
                            draw_poly(
                                window,
                                &[p(0.50, 0.12), p(0.76, 0.54), p(0.72, 0.76), p(0.50, 0.88), p(0.28, 0.76), p(0.24, 0.54)],
                                true,
                            );
                        }
                        IconKind::Wind => {
                            draw_poly(window, &[p(0.12, 0.36), p(0.76, 0.36), p(0.84, 0.28), p(0.76, 0.20)], false);
                            draw_poly(window, &[p(0.12, 0.56), p(0.84, 0.56)], false);
                            draw_poly(window, &[p(0.12, 0.76), p(0.64, 0.76), p(0.72, 0.84)], false);
                        }
                        IconKind::Wifi => {
                            draw_poly(window, &[p(0.14, 0.36), p(0.50, 0.20), p(0.86, 0.36)], false);
                            draw_poly(window, &[p(0.26, 0.54), p(0.50, 0.42), p(0.74, 0.54)], false);
                            draw_circle(window, 0.50, 0.74, 0.06);
                        }
                        IconKind::Camera => {
                            draw_poly(window, &[p(0.12, 0.30), p(0.88, 0.30), p(0.88, 0.80), p(0.12, 0.80)], true);
                            draw_circle(window, 0.50, 0.55, 0.14);
                        }
                        IconKind::Plus => {
                            draw_poly(window, &[p(0.50, 0.20), p(0.50, 0.80)], false);
                            draw_poly(window, &[p(0.20, 0.50), p(0.80, 0.50)], false);
                        }
                        IconKind::Trash => {
                            draw_poly(window, &[p(0.20, 0.26), p(0.80, 0.26)], false);
                            draw_poly(window, &[p(0.36, 0.26), p(0.36, 0.16), p(0.64, 0.16), p(0.64, 0.26)], false);
                            draw_poly(window, &[p(0.28, 0.26), p(0.32, 0.84), p(0.68, 0.84), p(0.72, 0.26)], false);
                        }
                        IconKind::Check => {
                            draw_poly(window, &[p(0.18, 0.52), p(0.42, 0.76), p(0.84, 0.26)], false);
                        }
                        IconKind::Sliders => {
                            draw_poly(window, &[p(0.16, 0.28), p(0.84, 0.28)], false);
                            draw_circle(window, 0.38, 0.28, 0.08);
                            draw_poly(window, &[p(0.16, 0.54), p(0.84, 0.54)], false);
                            draw_circle(window, 0.66, 0.54, 0.08);
                            draw_poly(window, &[p(0.16, 0.80), p(0.84, 0.80)], false);
                            draw_circle(window, 0.44, 0.80, 0.08);
                        }
                        IconKind::Layers => {
                            draw_poly(window, &[p(0.50, 0.14), p(0.86, 0.34), p(0.50, 0.54), p(0.14, 0.34)], true);
                            draw_poly(window, &[p(0.14, 0.56), p(0.50, 0.76), p(0.86, 0.56)], false);
                            draw_poly(window, &[p(0.14, 0.72), p(0.50, 0.90), p(0.86, 0.72)], false);
                        }
                        IconKind::Folder => {
                            draw_poly(window, &[p(0.12, 0.22), p(0.42, 0.22), p(0.52, 0.32), p(0.88, 0.32), p(0.88, 0.80), p(0.12, 0.80)], true);
                        }
                        IconKind::Pencil => {
                            draw_poly(window, &[p(0.20, 0.80), p(0.26, 0.56), p(0.68, 0.14), p(0.86, 0.32), p(0.44, 0.74)], true);
                        }
                        IconKind::ExternalLink => {
                            draw_poly(window, &[p(0.54, 0.18), p(0.84, 0.18), p(0.84, 0.48)], false);
                            draw_poly(window, &[p(0.44, 0.58), p(0.84, 0.18)], false);
                            draw_poly(window, &[p(0.76, 0.62), p(0.76, 0.84), p(0.18, 0.84), p(0.18, 0.26), p(0.40, 0.26)], false);
                        }
                        IconKind::Refresh => {
                            let mut pts = Vec::with_capacity(14);
                            for i in 0..=12 {
                                let a = -0.3 + 1.65 * PI * (i as f32) / 12.0;
                                pts.push(p(0.50 + 0.32 * a.cos(), 0.50 + 0.32 * a.sin()));
                            }
                            draw_poly(window, &pts, false);
                            draw_poly(window, &[p(0.68, 0.16), p(0.82, 0.32), p(0.64, 0.36)], false);
                        }
                    }
                },
            )
            .size_full(),
        )
}

pub fn domain_icon(domain: &str) -> IconKind {
    match domain {
        "electrical" => IconKind::Zap,
        "plumbing" => IconKind::Droplet,
        "hvac" => IconKind::Wind,
        "networking" => IconKind::Wifi,
        "security" => IconKind::Camera,
        _ => IconKind::Cube,
    }
}
