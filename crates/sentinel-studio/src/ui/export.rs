use gpui::prelude::FluentBuilder;
use gpui::*;
use sentinel_twin::theme::{ThemePalette, THEMES};

use crate::state::{ActiveTextField, SentinelStudioView};
use crate::ui::viewport::hex_alpha;
use crate::ui::{editorial_inner, editorial_page, panel_card, primary_btn, secondary_btn, subtle_tag};

impl SentinelStudioView {
    pub fn render_export_workspace(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let web_ready = self.cfg.web_dist_dir.join("index.html").is_file();
        let push_snap = self
            .sentinel_push_state
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default();
        let push_btn_label = if push_snap.active {
            if push_snap.total > 0 {
                format!("Pushing {}/{}…", push_snap.completed, push_snap.total)
            } else {
                "Pushing…".to_string()
            }
        } else {
            "Push".to_string()
        };
        let push_pct: f32 = if push_snap.total > 0 {
            ((push_snap.completed as f32 / push_snap.total as f32) * 100.0).clamp(2.0, 100.0)
        } else {
            8.0
        };

        editorial_page("export-scroll").child(
            editorial_inner()
                // Minimal Linear Page Header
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
                                .child("Settings"),
                        )
                        .child(subtle_tag(
                            format!(
                                "{} · {} rooms · {} assets",
                                self.cfg.active_project.label(),
                                self.scene.rooms.len(),
                                self.scene.equipment.len()
                            ),
                            t.muted,
                        )),
                )
                // Top 2-column Vercel/Linear Action Cards
                .child(
                    div()
                        .w_full()
                        .flex()
                        .gap(px(16.0))
                        // Card 1: Sentinel Core & .stwin Publish
                        .child(
                            panel_card(t)
                                .flex_1()
                                .min_w(px(0.0))
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(12.0))
                                        .child(
                                            div()
                                                .flex()
                                                .justify_between()
                                                .items_center()
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(rgb(t.fg0))
                                                        .child("Sentinel Core"),
                                                )
                                                .child(subtle_tag(".stwin", t.green)),
                                        )
                                        .child(
                                            div()
                                                .w_full()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w(px(0.0))
                                                        .child(self.render_inline_input(
                                                            "ed-sentinel-url",
                                                            ActiveTextField::SentinelCoreUrl,
                                                            self.sentinel_core_url.clone(),
                                                            "https://sentinel.local",
                                                            false,
                                                            cx,
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .child(secondary_btn(
                                                            t,
                                                            "btn-test-sentinel-conn",
                                                            "Test",
                                                            cx.listener(|this, _, _, cx| {
                                                                this.test_sentinel_connection_now();
                                                                cx.notify();
                                                            }),
                                                        )),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .w_full()
                                                .flex()
                                                .flex_col()
                                                .gap(px(4.0))
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(rgb(t.muted))
                                                        .child("API Bearer Token"),
                                                )
                                                .child(self.render_inline_input(
                                                    "ed-sentinel-token",
                                                    ActiveTextField::SentinelApiToken,
                                                    self.sentinel_api_token.clone(),
                                                    "Paste Sentinel API token (⌘V)…",
                                                    true,
                                                    cx,
                                                )),
                                        )
                                        .children(self.sentinel_conn_check.as_ref().map(|chk| {
                                            let col = if chk.ok { t.green } else { t.red };
                                            let dot = if chk.ok { "●" } else { "✕" };
                                            div()
                                                .px(px(10.0))
                                                .py(px(6.0))
                                                .rounded(px(7.0))
                                                .bg(hex_alpha(col, 0.10))
                                                .text_xs()
                                                .text_color(rgb(col))
                                                .child(format!("{dot} {}", chk.summary))
                                        }))
                                        .children(self.sentinel_pull_report.as_ref().map(|rep| {
                                            div()
                                                .px(px(10.0))
                                                .py(px(6.0))
                                                .rounded(px(7.0))
                                                .bg(hex_alpha(t.aqua, 0.10))
                                                .text_xs()
                                                .text_color(rgb(t.aqua))
                                                .child(format!("↓ {}", rep.summary))
                                        })),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .flex()
                                                .gap(px(8.0))
                                                .child(primary_btn(
                                                    t,
                                                    "btn-build-stwin-main",
                                                    "Build .stwin",
                                                    cx.listener(|this, _, _, cx| {
                                                        this.run_stwin_export();
                                                        cx.notify();
                                                    }),
                                                ))
                                                .child(secondary_btn(
                                                    t,
                                                    "btn-push-sentinel-core",
                                                    push_btn_label,
                                                    cx.listener(|this, _, _, cx| {
                                                        this.push_stwin_to_sentinel_now(cx);
                                                        cx.notify();
                                                    }),
                                                ))
                                                .child(secondary_btn(
                                                    t,
                                                    "btn-pull-sentinel-core",
                                                    "Pull Edits",
                                                    cx.listener(|this, _, _, cx| {
                                                        this.pull_sentinel_core_now();
                                                        cx.notify();
                                                    }),
                                                )),
                                        )
                                        .when(push_snap.active, |el| {
                                            el.child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(5.0))
                                                    .px(px(10.0))
                                                    .py(px(8.0))
                                                    .rounded(px(7.0))
                                                    .bg(hex_alpha(t.accent, 0.10))
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .justify_between()
                                                            .items_center()
                                                            .gap(px(8.0))
                                                            .text_xs()
                                                            .text_color(rgb(t.fg0))
                                                            .child(format!(
                                                                "Uploading {} / {} files ({:.0}%)",
                                                                push_snap.completed,
                                                                push_snap.total,
                                                                if push_snap.total > 0 {
                                                                    (push_snap.completed as f32 / push_snap.total as f32) * 100.0
                                                                } else {
                                                                    0.0
                                                                }
                                                            ))
                                                            .child(
                                                                div()
                                                                    .text_color(rgb(t.muted))
                                                                    .child(push_snap.current_file.clone()),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .w_full()
                                                            .h(px(6.0))
                                                            .rounded(px(999.0))
                                                            .bg(hex_alpha(t.fg0, 0.12))
                                                            .overflow_hidden()
                                                            .child(
                                                                div()
                                                                    .h_full()
                                                                    .w(relative(push_pct / 100.0))
                                                                    .rounded(px(999.0))
                                                                    .bg(rgb(t.green)),
                                                            ),
                                                    ),
                                            )
                                        })
                                        .when(!push_snap.active && push_snap.ok.is_some(), |el| {
                                            let is_ok = push_snap.ok.unwrap_or(false);
                                            let col = if is_ok { t.green } else { t.red };
                                            let sym = if is_ok { "✓" } else { "✕" };
                                            el.child(
                                                div()
                                                    .px(px(10.0))
                                                    .py(px(6.0))
                                                    .rounded(px(7.0))
                                                    .bg(hex_alpha(col, 0.12))
                                                    .text_xs()
                                                    .text_color(rgb(col))
                                                    .child(format!("{sym} {}", push_snap.summary)),
                                            )
                                        })
                                        .children(self.last_export.as_ref().map(|m| {
                                            div()
                                                .px(px(10.0))
                                                .py(px(6.0))
                                                .rounded(px(7.0))
                                                .bg(hex_alpha(t.green, 0.10))
                                                .text_xs()
                                                .text_color(rgb(t.green))
                                                .child(format!(
                                                    "✓ {} · {} rooms · {} assets",
                                                    m.release_id, m.room_count, m.equipment_count
                                                ))
                                        })),
                                ),
                        )
                        // Card 2: Command API, MCP & WebGL Runtime
                        .child(
                            panel_card(t)
                                .w(px(360.0))
                                .flex_shrink_0()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .flex()
                                                .justify_between()
                                                .items_center()
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(rgb(t.fg0))
                                                        .child("Command API & MCP"),
                                                )
                                                .child(subtle_tag(
                                                    if web_ready { "18 tools" } else { "API" },
                                                    t.aqua,
                                                )),
                                        )
                                        .child(
                                            div()
                                                .px(px(10.0))
                                                .py(px(7.0))
                                                .rounded(px(7.0))
                                                .bg(rgb(t.bg0_h))
                                                .border_1()
                                                .border_color(hex_alpha(t.fg1, 0.06))
                                                .flex()
                                                .flex_col()
                                                .gap(px(4.0))
                                                .text_xs()
                                                .child(
                                                    div()
                                                        .text_color(rgb(t.fg1))
                                                        .child(format!("POST :{}/api/v1/twin/command", self.cfg.server_port)),
                                                )
                                                .child(
                                                    div()
                                                        .text_color(rgb(t.muted))
                                                        .child("sentinel-twin --house mcp"),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .gap(px(8.0))
                                        .child(
                                            div().flex_1().child(secondary_btn(
                                                t,
                                                "btn-copy-mcp-json",
                                                "Copy MCP JSON",
                                                cx.listener(|this, _, _, cx| {
                                                    this.copy_mcp_config();
                                                    cx.notify();
                                                }),
                                            )),
                                        )
                                        .child(secondary_btn(
                                            t,
                                            "btn-launch-threejs",
                                            "WebGL ↗",
                                            cx.listener(|this, _, _, cx| {
                                                this.open_threejs_preview();
                                                cx.notify();
                                            }),
                                        )),
                                ),
                        ),
                )
                // Full-Width Visual Theme Studio (3x2 Miniature Window Mockup Gallery)
                .child(
                    panel_card(t)
                        .w_full()
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .justify_between()
                                .items_center()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(t.fg0))
                                        .child("Appearance"),
                                )
                                .child(subtle_tag(t.name, t.accent)),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .gap(px(12.0))
                                .children(THEMES.iter().take(3).enumerate().map(|(i, pal)| {
                                    self.render_theme_preview_card(i, pal, cx)
                                })),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .gap(px(12.0))
                                .children(THEMES.iter().skip(3).take(3).enumerate().map(|(i, pal)| {
                                    self.render_theme_preview_card(i + 3, pal, cx)
                                })),
                        ),
                ),
        )
    }

    fn render_theme_preview_card(
        &self,
        idx: usize,
        pal: &'static ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = pal.id == self.theme.id;
        let tid = pal.id;

        div()
            .id(("theme-gallery", idx))
            .flex_1()
            .min_w(px(0.0))
            .p(px(11.0))
            .rounded(px(11.0))
            .bg(rgb(pal.bg0_h))
            .border_1()
            .border_color(if active {
                rgb(pal.accent)
            } else {
                hex_alpha(pal.fg1, 0.10)
            })
            .flex()
            .flex_col()
            .gap(px(9.0))
            .cursor_pointer()
            .hover(|s| s.border_color(rgb(pal.accent)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.set_theme(tid);
                cx.notify();
            }))
            .child(
                div()
                    .w_full()
                    .h(px(72.0))
                    .rounded(px(7.0))
                    .bg(rgb(pal.bg0))
                    .border_1()
                    .border_color(hex_alpha(pal.fg1, 0.08))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(15.0))
                            .px(px(6.0))
                            .bg(rgb(pal.bg0))
                            .border_b_1()
                            .border_color(hex_alpha(pal.fg1, 0.07))
                            .flex()
                            .items_center()
                            .gap(px(3.5))
                            .child(div().size(px(4.5)).rounded(px(99.0)).bg(rgb(pal.red)))
                            .child(div().size(px(4.5)).rounded(px(99.0)).bg(rgb(pal.yellow)))
                            .child(div().size(px(4.5)).rounded(px(99.0)).bg(rgb(pal.green))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .child(
                                div()
                                    .w(px(44.0))
                                    .h_full()
                                    .bg(rgb(pal.bg0))
                                    .border_r_1()
                                    .border_color(hex_alpha(pal.fg1, 0.07))
                                    .p(px(5.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(div().h(px(4.5)).w_full().rounded(px(2.5)).bg(rgb(pal.accent)))
                                    .child(div().h(px(3.5)).w(px(26.0)).rounded(px(2.0)).bg(rgb(pal.bg2)))
                                    .child(div().h(px(3.5)).w(px(30.0)).rounded(px(2.0)).bg(rgb(pal.bg1))),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .h_full()
                                    .bg(rgb(pal.bg0_h))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(5.0))
                                    .child(div().w(px(16.0)).h(px(24.0)).rounded(px(3.5)).bg(rgb(pal.aqua)))
                                    .child(div().w(px(20.0)).h(px(30.0)).rounded(px(3.5)).bg(rgb(pal.green)))
                                    .child(div().w(px(13.0)).h(px(18.0)).rounded(px(3.5)).bg(rgb(pal.purple))),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(pal.fg0))
                                    .child(pal.name),
                            )
                            .when(active, |d| {
                                d.child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(pal.accent))
                                        .child("✓"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(3.5))
                            .child(div().size(px(7.0)).rounded(px(99.0)).bg(rgb(pal.accent)))
                            .child(div().size(px(7.0)).rounded(px(99.0)).bg(rgb(pal.green)))
                            .child(div().size(px(7.0)).rounded(px(99.0)).bg(rgb(pal.aqua)))
                            .child(div().size(px(7.0)).rounded(px(99.0)).bg(rgb(pal.purple))),
                    ),
            )
    }
}
