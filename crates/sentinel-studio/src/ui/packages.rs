use gpui::prelude::FluentBuilder;
use gpui::*;
use qrcode::{Color as QrColor, QrCode};

use crate::state::SentinelStudioView;
use crate::ui::viewport::hex_alpha;
use crate::ui::{
    editorial_inner, editorial_page, panel_card, primary_btn, progress_bar, secondary_btn,
    subtle_tag,
};

fn render_qr_matrix(payload: &str, size_px: f32) -> impl IntoElement {
    let code = QrCode::new(payload.as_bytes()).ok();
    let (width, modules): (usize, Vec<bool>) = if let Some(qr) = code {
        let w = qr.width();
        let mods = qr
            .to_colors()
            .into_iter()
            .map(|c| c == QrColor::Dark)
            .collect();
        (w, mods)
    } else {
        (0, Vec::new())
    };

    div()
        .size(px(size_px))
        .p(px(10.0))
        .rounded(px(12.0))
        .bg(rgb(0xfaf8f5))
        .border_1()
        .border_color(hex_alpha(0x000000, 0.12))
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds, _, window, _cx| {
                    if width == 0 {
                        return;
                    }
                    let bw: f32 = bounds.size.width.into();
                    let bh: f32 = bounds.size.height.into();
                    let cell = (bw.min(bh) / width as f32).floor().max(1.0);
                    let total = cell * width as f32;
                    let ox = f32::from(bounds.origin.x) + (bw - total) * 0.5;
                    let oy = f32::from(bounds.origin.y) + (bh - total) * 0.5;
                    let ink = rgb(0x121417);

                    for y in 0..width {
                        for x in 0..width {
                            if modules[y * width + x] {
                                window.paint_quad(PaintQuad {
                                    bounds: Bounds {
                                        origin: point(px(ox + x as f32 * cell), px(oy + y as f32 * cell)),
                                        size: gpui::size(px(cell), px(cell)),
                                    },
                                    corner_radii: Corners::all(px(0.0)),
                                    background: ink.into(),
                                    border_widths: Edges::all(px(0.0)),
                                    border_color: gpui::transparent_black(),
                                    border_style: BorderStyle::Solid,
                                });
                            }
                        }
                    }
                },
            )
            .size_full(),
        )
}

