pub mod align;
pub mod export;
pub mod icons;
pub mod packages;
pub mod spatial;
pub mod systems;
pub mod viewport;
pub mod vision_ai;

use gpui::prelude::FluentBuilder;
use gpui::*;
use sentinel_twin::theme::{ThemePalette, THEMES};

use crate::state::{ActiveProject, ActiveTextField, SentinelStudioView, StudioWorkspace};
use crate::ui::icons::{icon, IconKind};
use crate::ui::viewport::hex_alpha;

impl Render for SentinelStudioView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let pending_count = self.pending_detection_count();

        div()
            .id("sentinel-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _window, cx| {
                let prev_seq = this.chord_seq;
                let clip = cx.read_from_clipboard().and_then(|c| c.text());
                if this.handle_key_down(ev, clip, cx) {
                    if this.chord_seq != prev_seq && this.pending_chord.is_some() {
                        let expected_seq = this.chord_seq;
                        cx.spawn(async move |weak, cx| {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(1250))
                                .await;
                            let _ = weak.update(cx, |view, cx| {
                                if view.chord_seq == expected_seq && view.active_chord().is_none() {
                                    view.pending_chord = None;
                                    cx.notify();
                                }
                            });
                        })
                        .detach();
                    }
                    cx.notify();
                }
            }))
            .on_key_up(cx.listener(|this, ev: &KeyUpEvent, _window, cx| {
                if this.handle_key_up(ev) {
                    cx.notify();
                }
            }))
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(t.bg0_h))
            .text_color(rgb(t.fg1))
            .child(self.render_unified_titlebar(pending_count, cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .relative()
                    .child(self.render_active_workspace(cx))
                    .when(self.show_houses_popover, |d| {
                        d.child(self.render_houses_popover(cx))
                    })
                    .when(self.show_theme_drawer, |d| {
                        d.child(self.render_theme_popover(cx))
                    })
                    .when(self.show_command_palette, |d| {
                        d.child(self.render_command_palette(cx))
                    })
                    .when(self.show_shortcuts_modal, |d| {
                        d.child(self.render_shortcuts_modal(cx))
                    })
                    .when_some(self.active_chord(), |d, ch| {
                        d.child(self.render_chord_hud(ch))
                    }),
            )
            .child(self.render_status_bar(pending_count, cx))
    }
}

fn workspace_icon(ws: StudioWorkspace) -> IconKind {
    match ws {
        StudioWorkspace::SpatialRig => IconKind::Cube,
        StudioWorkspace::SystemsGraph => IconKind::Zap,
        StudioWorkspace::AiVision => IconKind::Sparkles,
        StudioWorkspace::AlignMaps => IconKind::Compass,
        StudioWorkspace::PackagesLan => IconKind::Smartphone,
        StudioWorkspace::ExportPreview => IconKind::Sliders,
    }
}

