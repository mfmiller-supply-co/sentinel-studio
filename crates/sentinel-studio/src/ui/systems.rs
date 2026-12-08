use gpui::prelude::FluentBuilder;
use gpui::*;

use crate::state::{SentinelStudioView, StudioWorkspace, ROUTE_DOMAINS, ROUTE_EDGE_TYPES};
use crate::ui::viewport::hex_alpha;
use crate::ui::{
    editorial_inner, editorial_page, panel_card, primary_btn, progress_bar, secondary_btn,
    subtle_tag,
};

impl SentinelStudioView {
    pub fn render_systems_workspace(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let offline_cnt = self
            .outage_report
            .as_ref()
            .map(|r| r.offline_nodes.len())
            .unwrap_or(0);
        let protected_cnt = self
            .outage_report
            .as_ref()
            .map(|r| r.protected_nodes.len())
            .unwrap_or(0);
        let total_power = (offline_cnt + protected_cnt).max(1);
        let resilience_ratio = protected_cnt as f32 / total_power as f32;

        let domain_sel = ROUTE_DOMAINS[self.route_domain_idx % ROUTE_DOMAINS.len()];
        let edge_sel = ROUTE_EDGE_TYPES[self.route_edge_type_idx % ROUTE_EDGE_TYPES.len()];

        // Count connections per domain
        let mut elec_runs = 0usize;
        let mut plmb_runs = 0usize;
        let mut hvac_runs = 0usize;
        let mut net_runs = 0usize;
        for c in &self.scene.connections {
            match c.domain.as_str() {
                "electrical" => elec_runs += 1,
                "plumbing" => plmb_runs += 1,
                "hvac" => hvac_runs += 1,
                _ => net_runs += 1,
            }
        }

        // Collect valves available for shutoff tracing
        let valves: Vec<(String, String)> = self
            .scene
            .equipment
            .iter()
            .filter(|eq| {
                eq.asset.asset_category == "plumbing"
                    && (eq.model.equipment_class.contains("valve")
                        || eq.asset.name.to_lowercase().contains("shutoff")
                        || eq.asset.name.to_lowercase().contains("valve"))
            })
            .map(|eq| (eq.asset.id.clone(), eq.asset.name.clone()))
            .collect();

        // Selected From / To names for live route composer summary
        let eq_len = self.scene.equipment.len();
        let src_idx = if eq_len > 0 { self.route_src_idx % eq_len } else { 0 };
        let dst_idx = if eq_len > 0 { self.route_dst_idx % eq_len } else { 0 };
        let src_name = self
            .scene
            .equipment
            .get(src_idx)
            .map(|e| e.asset.name.clone())
            .unwrap_or_else(|| "None".to_string());
        let dst_name = self
            .scene
            .equipment
            .get(dst_idx)
            .map(|e| e.asset.name.clone())
            .unwrap_or_else(|| "None".to_string());

        let stat_pill = |label: &'static str, count: usize, dot_hex: u32| {
            div()
                .flex_1()
                .min_w(px(0.0))
                .px(px(14.0))
                .py(px(11.0))
                .rounded(px(10.0))
                .bg(rgb(t.bg0))
                .border_1()
                .border_color(hex_alpha(t.fg1, 0.06))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.0))
                        .child(div().size(px(6.5)).rounded(px(99.0)).bg(rgb(dot_hex)))
                        .child(div().text_xs().text_color(rgb(t.muted)).child(label)),
                )
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(t.fg0))
                        .child(format!("{count}")),
                )
        };

        editorial_page("systems-scroll").child(
            editorial_inner()
                // Header
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(16.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_xl()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(t.fg0))
                                        .child("Systems"),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(t.muted))
                                        .child("MEP runs, outage resilience, and shutoff blast-radius"),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(secondary_btn(
                                    t,
                                    "btn-sys-view-3d",
                                    if self.show_outage_overlay {
                                        "View Outage in 3D"
                                    } else {
                                        "Show Runs in 3D"
                                    },
                                    cx.listener(|this, _, _, cx| {
                                        this.show_connections_layer = true;
                                        this.workspace = StudioWorkspace::SpatialRig;
                                        cx.notify();
                                    }),
                                ))
                                .child(subtle_tag(
                                    format!("{} runs", self.scene.connections.len()),
                                    t.aqua,
                                )),
                        ),
                )
                // Compact 4-domain summary bar
                .child(
                    div()
                        .w_full()
                        .flex()
                        .gap(px(10.0))
                        .child(stat_pill("Electrical", elec_runs, t.domain_hex("electrical")))
                        .child(stat_pill("Plumbing", plmb_runs, t.domain_hex("plumbing")))
                        .child(stat_pill("HVAC", hvac_runs, t.domain_hex("hvac")))
                        .child(stat_pill("Network & Site", net_runs, t.domain_hex("networking"))),
                )
                // Row 1: Power Outage Simulator + Water Shutoff Scope (side-by-side, bounded heights)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_start()
                        .gap(px(16.0))
                        // Left: Power Outage Simulator
                        .child(
                            panel_card(t)
                                .flex_1()
                                .min_w(px(0.0))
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
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(rgb(t.fg0))
                                                        .child("Power Outage"),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(rgb(t.muted))
                                                        .child(format!("{:.0}% online", resilience_ratio * 100.0)),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .p(px(2.5))
                                                .rounded(px(8.0))
                                                .bg(rgb(t.bg0_h))
                                                .border_1()
                                                .border_color(hex_alpha(t.fg1, 0.07))
                                                .flex()
                                                .gap(px(2.0))
                                                .child(
                                                    div()
                                                        .id("btn-outage-backup-on")
                                                        .px(px(10.0))
                                                        .py(px(4.0))
                                                        .rounded(px(5.5))
                                                        .bg(if self.outage_backup_active {
                                                            rgb(t.bg2)
                                                        } else {
                                                            hex_alpha(t.bg0, 0.0)
                                                        })
                                                        .text_xs()
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(if self.outage_backup_active {
                                                            rgb(t.fg0)
                                                        } else {
                                                            rgb(t.muted)
                                                        })
                                                        .cursor_pointer()
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.toggle_outage_backup(true);
                                                            cx.notify();
                                                        }))
                                                        .child("UPS On"),
                                                )
                                                .child(
                                                    div()
                                                        .id("btn-outage-backup-off")
                                                        .px(px(10.0))
                                                        .py(px(4.0))
                                                        .rounded(px(5.5))
                                                        .bg(if !self.outage_backup_active {
                                                            rgb(t.bg2)
                                                        } else {
                                                            hex_alpha(t.bg0, 0.0)
                                                        })
                                                        .text_xs()
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(if !self.outage_backup_active {
                                                            rgb(t.red)
                                                        } else {
                                                            rgb(t.muted)
                                                        })
                                                        .cursor_pointer()
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.toggle_outage_backup(false);
                                                            cx.notify();
                                                        }))
                                                        .child("Blackout"),
                                                ),
                                        ),
                                )
                                .child(progress_bar(
                                    t,
                                    resilience_ratio,
                                    if protected_cnt > 0 { t.green } else { t.red },
                                ))
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .gap(px(10.0))
                                        // Protected column
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .p(px(10.0))
                                                .rounded(px(10.0))
                                                .bg(rgb(t.bg0_h))
                                                .flex()
                                                .flex_col()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(rgb(t.green))
                                                                .child("Protected"),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(rgb(t.muted))
                                                                .child(format!("{protected_cnt}")),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .id("sys-prot-scroll")
                                                        .max_h(px(190.0))
                                                        .overflow_y_scroll()
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(4.0))
                                                        .children(
                                                            self.outage_report
                                                                .iter()
                                                                .flat_map(|r| r.protected_nodes.iter())
                                                                .enumerate()
                                                                .map(|(i, n)| {
                                                                    let aid = n.physical_asset_id.clone();
                                                                    div()
                                                                        .id(("sim-prot", i))
                                                                        .px(px(9.0))
                                                                        .py(px(6.5))
                                                                        .rounded(px(6.5))
                                                                        .bg(rgb(t.bg0))
                                                                        .flex()
                                                                        .items_center()
                                                                        .justify_between()
                                                                        .gap(px(6.0))
                                                                        .cursor_pointer()
                                                                        .hover(|s| s.bg(rgb(t.bg1)))
                                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                                            if let Some(ref id) = aid {
                                                                                this.select_asset(id.clone());
                                                                                this.workspace = StudioWorkspace::SpatialRig;
                                                                                cx.notify();
                                                                            }
                                                                        }))
                                                                        .child(
                                                                            div()
                                                                                .flex_1()
                                                                                .min_w(px(0.0))
                                                                                .text_xs()
                                                                                .text_color(rgb(t.fg0))
                                                                                .truncate()
                                                                                .child(n.label.clone()),
                                                                        )
                                                                        .child(
                                                                            div()
                                                                                .size(px(6.0))
                                                                                .rounded(px(99.0))
                                                                                .bg(rgb(t.green)),
                                                                        )
                                                                }),
                                                        ),
                                                ),
                                        )
                                        // Offline column
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .p(px(10.0))
                                                .rounded(px(10.0))
                                                .bg(rgb(t.bg0_h))
                                                .flex()
                                                .flex_col()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(rgb(t.red))
                                                                .child("Offline"),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(rgb(t.muted))
                                                                .child(format!("{offline_cnt}")),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .id("sys-off-scroll")
                                                        .max_h(px(190.0))
                                                        .overflow_y_scroll()
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(4.0))
                                                        .children(
                                                            self.outage_report
                                                                .iter()
                                                                .flat_map(|r| r.offline_nodes.iter())
                                                                .enumerate()
                                                                .map(|(i, n)| {
                                                                    let aid = n.physical_asset_id.clone();
                                                                    div()
                                                                        .id(("sim-off", i))
                                                                        .px(px(9.0))
                                                                        .py(px(6.5))
                                                                        .rounded(px(6.5))
                                                                        .bg(rgb(t.bg0))
                                                                        .flex()
                                                                        .items_center()
                                                                        .justify_between()
                                                                        .gap(px(6.0))
                                                                        .cursor_pointer()
                                                                        .hover(|s| s.bg(rgb(t.bg1)))
                                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                                            if let Some(ref id) = aid {
                                                                                this.select_asset(id.clone());
                                                                                this.workspace = StudioWorkspace::SpatialRig;
                                                                                cx.notify();
                                                                            }
                                                                        }))
                                                                        .child(
                                                                            div()
                                                                                .flex_1()
                                                                                .min_w(px(0.0))
                                                                                .text_xs()
                                                                                .text_color(rgb(t.fg1))
                                                                                .truncate()
                                                                                .child(n.label.clone()),
                                                                        )
                                                                        .child(
                                                                            div()
                                                                                .size(px(6.0))
                                                                                .rounded(px(99.0))
                                                                                .bg(rgb(t.red)),
                                                                        )
                                                                }),
                                                        ),
                                                ),
                                        ),
                                ),
                        )
                        // Right: Water Shutoff Tracer
                        .child(
                            panel_card(t)
                                .w(px(330.0))
                                .flex_shrink_0()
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
                                                .child("Water Shutoff Scope"),
                                        )
                                        .child(secondary_btn(
                                            t,
                                            "btn-trace-main-valve",
                                            "Trace Main",
                                            cx.listener(|this, _, _, cx| {
                                                this.run_valve_trace("ast_pl_vlv_main".into());
                                                cx.notify();
                                            }),
                                        )),
                                )
                                .when(!valves.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .gap(px(5.0))
                                            .children(valves.into_iter().take(4).enumerate().map(|(vi, (vid, vname))| {
                                                div()
                                                    .id(("valve-chip", vi))
                                                    .px(px(8.0))
                                                    .py(px(4.0))
                                                    .rounded(px(6.0))
                                                    .bg(rgb(t.bg0_h))
                                                    .border_1()
                                                    .border_color(hex_alpha(t.fg1, 0.08))
                                                    .text_xs()
                                                    .text_color(rgb(t.fg1))
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(rgb(t.bg1)).text_color(rgb(t.fg0)))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.run_valve_trace(vid.clone());
                                                        cx.notify();
                                                    }))
                                                    .child(vname)
                                            })),
                                    )
                                })
                                .children(self.valve_report.as_ref().map(|rep| {
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(t.muted))
                                                .child(format!(
                                                    "{} isolates {} downstream:",
                                                    rep.valve_label,
                                                    rep.isolated_downstream.len()
                                                )),
                                        )
                                        .child(
                                            div()
                                                .id("sys-valve-scroll")
                                                .max_h(px(160.0))
                                                .overflow_y_scroll()
                                                .flex()
                                                .flex_col()
                                                .gap(px(4.0))
                                                .children(rep.isolated_downstream.iter().map(|n| {
                                                    div()
                                                        .px(px(10.0))
                                                        .py(px(7.0))
                                                        .rounded(px(7.0))
                                                        .bg(rgb(t.bg0_h))
                                                        .flex()
                                                        .justify_between()
                                                        .items_center()
                                                        .text_xs()
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w(px(0.0))
                                                                .truncate()
                                                                .text_color(rgb(t.fg0))
                                                                .child(n.label.clone()),
                                                        )
                                                        .child(subtle_tag("Isolated", t.aqua))
                                                })),
                                        )
                                })),
                        ),
                )
                // Row 2: Active System Connections List (shows the actual house MEP runs!)
                .child(
                    panel_card(t)
                        .w_full()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(t.fg0))
                                        .child("Active System Runs"),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(t.muted))
                                        .child("Click any run to inspect source equipment in 3D"),
                                ),
                        )
                        .child(
                            div()
                                .id("sys-connections-scroll")
                                .max_h(px(230.0))
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .children(self.scene.connections.iter().enumerate().map(|(ci, conn)| {
                                    let dom_col = t.domain_hex(&conn.domain);
                                    let src = conn.source_label.clone();
                                    let dst = conn.target_label.clone();
                                    let focus_id = conn
                                        .source_asset_id
                                        .clone()
                                        .or_else(|| conn.target_asset_id.clone());
                                    div()
                                        .id(("sys-conn-row", ci))
                                        .px(px(11.0))
                                        .py(px(8.0))
                                        .rounded(px(7.0))
                                        .bg(rgb(t.bg0_h))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(12.0))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(t.bg1)))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(ref aid) = focus_id {
                                                this.select_asset(aid.clone());
                                            }
                                            this.show_connections_layer = true;
                                            this.workspace = StudioWorkspace::SpatialRig;
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child(div().size(px(6.5)).rounded(px(99.0)).bg(rgb(dom_col)))
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(rgb(t.fg0))
                                                        .truncate()
                                                        .child(src),
                                                )
                                                .child(div().text_xs().text_color(rgb(t.muted)).child("→"))
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(rgb(t.fg1))
                                                        .truncate()
                                                        .child(dst),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(rgb(t.muted))
                                                        .child(conn.edge_type.replace('_', " ")),
                                                )
                                                .child(subtle_tag(conn.domain.clone(), dom_col)),
                                        )
                                })),
                        ),
                )
                // Row 3: Clean 2-Column Scrollable Route Composer (replaces the 182-chip wall!)
                .child(
                    panel_card(t)
                        .w_full()
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .items_center()
                                .gap(px(12.0))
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
                                                .child("Connect Equipment in 3D"),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(t.muted))
                                                .child(format!("{src_name}  →  {dst_name}")),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .children(ROUTE_DOMAINS.iter().enumerate().map(|(i, &dom)| {
                                            let active = self.route_domain_idx % ROUTE_DOMAINS.len() == i;
                                            let col = t.domain_hex(dom);
                                            div()
                                                .id(("rt-dom", i))
                                                .px(px(9.0))
                                                .py(px(4.5))
                                                .rounded(px(6.5))
                                                .bg(if active { hex_alpha(col, 0.18) } else { rgb(t.bg0_h) })
                                                .border_1()
                                                .border_color(if active {
                                                    hex_alpha(col, 0.45)
                                                } else {
                                                    hex_alpha(t.fg1, 0.06)
                                                })
                                                .text_xs()
                                                .text_color(if active { rgb(col) } else { rgb(t.muted) })
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.route_domain_idx = i;
                                                    this.route_edge_type_idx = i;
                                                    cx.notify();
                                                }))
                                                .child(dom)
                                        })),
                                ),
                        )
                        // Clean side-by-side scrollable From / To pickers (bounded height!)
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .gap(px(12.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .p(px(10.0))
                                        .rounded(px(10.0))
                                        .bg(rgb(t.bg0_h))
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.0))
                                        .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(rgb(t.muted)).child("From"))
                                        .child(
                                            div()
                                                .id("rt-src-list")
                                                .h(px(176.0))
                                                .overflow_y_scroll()
                                                .flex()
                                                .flex_col()
                                                .gap(px(3.0))
                                                .children(self.scene.equipment.iter().enumerate().map(|(i, eq)| {
                                                    let active = src_idx == i;
                                                    div()
                                                        .id(("rt-src", i))
                                                        .px(px(9.0))
                                                        .py(px(6.0))
                                                        .rounded(px(6.0))
                                                        .bg(if active { rgb(t.bg2) } else { hex_alpha(t.bg0, 0.0) })
                                                        .border_1()
                                                        .border_color(if active { rgb(t.accent) } else { hex_alpha(t.bg0, 0.0) })
                                                        .flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .gap(px(8.0))
                                                        .cursor_pointer()
                                                        .hover(|s| s.bg(rgb(t.bg1)))
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            this.route_src_idx = i;
                                                            cx.notify();
                                                        }))
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w(px(0.0))
                                                                .text_xs()
                                                                .text_color(if active { rgb(t.fg0) } else { rgb(t.fg1) })
                                                                .truncate()
                                                                .child(eq.asset.name.clone()),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(rgb(t.muted))
                                                                .child(eq.room_name.clone().unwrap_or_default()),
                                                        )
                                                })),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .p(px(10.0))
                                        .rounded(px(10.0))
                                        .bg(rgb(t.bg0_h))
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.0))
                                        .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(rgb(t.muted)).child("To"))
                                        .child(
                                            div()
                                                .id("rt-dst-list")
                                                .h(px(176.0))
                                                .overflow_y_scroll()
                                                .flex()
                                                .flex_col()
                                                .gap(px(3.0))
                                                .children(self.scene.equipment.iter().enumerate().map(|(i, eq)| {
                                                    let active = dst_idx == i;
                                                    div()
                                                        .id(("rt-dst", i))
                                                        .px(px(9.0))
                                                        .py(px(6.0))
                                                        .rounded(px(6.0))
                                                        .bg(if active { rgb(t.bg2) } else { hex_alpha(t.bg0, 0.0) })
                                                        .border_1()
                                                        .border_color(if active { rgb(t.aqua) } else { hex_alpha(t.bg0, 0.0) })
                                                        .flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .gap(px(8.0))
                                                        .cursor_pointer()
                                                        .hover(|s| s.bg(rgb(t.bg1)))
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            this.route_dst_idx = i;
                                                            cx.notify();
                                                        }))
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w(px(0.0))
                                                                .text_xs()
                                                                .text_color(if active { rgb(t.fg0) } else { rgb(t.fg1) })
                                                                .truncate()
                                                                .child(eq.asset.name.clone()),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(rgb(t.muted))
                                                                .child(eq.room_name.clone().unwrap_or_default()),
                                                        )
                                                })),
                                        ),
                                ),
                        )
                        // Footer CTA row
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(subtle_tag(
                                    format!("{domain_sel} · {}", edge_sel.replace('_', " ")),
                                    t.domain_hex(domain_sel),
                                ))
                                .child(primary_btn(
                                    t,
                                    "btn-mint-route",
                                    "Connect in 3D",
                                    cx.listener(|this, _, _, cx| {
                                        this.mint_selected_route();
                                        cx.notify();
                                    }),
                                )),
                        ),
                ),
        )
    }
}