impl SentinelStudioView {
    pub fn render_packages_workspace(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let lan_url = format!("http://{}:{}", self.lan_ip, self.cfg.server_port);
        let pipe = self.pipeline_snapshot();

        editorial_page("packages-scroll").child(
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
                                .child("Capture"),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .id("btn-cap-toggle-auto")
                                        .px(px(9.0))
                                        .py(px(4.0))
                                        .rounded(px(99.0))
                                        .bg(if self.auto_ingest_on_upload {
                                            hex_alpha(t.aqua, 0.14)
                                        } else {
                                            rgb(t.bg1)
                                        })
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if self.auto_ingest_on_upload {
                                            rgb(t.aqua)
                                        } else {
                                            rgb(t.muted)
                                        })
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.auto_ingest_on_upload = !this.auto_ingest_on_upload;
                                            this.persist_user_settings();
                                            cx.notify();
                                        }))
                                        .child(if self.auto_ingest_on_upload {
                                            "Auto-AI: ON"
                                        } else {
                                            "Auto-AI: OFF"
                                        }),
                                )
                                .child(subtle_tag(
                                    if self.cfg.embedded_server_active {
                                        "Bonjour · Live"
                                    } else {
                                        "Offline"
                                    },
                                    if self.cfg.embedded_server_active { t.green } else { t.red },
                                )),
                        ),
                )
                // Pairing Hero Card with Live Scannable QR Code for iPhone Sentinel Capture
                .child({
                    let house_lbl = self.active_house_label();
                    let pair_uri = format!(
                        "sentinel://pair?url={}&theme={}&project={}",
                        lan_url,
                        self.theme.id,
                        house_lbl.replace(' ', "%20")
                    );
                    panel_card(t)
                        .w_full()
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(20.0))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .child(render_qr_matrix(&pair_uri, 132.0)),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(7.0))
                                                .child(
                                                    div()
                                                        .size(px(7.5))
                                                        .rounded(px(99.0))
                                                        .bg(rgb(t.green)),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(rgb(t.muted))
                                                        .child("Scan in Sentinel Capture → Settings to Pair & Sync"),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_xl()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(t.fg0))
                                                .child(lan_url.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(t.muted))
                                                .child(format!(
                                                    "Inherits Theme ({}) · Target ({}) · {} Rooms",
                                                    self.theme.name,
                                                    house_lbl,
                                                    self.scene.rooms.len()
                                                )),
                                        )
                                        .child(
                                            div()
                                                .pt(px(4.0))
                                                .flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child(primary_btn(
                                                    t,
                                                    "btn-import-scpkg-folder",
                                                    "Import .scpkg…",
                                                    cx.listener(|this, _, _, cx| {
                                                        this.import_scpkg_folder_via_dialog(cx);
                                                        cx.notify();
                                                    }),
                                                ))
                                                .child(secondary_btn(
                                                    t,
                                                    "btn-import-blender-room",
                                                    "Import .glb…",
                                                    cx.listener(|this, _, _, cx| {
                                                        this.import_room_glb_via_dialog(cx);
                                                        cx.notify();
                                                    }),
                                                ))
                                                .child(secondary_btn(
                                                    t,
                                                    "btn-print-apriltags",
                                                    "Print AprilTags (150mm)",
                                                    cx.listener(|this, _, _, cx| {
                                                        this.open_printable_apriltags_pdf();
                                                        cx.notify();
                                                    }),
                                                )),
                                        ),
                                ),
                        )
                        .when(pipe.running, |d| {
                            d.child(
                                div()
                                    .p(px(10.0))
                                    .rounded(px(8.0))
                                    .bg(rgb(t.bg0_h))
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .flex()
                                            .justify_between()
                                            .text_xs()
                                            .text_color(rgb(t.aqua))
                                            .child(pipe.detail.clone())
                                            .child(format!("{:.0}%", pipe.progress * 100.0)),
                                    )
                                    .child(progress_bar(t, pipe.progress, t.aqua)),
                            )
                        })
                        .children(self.last_pkg_verify.as_ref().map(|msg| {
                            div()
                                .px(px(12.0))
                                .py(px(8.0))
                                .rounded(px(8.0))
                                .bg(hex_alpha(t.aqua, 0.12))
                                .text_xs()
                                .text_color(rgb(t.aqua))
                                .child(msg.clone())
                        }))
                })
                // Scanned Object Asset Library (true-scale 3D objects from iPhone Object Scanner & USDZ/GLB imports)
                .child(
                    panel_card(t)
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .items_center()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_base()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(t.fg0))
                                                .child(format!("Object Asset Library ({})", self.library_assets.len())),
                                        )
                                        .child(subtle_tag("True Metric Scale", t.accent)),
                                )
                                .child(secondary_btn(
                                    t,
                                    "btn-import-usdz-lib",
                                    "Import .usdz / .glb…",
                                    cx.listener(|this, _, _, cx| {
                                        this.import_object_to_library_via_dialog(cx);
                                        cx.notify();
                                    }),
                                )),
                        )
                        .when(self.library_assets.is_empty(), |d| {
                            d.child(
                                div()
                                    .py(px(22.0))
                                    .rounded(px(10.0))
                                    .bg(rgb(t.bg0_h))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap(px(5.0))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(t.fg0))
                                            .child("Scan any single object on iPhone → auto-added here"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(t.muted))
                                            .child("Tap Object in Sentinel Capture on iPhone 18 Pro (LiDAR Metric or AprilTag 150mm) and upload."),
                                    ),
                            )
                        })
                        .children(self.library_assets.iter().enumerate().map(|(i, item)| {
                            let id_place = item.id.clone();
                            let id_del = item.id.clone();
                            let thumb_opt = self.library_thumbnail(item);
                            let dims_in = format!(
                                "{:.1}″ × {:.1}″ × {:.1}″  ({:.2}×{:.2}×{:.2} m)",
                                item.width_m * 39.3701,
                                item.depth_m * 39.3701,
                                item.height_m * 39.3701,
                                item.width_m,
                                item.depth_m,
                                item.height_m
                            );
                            let scale_badge = if item.scale_source.contains("apriltag") {
                                "AprilTag 150mm"
                            } else {
                                "LiDAR Metric"
                            };
                            div()
                                .p(px(12.0))
                                .rounded(px(10.0))
                                .bg(rgb(t.bg0_h))
                                .border_1()
                                .border_color(hex_alpha(t.fg1, 0.08))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(12.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(12.0))
                                        .when_some(thumb_opt, |row, thumb| {
                                            row.child(
                                                div()
                                                    .w(px(64.0))
                                                    .h(px(52.0))
                                                    .rounded(px(7.0))
                                                    .overflow_hidden()
                                                    .bg(rgb(t.bg1))
                                                    .child(
                                                        img(thumb)
                                                            .w(px(64.0))
                                                            .h(px(52.0))
                                                            .object_fit(ObjectFit::Cover),
                                                    ),
                                            )
                                        })
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(4.0))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(6.0))
                                                        .child(
                                                            div()
                                                                .text_sm()
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(rgb(t.fg0))
                                                                .child(item.name.clone()),
                                                        )
                                                        .child(subtle_tag(scale_badge, t.green))
                                                        .when_some(item.season.clone(), |r, s| {
                                                            r.child(subtle_tag(s, t.accent))
                                                        }),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(rgb(t.muted))
                                                        .child(format!("{dims_in}  ·  {} tris", item.triangles)),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(8.0))
                                        .child(primary_btn(
                                            t,
                                            ("lib-place", i),
                                            "+ Place in 3D",
                                            cx.listener(move |this, _, _, cx| {
                                                this.place_library_asset_now(id_place.clone());
                                                cx.notify();
                                            }),
                                        ))
                                        .child(secondary_btn(
                                            t,
                                            ("lib-del", i),
                                            "Remove",
                                            cx.listener(move |this, _, _, cx| {
                                                this.delete_library_asset_now(id_del.clone());
                                                cx.notify();
                                            }),
                                        )),
                                )
                        })),
                )
                // Captured Room Bundles Section
                .child(
                    panel_card(t)
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .items_center()
                                .child(
                                    div()
                                        .text_base()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(t.fg0))
                                        .child(format!("Captured Room Scans ({})", self.local_packages.len())),
                                )
                                .child(secondary_btn(
                                    t,
                                    "btn-rescan-pkgs",
                                    "Refresh List",
                                    cx.listener(|this, _, _, cx| {
                                        this.reload_all();
                                        this.status_line = format!("Found {} capture bundles", this.local_packages.len());
                                        cx.notify();
                                    }),
                                )),
                        )
                        .when(self.local_packages.is_empty(), |d| {
                            d.child(
                                div()
                                    .py(px(30.0))
                                    .rounded(px(11.0))
                                    .bg(rgb(t.bg0_h))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(t.fg0))
                                            .child("Ready for your first room scan"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(t.muted))
                                            .child("Open Sentinel Capture on your iPhone 18 Pro, scan a room, and tap Upload — it appears here automatically."),
                                    ),
                            )
                        })
                        .children(self.local_packages.iter().enumerate().map(|(i, pkg)| {
                            let verify_path = pkg.path.clone();
                            let ingest_path = pkg.path.clone();
                            let mode_label = if pkg.capture_mode.contains("roomplan") {
                                "RoomPlan"
                            } else if pkg.capture_mode.contains("outdoor") {
                                "Outdoor"
                            } else {
                                "LiDAR Spatial"
                            };
                            div()
                                .p(px(15.0))
                                .rounded(px(11.0))
                                .bg(rgb(t.bg0_h))
                                .border_1()
                                .border_color(hex_alpha(t.fg1, 0.08))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(14.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(5.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(rgb(t.fg0))
                                                        .child(pkg.room_name.clone()),
                                                )
                                                .child(subtle_tag(mode_label, t.aqua))
                                                .when(pkg.has_mesh, |d| d.child(subtle_tag("3D Mesh", t.green))),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(t.muted))
                                                .child(format!(
                                                    "{} keyframes  ·  {}",
                                                    pkg.frame_count, pkg.package_id
                                                )),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(8.0))
                                        .child(secondary_btn(
                                            t,
                                            ("pkg-verify", i),
                                            "Verify",
                                            cx.listener(move |this, _, _, cx| {
                                                this.verify_package(verify_path.clone());
                                                cx.notify();
                                            }),
                                        ))
                                        .child(primary_btn(
                                            t,
                                            ("pkg-ingest", i),
                                            format!("Ingest Room ({})", self.vision_backend),
                                            cx.listener(move |this, _, _, cx| {
                                                this.ingest_package_now(ingest_path.clone());
                                                cx.notify();
                                            }),
                                        )),
                                )
                        })),
                ),
        )
    }
}