impl SentinelStudioView {
    fn render_unified_titlebar(
        &self,
        pending_count: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme;
        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(42.0))
            .pl(px(80.0))
            .pr(px(14.0))
            .bg(rgb(t.bg0_h))
            .border_b_1()
            .border_color(hex_alpha(t.fg1, 0.06))
            // Left: Minimal M.F. Miller Brand Mark + Quiet Project Switcher
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.0))
                            .child(
                                div()
                                    .size(px(16.0))
                                    .rounded(px(4.5))
                                    .bg(rgb(t.bg1))
                                    .border_1()
                                    .border_color(hex_alpha(t.fg1, 0.14))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        div()
                                            .size(px(5.0))
                                            .rounded(px(99.0))
                                            .bg(rgb(t.accent)),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(t.fg0))
                                    .child("Sentinel"),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(hex_alpha(t.fg1, 0.18))
                            .child("/"),
                    )
                    .child(
                        div()
                            .id("btn-switch-project")
                            .h(px(26.0))
                            .px(px(9.0))
                            .rounded(px(6.0))
                            .bg(if self.show_houses_popover { rgb(t.bg2) } else { rgb(t.bg0) })
                            .border_1()
                            .border_color(hex_alpha(t.fg1, if self.show_houses_popover { 0.18 } else { 0.08 }))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(t.fg0))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(t.bg1)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_houses_popover = !this.show_houses_popover;
                                this.show_theme_drawer = false;
                                this.show_command_palette = false;
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .size(px(5.5))
                                    .rounded(px(99.0))
                                    .bg(if self.cfg.active_project == ActiveProject::MyHouse {
                                        rgb(t.green)
                                    } else {
                                        rgb(t.muted)
                                    }),
                            )
                            .child(self.active_house_label())
                            .child(div().text_color(rgb(t.muted)).child("▾")),
                    )
                    .when(self.workspace == StudioWorkspace::SpatialRig, |d| {
                        d.child(
                            div()
                                .id("btn-toggle-left-sidebar")
                                .size(px(26.0))
                                .rounded(px(6.0))
                                .bg(if self.show_left_sidebar { rgb(t.bg1) } else { hex_alpha(t.bg0, 0.0) })
                                .border_1()
                                .border_color(if self.show_left_sidebar {
                                    hex_alpha(t.fg1, 0.10)
                                } else {
                                    hex_alpha(t.fg1, 0.06)
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xs()
                                .text_color(if self.show_left_sidebar { rgb(t.fg0) } else { rgb(t.muted) })
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(t.bg2)).text_color(rgb(t.fg0)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.show_left_sidebar = !this.show_left_sidebar;
                                    this.status_line = if this.show_left_sidebar {
                                        "Left sidebar shown".into()
                                    } else {
                                        "Left sidebar collapsed (⌘B)".into()
                                    };
                                    cx.notify();
                                }))
                                .child("◧"),
                        )
                    }),
            )
            // Center: Razor-clean 6-tab Segmented Bar
            .child(
                div()
                    .h(px(28.0))
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .p(px(2.5))
                    .rounded(px(7.5))
                    .bg(rgb(t.bg0))
                    .border_1()
                    .border_color(hex_alpha(t.fg1, 0.07))
                    .children(StudioWorkspace::ALL.iter().enumerate().map(|(i, &ws)| {
                        let active = self.workspace == ws;
                        let has_badge = ws == StudioWorkspace::AiVision && pending_count > 0;
                        let ic_col = if active { t.fg0 } else { t.muted };
                        div()
                            .id(("ws-tab", i))
                            .h(px(22.0))
                            .px(px(9.0))
                            .rounded(px(5.0))
                            .bg(if active {
                                rgb(t.bg2)
                            } else {
                                hex_alpha(t.bg0, 0.0)
                            })
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .text_xs()
                            .font_weight(if active {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if active { rgb(t.fg0) } else { rgb(t.muted) })
                            .cursor_pointer()
                            .hover(|s| s.text_color(rgb(t.fg0)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.workspace = ws;
                                this.show_theme_drawer = false;
                                this.show_command_palette = false;
                                this.active_field = None;
                                cx.notify();
                            }))
                            .child(icon(workspace_icon(ws), 12.0, ic_col))
                            .child(ws.label())
                            .when(has_badge, |d| {
                                d.child(
                                    div()
                                        .size(px(5.0))
                                        .rounded(px(99.0))
                                        .bg(rgb(t.accent)),
                                )
                            })
                    })),
            )
            // Right: Uniform 26px Controls (AI Progress · Push · ⌘K Keycaps · Live Dot · Theme · Inspector)
            .child({
                let pipe = self.pipeline_snapshot();
                let push_snap = self
                    .sentinel_push_state
                    .lock()
                    .map(|s| s.clone())
                    .unwrap_or_default();
                let push_lbl = if push_snap.active {
                    if push_snap.total > 0 {
                        format!("Pushing {}/{}", push_snap.completed, push_snap.total)
                    } else {
                        "Pushing…".to_string()
                    }
                } else {
                    "Push".to_string()
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .when(pipe.running, |d| {
                        d.child(
                            div()
                                .id("btn-titlebar-pipeline-status")
                                .h(px(26.0))
                                .px(px(9.0))
                                .rounded(px(6.0))
                                .bg(hex_alpha(t.accent, 0.14))
                                .border_1()
                                .border_color(hex_alpha(t.accent, 0.35))
                                .flex()
                                .items_center()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(t.accent))
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.workspace = StudioWorkspace::AiVision;
                                    cx.notify();
                                }))
                                .child(format!("AI {:.0}%", pipe.progress * 100.0)),
                        )
                    })
                    .child(
                        div()
                            .id("btn-titlebar-quick-push")
                            .h(px(26.0))
                            .px(px(9.0))
                            .rounded(px(6.0))
                            .bg(if push_snap.active {
                                hex_alpha(t.accent, 0.18)
                            } else {
                                rgb(t.bg0)
                            })
                            .border_1()
                            .border_color(if push_snap.active {
                                hex_alpha(t.accent, 0.42)
                            } else {
                                hex_alpha(t.fg1, 0.08)
                            })
                            .flex()
                            .items_center()
                            .gap(px(5.5))
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if push_snap.active { rgb(t.accent) } else { rgb(t.fg1) })
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(t.bg1)).text_color(rgb(t.fg0)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.push_stwin_to_sentinel_now(cx);
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .size(px(5.0))
                                    .rounded(px(99.0))
                                    .bg(if push_snap.active { rgb(t.accent) } else { rgb(t.green) }),
                            )
                            .child(push_lbl),
                    )
                    .child(
                        div()
                            .id("btn-open-cmdk")
                            .h(px(26.0))
                            .px(px(6.0))
                            .rounded(px(6.0))
                            .bg(rgb(t.bg0))
                            .border_1()
                            .border_color(hex_alpha(t.fg1, 0.08))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(t.bg1)).border_color(hex_alpha(t.fg1, 0.16)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_command_palette(window, cx);
                                cx.notify();
                            }))
                            .child(keycap_shortcut(t, "⌘K")),
                    )
                    .child(
                        div()
                            .id("btn-open-webgl")
                            .size(px(26.0))
                            .rounded(px(6.0))
                            .bg(rgb(t.bg0))
                            .border_1()
                            .border_color(hex_alpha(t.fg1, 0.08))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(t.bg1)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_threejs_preview();
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .size(px(6.5))
                                    .rounded(px(99.0))
                                    .bg(if self.cfg.embedded_server_active {
                                        rgb(t.green)
                                    } else {
                                        rgb(t.muted)
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-theme-popover")
                            .size(px(26.0))
                            .rounded(px(6.0))
                            .bg(if self.show_theme_drawer {
                                rgb(t.bg2)
                            } else {
                                rgb(t.bg0)
                            })
                            .border_1()
                            .border_color(hex_alpha(t.fg1, 0.08))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(t.bg1)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_theme_drawer = !this.show_theme_drawer;
                                this.show_command_palette = false;
                                cx.notify();
                            }))
                            .child(div().size(px(8.5)).rounded(px(99.0)).bg(rgb(t.accent))),
                    )
                    .when(self.workspace == StudioWorkspace::SpatialRig, |d| {
                        d.child(
                            div()
                                .id("btn-toggle-right-sidebar")
                                .size(px(26.0))
                                .rounded(px(6.0))
                                .bg(if self.show_right_sidebar { rgb(t.bg1) } else { hex_alpha(t.bg0, 0.0) })
                                .border_1()
                                .border_color(if self.show_right_sidebar {
                                    hex_alpha(t.fg1, 0.10)
                                } else {
                                    hex_alpha(t.fg1, 0.06)
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xs()
                                .text_color(if self.show_right_sidebar { rgb(t.fg0) } else { rgb(t.muted) })
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(t.bg2)).text_color(rgb(t.fg0)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.show_right_sidebar = !this.show_right_sidebar;
                                    this.status_line = if this.show_right_sidebar {
                                        "Right inspector shown".into()
                                    } else {
                                        "Right inspector collapsed (⇧⌘B)".into()
                                    };
                                    cx.notify();
                                }))
                                .child("◨"),
                        )
                    })
            })
    }

    fn render_active_workspace(&self, cx: &mut Context<Self>) -> AnyElement {
        match self.workspace {
            StudioWorkspace::SpatialRig => self.render_spatial_workspace(cx).into_any_element(),
            StudioWorkspace::SystemsGraph => self.render_systems_workspace(cx).into_any_element(),
            StudioWorkspace::AiVision => self.render_ai_vision_workspace(cx).into_any_element(),
            StudioWorkspace::AlignMaps => self.render_align_workspace(cx).into_any_element(),
            StudioWorkspace::PackagesLan => self.render_packages_workspace(cx).into_any_element(),
            StudioWorkspace::ExportPreview => self.render_export_workspace(cx).into_any_element(),
        }
    }

    fn render_houses_popover(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let active_id = self.house_registry.active_house_id.clone();

        div()
            .id("houses-popover")
            .absolute()
            .top(px(8.0))
            .left(px(140.0))
            .w(px(320.0))
            .p(px(12.0))
            .rounded(px(12.0))
            .bg(rgb(t.bg0))
            .border_1()
            .border_color(hex_alpha(t.fg1, 0.14))
            .shadow(popover_shadow())
            .flex()
            .flex_col()
            .gap(px(10.0))
            .on_scroll(|_, _, cx| {
                cx.stop_propagation();
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(t.fg0))
                            .child("Houses"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(t.muted))
                            .child(format!("{} workspaces", self.house_registry.houses.len())),
                    ),
            )
            // House List
            .child(
                div()
                    .id("houses-list-scroll")
                    .max_h(px(210.0))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .children(self.house_registry.houses.iter().enumerate().map(|(i, h)| {
                        let is_active = h.id == active_id;
                        let hid = h.id.clone();
                        let hid_del = h.id.clone();
                        let can_delete = h.id != "my_house" && h.id != "demo";
                        let subtitle = h
                            .address
                            .clone()
                            .unwrap_or_else(|| format!("{} stories", h.stories));
                        div()
                            .id(("house-row", i))
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(8.0))
                            .bg(if is_active { rgb(t.bg1) } else { hex_alpha(t.bg0, 0.0) })
                            .border_1()
                            .border_color(if is_active {
                                hex_alpha(t.accent, 0.40)
                            } else {
                                hex_alpha(t.bg0, 0.0)
                            })
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(t.bg1)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.switch_to_house(&hid);
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .size(px(6.0))
                                            .rounded(px(99.0))
                                            .bg(if is_active {
                                                rgb(t.green)
                                            } else {
                                                hex_alpha(t.fg1, 0.22)
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(rgb(t.fg0))
                                                    .truncate()
                                                    .child(h.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(10.0))
                                                    .text_color(rgb(t.muted))
                                                    .truncate()
                                                    .child(subtitle),
                                            ),
                                    ),
                            )
                            .when(can_delete, |row| {
                                row.child(
                                    div()
                                        .id(("house-del", i))
                                        .p(px(4.0))
                                        .rounded(px(5.0))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(hex_alpha(t.red, 0.18)))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.delete_house_by_id(&hid_del);
                                            cx.notify();
                                        }))
                                        .child(icon(IconKind::Trash, 11.0, t.muted)),
                                )
                            })
                    })),
            )
            // Inline + New House Creator
            .child(
                div()
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(hex_alpha(t.fg1, 0.08))
                    .flex()
                    .flex_col()
                    .gap(px(7.0))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(t.muted))
                            .child("New House"),
                    )
                    .child(self.render_inline_input(
                        "ed-new-house-name",
                        ActiveTextField::NewHouseName,
                        self.new_house_name.clone(),
                        "House name (e.g. Lake Cabin, Oak St)…",
                        false,
                        cx,
                    ))
                    .child(self.render_inline_input(
                        "ed-new-house-addr",
                        ActiveTextField::NewHouseAddress,
                        self.new_house_address.clone(),
                        "Address or city (optional, for lot GPS)…",
                        false,
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(3.0))
                                    .children([1u8, 2, 3].into_iter().map(|s| {
                                        let on = self.new_house_stories == s;
                                        div()
                                            .id(("new-house-st", s as usize))
                                            .h(px(26.0))
                                            .px(px(8.0))
                                            .rounded(px(6.0))
                                            .bg(if on { rgb(t.bg2) } else { rgb(t.bg0_h) })
                                            .border_1()
                                            .border_color(if on {
                                                hex_alpha(t.accent, 0.5)
                                            } else {
                                                hex_alpha(t.fg1, 0.07)
                                            })
                                            .flex()
                                            .items_center()
                                            .text_xs()
                                            .text_color(if on { rgb(t.fg0) } else { rgb(t.muted) })
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.new_house_stories = s;
                                                cx.notify();
                                            }))
                                            .child(format!("{s}F"))
                                    })),
                            )
                            .child(primary_btn(
                                t,
                                "btn-create-new-house",
                                "+ Create House",
                                cx.listener(|this, _, _, cx| {
                                    this.create_and_switch_house();
                                    cx.notify();
                                }),
                            )),
                    ),
            )
    }

    fn render_theme_popover(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        div()
            .absolute()
            .top(px(8.0))
            .right(px(14.0))
            .w(px(280.0))
            .p(px(10.0))
            .rounded(px(12.0))
            .bg(rgb(t.bg0))
            .border_1()
            .border_color(hex_alpha(t.fg1, 0.14))
            .shadow(popover_shadow())
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .px(px(6.0))
                    .pb(px(4.0))
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(t.muted))
                            .child("Appearance"),
                    )
                    .child(
                        div()
                            .id("btn-close-theme-drawer")
                            .text_xs()
                            .text_color(rgb(t.muted))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_theme_drawer = false;
                                cx.notify();
                            }))
                            .child("✕"),
                    ),
            )
            .children(THEMES.iter().enumerate().map(|(i, pal)| {
                let active = pal.id == t.id;
                let tid = pal.id;
                div()
                    .id(("drawer-theme", i))
                    .px(px(8.0))
                    .py(px(7.0))
                    .rounded(px(7.0))
                    .bg(if active { rgb(t.bg1) } else { hex_alpha(t.bg0, 0.0) })
                    .flex()
                    .items_center()
                    .justify_between()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(t.bg1)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_theme(tid);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .size(px(12.0))
                                    .rounded(px(4.0))
                                    .bg(rgb(pal.bg0_h))
                                    .border_1()
                                    .border_color(rgb(pal.accent)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(if active {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if active { rgb(t.fg0) } else { rgb(t.fg1) })
                                    .child(pal.name),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(3.0))
                            .child(swatch(pal.accent))
                            .child(swatch(pal.green))
                            .child(swatch(pal.aqua))
                            .child(swatch(pal.yellow)),
                    )
            }))
    }

    fn render_command_palette(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let items = self.filtered_command_items();
        let sel = self.cmd_selected_idx.min(items.len().saturating_sub(1));

        div()
            .id("cmdk-backdrop")
            .absolute()
            .inset_0()
            .bg(hex_alpha(0x000000, 0.48))
            .flex()
            .justify_center()
            .items_start()
            .pt(px(84.0))
            .on_scroll(|_, _, cx| {
                cx.stop_propagation();
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.show_command_palette = false;
                this.cmd_query.clear();
                cx.notify();
            }))
            .child(
                div()
                    .id("cmdk-modal")
                    .w(px(540.0))
                    .rounded(px(14.0))
                    .bg(rgb(t.bg0))
                    .border_1()
                    .border_color(hex_alpha(t.fg1, 0.14))
                    .shadow(popover_shadow())
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    // Search Input Header
                    .child(
                        div()
                            .px(px(16.0))
                            .py(px(13.0))
                            .border_b_1()
                            .border_color(hex_alpha(t.fg1, 0.08))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex_1()
                                    .text_sm()
                                    .text_color(if self.cmd_query.is_empty() {
                                        rgb(t.muted)
                                    } else {
                                        rgb(t.fg0)
                                    })
                                    .child(if self.cmd_query.is_empty() {
                                        "Type a command or jump to equipment…".to_string()
                                    } else {
                                        format!("{}|", self.cmd_query)
                                    }),
                            )
                            .child(keycap(t, "Esc")),
                    )
                    // Scrollable Results List (tracks keyboard Tab / Arrow navigation cleanly!)
                    .child(
                        div()
                            .id("cmdk-results")
                            .p(px(6.0))
                            .max_h(px(360.0))
                            .overflow_y_scroll()
                            .track_scroll(&self.cmd_scroll_handle)
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .when(items.is_empty(), |d| {
                                d.child(
                                    div()
                                        .py(px(24.0))
                                        .flex()
                                        .justify_center()
                                        .text_xs()
                                        .text_color(rgb(t.muted))
                                        .child("No matching commands"),
                                )
                            })
                            .children(items.into_iter().enumerate().map(|(i, item)| {
                                let active = i == sel;
                                let action = item.action.clone();
                                div()
                                    .id(("cmdk-item", i))
                                    .flex_shrink_0()
                                    .px(px(12.0))
                                    .py(px(8.0))
                                    .rounded(px(8.0))
                                    .bg(if active { rgb(t.bg1) } else { hex_alpha(t.bg0, 0.0) })
                                    .border_1()
                                    .border_color(if active {
                                        hex_alpha(t.fg1, 0.10)
                                    } else {
                                        hex_alpha(t.bg0, 0.0)
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(t.bg1)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.execute_command_action(action.clone(), cx);
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(10.0))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(t.muted))
                                                    .w(px(76.0))
                                                    .child(item.group),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(if active { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                                                    .text_color(if active { rgb(t.fg0) } else { rgb(t.fg1) })
                                                    .child(item.label),
                                            ),
                                    )
                                    .when(!item.shortcut.is_empty(), |d| {
                                        d.child(keycap_shortcut(t, item.shortcut))
                                    })
                            })),
                    )
                    // Palette Footer Keycap Hints
                    .child(
                        div()
                            .px(px(14.0))
                            .py(px(9.0))
                            .border_t_1()
                            .border_color(hex_alpha(t.fg1, 0.07))
                            .bg(rgb(t.bg0_h))
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_xs()
                            .text_color(rgb(t.muted))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .child(keycap(t, "Tab"))
                                            .child(keycap(t, "↓"))
                                            .child(keycap(t, "↑"))
                                            .child("Navigate"),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .child(keycap(t, "↵"))
                                            .child("Run"),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .child(keycap(t, "?"))
                                    .child("All Shortcuts"),
                            ),
                    ),
            )
    }

    /// Floating Vim/Linear-style Chord HUD pill displayed briefly while waiting for the 2nd key.
    fn render_chord_hud(&self, prefix: char) -> impl IntoElement {
        let t = self.theme;
        let (group_label, hints): (&str, &[(&str, &str)]) = match prefix {
            'g' => ("Go To", &[("h", "3D"), ("s", "Systems"), ("v", "Vision"), ("p", "Plans"), ("c", "Capture"), (",", "Settings")]),
            'v' => ("View", &[("3", "3D"), ("i", "Iso"), ("2", "2D"), ("o", "Orbit"), ("p", "Pan"), ("m", "Move"), ("n", "Night"), ("d", "Decor"), ("r", "Reset")]),
            'l' => ("Layers", &[("w", "Walls"), ("m", "MEP"), ("p", "Pins"), ("l", "Labels"), ("o", "Outage"), ("b", "Rooms"), ("i", "Inspector"), ("f", "Full 3D")]),
            'f' => ("Floors", &[("a", "All"), ("e", "Exterior"), ("r", "Frame"), ("1", "1st Fl"), ("0", "Lower"), ("s", "Site")]),
            't' => ("Tools", &[("n", "Next Theme"), ("p", "Themes"), ("u", "Undo"), ("r", "Redo"), ("s", "Sync")]),
            _ => ("Chord", &[]),
        };

        div()
            .absolute()
            .bottom(px(56.0))
            .left(px(14.0))
            .right(px(14.0))
            .flex()
            .justify_center()
            .child(
                div()
                    .px(px(14.0))
                    .py(px(9.0))
                    .rounded(px(11.0))
                    .bg(hex_alpha(t.bg0, 0.96))
                    .border_1()
                    .border_color(hex_alpha(t.accent, 0.45))
                    .shadow(popover_shadow())
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(keycap(t, prefix.to_string()))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(t.accent))
                                    .child(group_label),
                            ),
                    )
                    .child(div().w(px(1.0)).h(px(14.0)).bg(hex_alpha(t.fg1, 0.12)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .children(hints.iter().map(|(k, lbl)| {
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.5))
                                    .child(keycap(t, *k))
                                    .child(div().text_xs().text_color(rgb(t.fg1)).child(*lbl))
                            })),
                    ),
            )
    }

    /// Clean `?` Keyboard Shortcuts Reference Modal with sculpted keycaps & chord sequences.
    fn render_shortcuts_modal(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;

        let section = |title: &'static str, rows: &[(&'static str, &'static str)]| {
            div()
                .flex_1()
                .min_w(px(0.0))
                .p(px(14.0))
                .rounded(px(10.0))
                .bg(rgb(t.bg0_h))
                .border_1()
                .border_color(hex_alpha(t.fg1, 0.06))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(t.accent))
                        .child(title),
                )
                .children(rows.iter().map(|(label, sc)| {
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(t.fg1))
                                .child(*label),
                        )
                        .child(keycap_shortcut(t, sc))
                }))
        };

        div()
            .id("shortcuts-backdrop")
            .absolute()
            .inset_0()
            .bg(hex_alpha(0x000000, 0.56))
            .flex()
            .justify_center()
            .items_center()
            .p(px(28.0))
            .on_scroll(|_, _, cx| {
                cx.stop_propagation();
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.show_shortcuts_modal = false;
                cx.notify();
            }))
            .child(
                div()
                    .id("shortcuts-modal")
                    .w(px(720.0))
                    .max_h(px(580.0))
                    .rounded(px(14.0))
                    .bg(rgb(t.bg0))
                    .border_1()
                    .border_color(hex_alpha(t.fg1, 0.14))
                    .shadow(popover_shadow())
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    // Header
                    .child(
                        div()
                            .px(px(20.0))
                            .py(px(14.0))
                            .border_b_1()
                            .border_color(hex_alpha(t.fg1, 0.08))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(t.fg0))
                                            .child("Keyboard Shortcuts"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(t.muted))
                                            .child("Tap keys in sequence for Vim-style chords (no holding required)"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-close-shortcuts")
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_shortcuts_modal = false;
                                        cx.notify();
                                    }))
                                    .child(keycap(t, "Esc")),
                            ),
                    )
                    // Scrollable 2-Column Shortcut Grid
                    .child(
                        div()
                            .id("shortcuts-scroll")
                            .flex_1()
                            .min_h(px(0.0))
                            .overflow_y_scroll()
                            .p(px(18.0))
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .items_start()
                                    .gap(px(12.0))
                                    .child(section(
                                        "Go To (Chord)",
                                        &[
                                            ("3D Viewport", "g h"),
                                            ("Systems", "g s"),
                                            ("AI Vision", "g v"),
                                            ("Plans & Align", "g p"),
                                            ("Capture & QR", "g c"),
                                            ("Settings", "g ,"),
                                        ],
                                    ))
                                    .child(section(
                                        "Viewport & Tools (Chord)",
                                        &[
                                            ("3D PBR / Iso / 2D", "v 3"),
                                            ("Isometric / 2D Plan", "v i"),
                                            ("Orbit / Pan / Move", "v m"),
                                            ("Night / Dusk Glow", "v n"),
                                            ("Cycle Seasonal Decor", "v d"),
                                            ("Reset Camera", "v r"),
                                        ],
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_start()
                                    .gap(px(12.0))
                                    .child(section(
                                        "Layers & Sidebars (Chord)",
                                        &[
                                            ("Toggle Walls (X-Ray)", "l w"),
                                            ("Toggle MEP Runs", "l m"),
                                            ("Toggle Camera Pins", "l p"),
                                            ("Toggle Labels", "l l"),
                                            ("Toggle Outage Overlay", "l o"),
                                            ("Rooms / Inspector / Full", "l f"),
                                        ],
                                    ))
                                    .child(section(
                                        "Onion-Peel Floors (Chord)",
                                        &[
                                            ("All Layers", "f a"),
                                            ("Exterior Shell", "f e"),
                                            ("Structural Framing", "f r"),
                                            ("1st Floor", "f 1"),
                                            ("Lower Level", "f 0"),
                                            ("Site & Lot", "f s"),
                                        ],
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_start()
                                    .gap(px(12.0))
                                    .child(section(
                                        "Quick Keys & Palette",
                                        &[
                                            ("Command Palette", "⌘K"),
                                            ("Search Assets", "/"),
                                            ("Keyboard Shortcuts", "?"),
                                            ("Undo / Redo", "u"),
                                            ("Night / Day Toggle", "n"),
                                            ("Next Theme / Sync", "t n"),
                                        ],
                                    ))
                                    .child(section(
                                        "Camera & Modifiers",
                                        &[
                                            ("Pan Camera", "W"),
                                            ("Zoom In / Out", "+"),
                                            ("Reset View", "0"),
                                            ("Undo / Redo", "⌘Z"),
                                            ("Toggle Sidebars", "⌘B"),
                                            ("Reload Database", "⌘R"),
                                        ],
                                    )),
                            ),
                    ),
            )
    }

    fn render_status_bar(&self, pending_count: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let hint = if self.active_field.is_some() {
            "Enter to save · Esc to cancel".to_string()
        } else {
            self.status_line.clone()
        };
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .h(px(22.0))
            .px(px(14.0))
            .bg(rgb(t.bg0))
            .border_t_1()
            .border_color(hex_alpha(t.fg1, 0.06))
            .text_xs()
            .text_color(if self.active_field.is_some() {
                rgb(t.accent)
            } else {
                rgb(t.muted)
            })
            .child(div().flex_1().min_w(px(0.0)).truncate().child(hint))
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_color(rgb(t.muted))
                            .child(format!(
                                "{} rooms · {} assets{}",
                                self.scene.rooms.len(),
                                self.scene.equipment.len(),
                                if pending_count > 0 {
                                    format!(" · {pending_count} pending")
                                } else {
                                    String::new()
                                }
                            )),
                    )
                    .child(
                        div()
                            .id("btn-status-shortcuts")
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .cursor_pointer()
                            .hover(|s| s.text_color(rgb(t.fg0)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_shortcuts_modal = !this.show_shortcuts_modal;
                                this.show_command_palette = false;
                                this.show_theme_drawer = false;
                                cx.notify();
                            }))
                            .child(keycap(t, "?"))
                            .child("Shortcuts"),
                    ),
            )
    }

    /// Reusable native inline text input box (click to type, Enter to save, ⌘V paste).
    pub fn render_inline_input(
        &self,
        id: impl Into<ElementId>,
        field: ActiveTextField,
        current_value: String,
        placeholder: &'static str,
        masked: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme;
        let is_editing = self.active_field == Some(field);
        let init_val = current_value.clone();

        let shown = if is_editing {
            format!("{}|", self.field_draft)
        } else if current_value.is_empty() {
            placeholder.to_string()
        } else if masked && current_value.len() > 8 {
            format!(
                "{}••••••{}",
                &current_value[..4],
                &current_value[current_value.len() - 4..]
            )
        } else {
            current_value.clone()
        };

        let is_placeholder = !is_editing && current_value.is_empty();

        div()
            .id(id)
            .px(px(10.0))
            .py(px(7.0))
            .rounded(px(8.0))
            .bg(rgb(t.bg0_h))
            .border_1()
            .border_color(if is_editing {
                rgb(t.accent)
            } else {
                hex_alpha(t.fg1, 0.10)
            })
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .cursor_text()
            .hover(|s| s.border_color(hex_alpha(t.accent, 0.55)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.begin_edit_field(field, init_val.clone(), window, cx);
                cx.notify();
            }))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_xs()
                    .text_color(if is_editing {
                        rgb(t.fg0)
                    } else if is_placeholder {
                        rgb(t.muted)
                    } else {
                        rgb(t.fg1)
                    })
                    .truncate()
                    .child(shown),
            )
            .when(!is_editing, |d| d.child(icon(IconKind::Pencil, 11.0, t.muted)))
            .when(is_editing, |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(rgb(t.accent))
                        .child("↵"),
                )
            })
    }
}

