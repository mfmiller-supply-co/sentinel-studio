use gpui::prelude::FluentBuilder;
use gpui::*;

use crate::state::{ActiveTextField, BlueprintToolMode, SentinelStudioView};
use crate::ui::viewport::hex_alpha;
use crate::ui::{
    editorial_inner, editorial_page, kv_hairline_row, panel_card, primary_btn, progress_bar,
    secondary_btn, subtle_tag,
};

impl SentinelStudioView {
    pub fn render_align_workspace(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let bp_img = self.blueprint_preview_image.clone();
        let bp_bounds_ref = self.blueprint_canvas_bounds.clone();
        let pins = self.blueprint_pins.clone();
        let traced_walls = self.traced_walls.clone();
        let trace_start = self.trace_wall_start;
        let traced_beds = self.traced_garden_beds.clone();
        let draft_bed_pts = self.draft_garden_bed_pts.clone();
        let scanned_plans = self.scanned_plan_files.clone();
        let total_openings: usize = traced_walls.iter().map(|w| w.openings.len()).sum();

        editorial_page("align-scroll").child(
            editorial_inner()
                // Minimal Linear Header
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(16.0))
                        .child(
                            div()
                                .text_xl()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(t.fg0))
                                .child("Plans"),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .flex_wrap()
                                .gap(px(8.0))
                                .child(primary_btn(
                                    t,
                                    "btn-generate-3d-shell",
                                    "Generate 3D Shell",
                                    cx.listener(|this, _, _, cx| {
                                        this.generate_3d_shell_from_traced_walls(cx);
                                    }),
                                ))
                                .child(secondary_btn(
                                    t,
                                    "btn-ai-trace-blueprint",
                                    if self.blueprint_ai_busy { "Tracing…" } else { "AI Auto-Trace" },
                                    cx.listener(|this, _, _, cx| {
                                        this.ai_trace_blueprint_walls(cx);
                                    }),
                                ))
                                .child(secondary_btn(
                                    t,
                                    "btn-auto-lot-context",
                                    if self.lot_context_busy { "Building Lot…" } else { "Auto Lot & Terrain" },
                                    cx.listener(|this, _, _, cx| {
                                        this.generate_auto_lot_context(cx);
                                    }),
                                ))
                                .child(secondary_btn(
                                    t,
                                    "btn-import-blueprint-pdf",
                                    "Import PDF…",
                                    cx.listener(|this, _, _, cx| {
                                        this.import_blueprint_pdf_via_dialog(cx);
                                        cx.notify();
                                    }),
                                ))
                                .child(secondary_btn(
                                    t,
                                    "btn-rerun-solvers",
                                    "Solve",
                                    cx.listener(|this, _, _, cx| {
                                        this.run_registration_diagnostics();
                                        this.status_line = "Solved Sim(2) & SE(3)".into();
                                        cx.notify();
                                    }),
                                )),
                        ),
                )
                // Interactive Blueprint Canvas & Live Control-Point Pin Clicker
                .child(
                    panel_card(t)
                        .w_full()
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .items_center()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(t.fg0))
                                                .child("Sheets"),
                                        )
                                        .when(self.blueprint_pages.len() > 1, |d| {
                                            let cur = self.active_blueprint_page;
                                            let total = self.blueprint_pages.len();
                                            d.child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(4.0))
                                                    .child(
                                                        div()
                                                            .id("bp-pg-prev")
                                                            .px(px(7.0))
                                                            .py(px(2.0))
                                                            .rounded(px(5.0))
                                                            .bg(rgb(t.bg0_h))
                                                            .text_xs()
                                                            .text_color(rgb(t.fg1))
                                                            .cursor_pointer()
                                                            .hover(|s| s.bg(rgb(t.bg2)))
                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                this.step_blueprint_page(-1);
                                                                cx.notify();
                                                            }))
                                                            .child("‹"),
                                                    )
                                                    .children((0..total).map(|pi| {
                                                        let active = pi == cur;
                                                        div()
                                                            .id(("bp-pg", pi))
                                                            .px(px(7.0))
                                                            .py(px(2.0))
                                                            .rounded(px(5.0))
                                                            .bg(if active { rgb(t.accent) } else { rgb(t.bg0_h) })
                                                            .text_xs()
                                                            .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                                            .text_color(if active { rgb(t.bg0_h) } else { rgb(t.muted) })
                                                            .cursor_pointer()
                                                            .hover(|s| s.text_color(rgb(t.fg0)))
                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                this.select_blueprint_page(pi);
                                                                cx.notify();
                                                            }))
                                                            .child(format!("{}", pi + 1))
                                                    }))
                                                    .child(
                                                        div()
                                                            .id("bp-pg-next")
                                                            .px(px(7.0))
                                                            .py(px(2.0))
                                                            .rounded(px(5.0))
                                                            .bg(rgb(t.bg0_h))
                                                            .text_xs()
                                                            .text_color(rgb(t.fg1))
                                                            .cursor_pointer()
                                                            .hover(|s| s.bg(rgb(t.bg2)))
                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                this.step_blueprint_page(1);
                                                                cx.notify();
                                                            }))
                                                            .child("›"),
                                                    ),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(6.0))
                                        .children(self.blueprint_pdfs.iter().enumerate().map(|(i, p)| {
                                            let active = self.active_blueprint_idx == i;
                                            let name = p
                                                .file_name()
                                                .and_then(|s| s.to_str())
                                                .unwrap_or("PDF")
                                                .to_string();
                                            div()
                                                .id(("bp-sel", i))
                                                .px(px(9.0))
                                                .py(px(4.0))
                                                .rounded(px(6.0))
                                                .bg(if active { rgb(t.bg2) } else { rgb(t.bg0_h) })
                                                .text_xs()
                                                .text_color(if active { rgb(t.fg0) } else { rgb(t.muted) })
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.select_blueprint_pdf(i);
                                                    cx.notify();
                                                }))
                                                .child(name)
                                        })),
                                ),
                        )
                        // Interactive 2D Wall Tracer & Pin Tool Strip
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .children([
                                            BlueprintToolMode::DrawWall,
                                            BlueprintToolMode::AddDoor,
                                            BlueprintToolMode::AddWindow,
                                            BlueprintToolMode::GardenBed,
                                            BlueprintToolMode::Pins,
                                        ].into_iter().enumerate().map(|(mi, mode)| {
                                            let active = self.blueprint_tool_mode == mode;
                                            div()
                                                .id(("bp-tool", mi))
                                                .px(px(10.0))
                                                .py(px(5.0))
                                                .rounded(px(6.0))
                                                .bg(if active { rgb(t.accent) } else { rgb(t.bg0_h) })
                                                .text_xs()
                                                .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                                .text_color(if active { rgb(t.bg0_h) } else { rgb(t.fg1) })
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.blueprint_tool_mode = mode;
                                                    this.trace_wall_start = None;
                                                    cx.notify();
                                                }))
                                                .child(mode.label())
                                        })),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(subtle_tag(
                                            format!(
                                                "{} walls · {} openings · {} beds",
                                                traced_walls.len(),
                                                total_openings,
                                                traced_beds.len()
                                            ),
                                            if traced_walls.is_empty() && traced_beds.is_empty() {
                                                t.muted
                                            } else {
                                                t.accent
                                            },
                                        ))
                                        .when(self.draft_garden_bed_pts.len() >= 3, |d| {
                                            d.child(primary_btn(
                                                t,
                                                "bp-finish-bed",
                                                "Finish Bed",
                                                cx.listener(|this, _, _, cx| {
                                                    this.finish_draft_garden_bed();
                                                    cx.notify();
                                                }),
                                            ))
                                        })
                                        .when(!self.traced_garden_beds.is_empty(), |d| {
                                            d.child(secondary_btn(
                                                t,
                                                "bp-mint-beds",
                                                "Mint Beds to 3D",
                                                cx.listener(|this, _, _, cx| {
                                                    this.mint_garden_beds_to_3d();
                                                    cx.notify();
                                                }),
                                            ))
                                        })
                                        .when(!self.traced_walls.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .id("bp-undo-wall")
                                                    .px(px(8.0))
                                                    .py(px(4.0))
                                                    .rounded(px(6.0))
                                                    .bg(rgb(t.bg0_h))
                                                    .text_xs()
                                                    .text_color(rgb(t.fg1))
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(rgb(t.bg2)))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.traced_walls.pop();
                                                        this.trace_wall_start = None;
                                                        cx.notify();
                                                    }))
                                                    .child("Undo"),
                                            )
                                            .child(
                                                div()
                                                    .id("bp-clear-walls")
                                                    .px(px(8.0))
                                                    .py(px(4.0))
                                                    .rounded(px(6.0))
                                                    .bg(rgb(t.bg0_h))
                                                    .text_xs()
                                                    .text_color(rgb(t.muted))
                                                    .cursor_pointer()
                                                    .hover(|s| s.text_color(rgb(t.red)))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.traced_walls.clear();
                                                        this.trace_wall_start = None;
                                                        cx.notify();
                                                    }))
                                                    .child("Clear"),
                                            )
                                        }),
                                ),
                        )
                        // Scanned iOS Plans / Garden Plans Inbox (received via VisionKit Document Scanner)
                        .when(!scanned_plans.is_empty(), |card| {
                            card.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .flex_wrap()
                                    .gap(px(6.0))
                                    .child(subtle_tag("Scanned Plans:", t.green))
                                    .children(scanned_plans.into_iter().enumerate().map(|(si, p)| {
                                        let fname = p
                                            .file_name()
                                            .and_then(|s| s.to_str())
                                            .unwrap_or("plan.jpg")
                                            .to_string();
                                        div()
                                            .id(("scanned-plan", si))
                                            .px(px(8.0))
                                            .py(px(3.0))
                                            .rounded(px(6.0))
                                            .bg(hex_alpha(t.green, 0.14))
                                            .border_1()
                                            .border_color(hex_alpha(t.green, 0.4))
                                            .text_xs()
                                            .text_color(rgb(t.fg0))
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.load_scanned_plan_image(p.clone());
                                                cx.notify();
                                            }))
                                            .child(fname)
                                    })),
                            )
                        })
                        // Interactive Clickable Blueprint Drawing Canvas
                        .child(
                            div()
                                .id("blueprint-canvas-box")
                                .relative()
                                .w_full()
                                .h(px(480.0))
                                .rounded(px(11.0))
                                .bg(rgb(t.bg0_h))
                                .border_1()
                                .border_color(hex_alpha(t.fg1, 0.10))
                                .overflow_hidden()
                                .cursor_crosshair()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                                        this.handle_blueprint_canvas_click(ev.position);
                                        cx.notify();
                                    }),
                                )
                                .child(
                                    canvas(
                                        |_bounds, _window, _cx| (),
                                        move |bounds, _, window, _cx| {
                                            *bp_bounds_ref.borrow_mut() = Some(bounds);

                                            if let Some(ref img) = bp_img {
                                                let _ = window.paint_image(
                                                    bounds,
                                                    bounds,
                                                    Corners::all(px(10.0)),
                                                    img.clone(),
                                                    0,
                                                    false,
                                                );
                                            } else {
                                                // Clean architectural drafting paper grid + schematic calibration outline
                                                let ox: f32 = bounds.origin.x.into();
                                                let oy: f32 = bounds.origin.y.into();
                                                let bw: f32 = bounds.size.width.into();
                                                let bh: f32 = bounds.size.height.into();
                                                for i in 1..16 {
                                                    let x = ox + bw * (i as f32 / 16.0);
                                                    let mut pb = PathBuilder::stroke(px(0.8));
                                                    pb.move_to(point(px(x), px(oy)));
                                                    pb.line_to(point(px(x), px(oy + bh)));
                                                    if let Ok(path) = pb.build() {
                                                        window.paint_path(path, hex_alpha(t.aqua, 0.07));
                                                    }
                                                }
                                                for j in 1..10 {
                                                    let y = oy + bh * (j as f32 / 10.0);
                                                    let mut pb = PathBuilder::stroke(px(0.8));
                                                    pb.move_to(point(px(ox), px(y)));
                                                    pb.line_to(point(px(ox + bw), px(y)));
                                                    if let Ok(path) = pb.build() {
                                                        window.paint_path(path, hex_alpha(t.aqua, 0.07));
                                                    }
                                                }
                                                // Architectural room outline inside blueprint space
                                                let mut room = PathBuilder::stroke(px(2.0));
                                                room.add_polygon(
                                                    &[
                                                        point(px(ox + bw * 0.16), px(oy + bh * 0.20)),
                                                        point(px(ox + bw * 0.84), px(oy + bh * 0.20)),
                                                        point(px(ox + bw * 0.84), px(oy + bh * 0.80)),
                                                        point(px(ox + bw * 0.16), px(oy + bh * 0.80)),
                                                    ],
                                                    true,
                                                );
                                                if let Ok(path) = room.build() {
                                                    window.paint_path(path, hex_alpha(t.aqua, 0.45));
                                                }
                                            }

                                            // Connect placed control points with crisp dashed polygon
                                            let ox: f32 = bounds.origin.x.into();
                                            let oy: f32 = bounds.origin.y.into();
                                            let bw: f32 = bounds.size.width.into();
                                            let bh: f32 = bounds.size.height.into();

                                            // Render traced Garden Beds & active draft bed outline in lush emerald
                                            for bed in &traced_beds {
                                                if bed.points_norm.len() >= 3 {
                                                    let pts: Vec<Point<Pixels>> = bed
                                                        .points_norm
                                                        .iter()
                                                        .map(|p| point(px(ox + p[0] as f32 * bw), px(oy + p[1] as f32 * bh)))
                                                        .collect();
                                                    let mut fb = PathBuilder::fill();
                                                    fb.add_polygon(&pts, true);
                                                    if let Ok(path) = fb.build() {
                                                        window.paint_path(path, hex_alpha(t.green, 0.24));
                                                    }
                                                    let mut sb = PathBuilder::stroke(px(2.0));
                                                    sb.add_polygon(&pts, true);
                                                    if let Ok(path) = sb.build() {
                                                        window.paint_path(path, hex_alpha(t.green, 0.92));
                                                    }
                                                }
                                            }
                                            if draft_bed_pts.len() >= 2 {
                                                let mut sb = PathBuilder::stroke(px(2.0)).dash_array(&[px(5.0), px(4.0)]);
                                                for (idx, p) in draft_bed_pts.iter().enumerate() {
                                                    let pt = point(px(ox + p[0] as f32 * bw), px(oy + p[1] as f32 * bh));
                                                    if idx == 0 {
                                                        sb.move_to(pt);
                                                    } else {
                                                        sb.line_to(pt);
                                                    }
                                                }
                                                if let Ok(path) = sb.build() {
                                                    window.paint_path(path, hex_alpha(t.green, 0.95));
                                                }
                                            }
                                            if pins.len() >= 2 {
                                                let mut pb = PathBuilder::stroke(px(1.3))
                                                    .dash_array(&[px(5.0), px(4.0)]);
                                                for (k, pin) in pins.iter().enumerate() {
                                                    let pt = point(
                                                        px(ox + bw * pin.norm_x as f32),
                                                        px(oy + bh * pin.norm_y as f32),
                                                    );
                                                    if k == 0 {
                                                        pb.move_to(pt);
                                                    } else {
                                                        pb.line_to(pt);
                                                    }
                                                }
                                                if pins.len() >= 3 {
                                                    pb.close();
                                                }
                                                if let Ok(path) = pb.build() {
                                                    window.paint_path(path, hex_alpha(t.accent, 0.70));
                                                }
                                            }

                                            // Paint traced 2D parametric walls & door/window openings
                                            for wall in &traced_walls {
                                                let p0 = point(
                                                    px(ox + bw * wall.x0 as f32),
                                                    px(oy + bh * wall.y0 as f32),
                                                );
                                                let p1 = point(
                                                    px(ox + bw * wall.x1 as f32),
                                                    px(oy + bh * wall.y1 as f32),
                                                );
                                                let mut wpb = PathBuilder::stroke(px(if wall.is_exterior { 3.5 } else { 2.2 }));
                                                wpb.move_to(p0);
                                                wpb.line_to(p1);
                                                if let Ok(path) = wpb.build() {
                                                    window.paint_path(
                                                        path,
                                                        if wall.is_exterior {
                                                            hex_alpha(t.accent, 0.95)
                                                        } else {
                                                            hex_alpha(t.fg0, 0.85)
                                                        },
                                                    );
                                                }
                                                // Openings along this wall
                                                let vx = (wall.x1 - wall.x0) as f32 * bw;
                                                let vy = (wall.y1 - wall.y0) as f32 * bh;
                                                let seg_px = (vx * vx + vy * vy).sqrt().max(1.0);
                                                let ux = vx / seg_px;
                                                let uy = vy / seg_px;
                                                for op in &wall.openings {
                                                    let cx_ = ox + bw * wall.x0 as f32 + vx * op.t as f32;
                                                    let cy_ = oy + bh * wall.y0 as f32 + vy * op.t as f32;
                                                    let half_px = ((op.width_m as f32 / 14.0) * bw * 0.5).clamp(8.0, 26.0);
                                                    let mut opb = PathBuilder::stroke(px(5.0));
                                                    opb.move_to(point(px(cx_ - ux * half_px), px(cy_ - uy * half_px)));
                                                    opb.line_to(point(px(cx_ + ux * half_px), px(cy_ + uy * half_px)));
                                                    if let Ok(path) = opb.build() {
                                                        let col = if op.kind == "door" { t.green } else { t.aqua };
                                                        window.paint_path(path, hex_alpha(col, 0.95));
                                                    }
                                                }
                                            }

                                            // Pending wall start marker
                                            if let Some([sx, sy]) = trace_start {
                                                let cx_ = ox + bw * sx as f32;
                                                let cy_ = oy + bh * sy as f32;
                                                let mut cross = PathBuilder::stroke(px(2.0));
                                                cross.move_to(point(px(cx_ - 8.0), px(cy_)));
                                                cross.line_to(point(px(cx_ + 8.0), px(cy_)));
                                                cross.move_to(point(px(cx_), px(cy_ - 8.0)));
                                                cross.line_to(point(px(cx_), px(cy_ + 8.0)));
                                                if let Ok(path) = cross.build() {
                                                    window.paint_path(path, hex_alpha(t.yellow, 0.95));
                                                }
                                            }
                                        },
                                    )
                                    .size_full(),
                                )
                                // Crisp Numbered Control-Point Pin Badges overlaid at exact normalized coordinates
                                .children(self.blueprint_pins.iter().enumerate().map(|(i, pin)| {
                                    div()
                                        .id(("bp-pin-dot", i))
                                        .absolute()
                                        .left(relative(pin.norm_x as f32))
                                        .top(relative(pin.norm_y as f32))
                                        .ml(px(-14.0))
                                        .mt(px(-14.0))
                                        .w(px(28.0))
                                        .h(px(28.0))
                                        .rounded(px(99.0))
                                        .bg(rgb(t.accent))
                                        .border_2()
                                        .border_color(rgb(t.bg0_h))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_xs()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(t.bg0_h))
                                        .child(pin.label.clone())
                                })),
                        )
                        // Inline Editable Pin Real-World Coordinate Rows
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(10.0))
                                .children(self.blueprint_pins.iter().enumerate().map(|(i, pin)| {
                                    div()
                                        .w(px(220.0))
                                        .p(px(10.0))
                                        .rounded(px(9.0))
                                        .bg(rgb(t.bg0_h))
                                        .border_1()
                                        .border_color(hex_alpha(t.fg1, 0.08))
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .flex()
                                                .justify_between()
                                                .items_center()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(6.0))
                                                        .child(subtle_tag(pin.label.clone(), t.accent))
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(rgb(t.muted))
                                                                .child(format!(
                                                                    "({:.0}%, {:.0}%)",
                                                                    pin.norm_x * 100.0,
                                                                    pin.norm_y * 100.0
                                                                )),
                                                        ),
                                                )
                                                .when(self.blueprint_pins.len() > 3, |d| {
                                                    d.child(
                                                        div()
                                                            .id(("del-pin", i))
                                                            .text_xs()
                                                            .text_color(rgb(t.muted))
                                                            .cursor_pointer()
                                                            .hover(|s| s.text_color(rgb(t.red)))
                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                this.remove_blueprint_pin(i);
                                                                cx.notify();
                                                            }))
                                                            .child("✕"),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .gap(px(6.0))
                                                .child(div().flex_1().child(self.render_inline_input(
                                                    ("pin-x", i),
                                                    ActiveTextField::BlueprintPinX(i),
                                                    format!("{:.2}", pin.world_x_m),
                                                    "X m",
                                                    false,
                                                    cx,
                                                )))
                                                .child(div().flex_1().child(self.render_inline_input(
                                                    ("pin-y", i),
                                                    ActiveTextField::BlueprintPinY(i),
                                                    format!("{:.2}", pin.world_y_m),
                                                    "Y m",
                                                    false,
                                                    cx,
                                                ))),
                                        )
                                })),
                        ),
                )
                // Side-by-side Live Accuracy Cards
                .child(
                    div()
                        .w_full()
                        .flex()
                        .gap(px(18.0))
                        .child(
                            panel_card(t)
                                .flex_1()
                                .min_w(px(0.0))
                                .child(
                                    div()
                                        .flex()
                                        .justify_between()
                                        .items_center()
                                        .child(div().text_base().font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.fg0)).child("Blueprint Scale & Fit"))
                                        .children(self.sim2_result.as_ref().map(|r| {
                                            subtle_tag(
                                                if r.passes_25mm_gate { "Within Spec" } else { "Needs Check" },
                                                if r.passes_25mm_gate { t.green } else { t.red },
                                            )
                                        })),
                                )
                                .children(self.sim2_result.as_ref().map(|r| {
                                    let err = r.loocv_rmse_mm.unwrap_or(r.fit_rmse_mm);
                                    let quality = (1.0 - (err / 25.0) as f32).clamp(0.05, 1.0);
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_baseline()
                                                .gap(px(8.0))
                                                .child(div().text_2xl().font_weight(FontWeight::BOLD).text_color(rgb(t.fg0)).child(format!("{:.1} mm", r.fit_rmse_mm)))
                                                .child(div().text_xs().text_color(rgb(t.muted)).child("average error (25 mm gate)")),
                                        )
                                        .child(progress_bar(t, quality, t.green))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .child(kv_hairline_row(t, "Control Points", format!("{} pins", r.point_count)))
                                                .child(kv_hairline_row(t, "Hold-Out Validation", format!("{:.1} mm", err)))
                                                .child(kv_hairline_row(t, "Plan Rotation", format!("{:.2}°", r.rotation_deg))),
                                        )
                                })),
                        )
                        .child(
                            panel_card(t)
                                .flex_1()
                                .child(
                                    div()
                                        .flex()
                                        .justify_between()
                                        .items_center()
                                        .child(div().text_base().font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.fg0)).child("Multi-Room AprilTag Stitch"))
                                        .children(self.se3_result.as_ref().map(|r| {
                                            subtle_tag(
                                                if r.passes_30mm_gate { "Locked" } else { "High Drift" },
                                                if r.passes_30mm_gate { t.green } else { t.red },
                                            )
                                        })),
                                )
                                .children(self.se3_result.as_ref().map(|r| {
                                    let quality = (1.0 - (r.fit_rmse_mm / 30.0) as f32).clamp(0.05, 1.0);
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_baseline()
                                                .gap(px(8.0))
                                                .child(div().text_2xl().font_weight(FontWeight::BOLD).text_color(rgb(t.fg0)).child(format!("{:.1} mm", r.fit_rmse_mm)))
                                                .child(div().text_xs().text_color(rgb(t.muted)).child("3D stitch error (30 mm gate)")),
                                        )
                                        .child(progress_bar(t, quality, t.aqua))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .child(kv_hairline_row(t, "AprilTag Anchors", format!("{} paired", r.point_count)))
                                                .child(kv_hairline_row(t, "Worst Corner", format!("{:.1} mm", r.max_residual_mm)))
                                                .child(kv_hairline_row(t, "LiDAR Scale Drift", format!("{:.2}%", r.scale_drift_pct))),
                                        )
                                })),
                        ),
                ),
        )
    }
}