pub fn card_shadow() -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: Hsla { h: 0.0, s: 0.0, l: 0.0, a: 0.24 },
        offset: point(px(0.0), px(4.0)),
        blur_radius: px(16.0),
        spread_radius: px(0.0),
        inset: false,
    }]
}

pub fn popover_shadow() -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: Hsla { h: 0.0, s: 0.0, l: 0.0, a: 0.42 },
        offset: point(px(0.0), px(10.0)),
        blur_radius: px(28.0),
        spread_radius: px(0.0),
        inset: false,
    }]
}

pub fn swatch(color: u32) -> impl IntoElement {
    div().size(px(7.0)).rounded(px(99.0)).bg(rgb(color))
}

pub fn subtle_tag(label: impl Into<SharedString>, color_hex: u32) -> impl IntoElement {
    div()
        .px(px(8.0))
        .py(px(2.5))
        .rounded(px(6.0))
        .bg(hex_alpha(color_hex, 0.14))
        .text_color(rgb(color_hex))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .child(label.into())
}

pub fn panel_card(t: &ThemePalette) -> Div {
    div()
        .min_w(px(0.0))
        .p(px(22.0))
        .rounded(px(14.0))
        .bg(rgb(t.bg0))
        .border_1()
        .border_color(hex_alpha(t.fg1, 0.08))
        .shadow(card_shadow())
        .flex()
        .flex_col()
        .gap(px(14.0))
}

pub fn editorial_page(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex_1()
        .min_h(px(0.0))
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
}

pub fn editorial_inner() -> Div {
    div()
        .w_full()
        .max_w(px(1040.0))
        .flex_shrink_0()
        .px(px(36.0))
        .pt(px(28.0))
        .pb(px(72.0))
        .flex()
        .flex_col()
        .gap(px(20.0))
}

/// Tactile physical macOS keycap (raised cap surface, crisp hairline rim, 2px bottom bevel).
pub fn keycap(t: &ThemePalette, label: impl Into<SharedString>) -> Div {
    div()
        .h(px(18.0))
        .min_w(px(18.0))
        .px(px(4.5))
        .rounded(px(4.5))
        .bg(rgb(t.bg1))
        .border_t_1()
        .border_l_1()
        .border_r_1()
        .border_b_2()
        .border_color(hex_alpha(t.fg1, 0.16))
        .shadow(vec![BoxShadow {
            color: hsla(0.0, 0.0, 0.0, 0.32),
            offset: point(px(0.0), px(1.0)),
            blur_radius: px(1.5),
            spread_radius: px(0.0),
            inset: false,
        }])
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(10.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(t.fg1))
        .child(label.into())
}

/// Renders a shortcut string like `"⌘K"`, `"⇧⌘B"`, `"g s"` (sequential chord), or `"ESC"` as physical keycaps.
pub fn keycap_shortcut(t: &ThemePalette, shortcut: &str) -> Div {
    let trimmed = shortcut.trim();
    if trimmed.contains(' ') {
        // Vim / Linear sequential chord (e.g., "g s" -> [g] then [s])
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        let mut row = div().flex_shrink_0().flex().items_center().gap(px(3.5));
        for (idx, part) in parts.iter().enumerate() {
            if idx > 0 {
                row = row.child(
                    div()
                        .text_size(px(9.5))
                        .text_color(rgb(t.muted))
                        .child("then"),
                );
            }
            row = row.child(keycap(t, (*part).to_string()));
        }
        return row;
    }

    let mut keys: Vec<String> = Vec::new();
    if trimmed.eq_ignore_ascii_case("esc") {
        keys.push("Esc".to_string());
    } else if trimmed.eq_ignore_ascii_case("enter") || trimmed == "↵" {
        keys.push("↵".to_string());
    } else if trimmed.eq_ignore_ascii_case("tab") {
        keys.push("Tab".to_string());
    } else {
        for ch in trimmed.chars() {
            if ch.is_whitespace() || ch == '+' {
                continue;
            }
            keys.push(ch.to_string());
        }
    }
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(2.5))
        .children(keys.into_iter().map(|k| keycap(t, k)))
}

pub fn primary_btn(
    t: &ThemePalette,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_shrink_0()
        .h(px(30.0))
        .px(px(13.0))
        .rounded(px(7.0))
        .bg(rgb(t.accent))
        .border_1()
        .border_color(hex_alpha(t.fg0, 0.12))
        .text_color(rgb(t.bg0_h))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .cursor_pointer()
        .hover(|s| s.opacity(0.90))
        .on_click(on_click)
        .child(label.into())
}

pub fn secondary_btn(
    t: &ThemePalette,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_shrink_0()
        .h(px(30.0))
        .px(px(13.0))
        .rounded(px(7.0))
        .bg(rgb(t.bg1))
        .border_1()
        .border_color(hex_alpha(t.fg1, 0.10))
        .text_color(rgb(t.fg0))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(t.bg2)))
        .on_click(on_click)
        .child(label.into())
}

pub fn progress_bar(t: &ThemePalette, frac: f32, fill_hex: u32) -> impl IntoElement {
    let pct = (frac.clamp(0.0, 1.0) * 100.0).round();
    div()
        .w_full()
        .h(px(6.0))
        .rounded(px(99.0))
        .bg(rgb(t.bg1))
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(relative(pct / 100.0))
                .rounded(px(99.0))
                .bg(rgb(fill_hex)),
        )
}

pub fn kv_hairline_row(
    t: &ThemePalette,
    key: impl Into<SharedString>,
    val: impl Into<SharedString>,
) -> impl IntoElement {
    div()
        .py(px(6.0))
        .border_b_1()
        .border_color(hex_alpha(t.fg1, 0.06))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .text_xs()
        .child(div().text_color(rgb(t.muted)).child(key.into()))
        .child(
            div()
                .text_color(rgb(t.fg0))
                .font_weight(FontWeight::MEDIUM)
                .truncate()
                .child(val.into()),
        )
}
