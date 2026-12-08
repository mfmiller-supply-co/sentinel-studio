use gpui::prelude::FluentBuilder;
use gpui::*;
use sentinel_twin::models::SceneEquipmentItem;
use sentinel_twin::theme::ThemePalette;

use crate::state::{ActiveTextField, InspectorTab, SentinelStudioView, QUICK_ADD_EQUIPMENT};
use crate::ui::icons::{domain_icon, icon, IconKind};
use crate::ui::viewport::hex_alpha;
use crate::ui::{keycap_shortcut, kv_hairline_row, primary_btn, secondary_btn, subtle_tag};

const DOMAIN_FILTERS: [(&str, Option<&str>); 10] = [
    ("All", None),
    ("Elec", Some("electrical")),
    ("Plmb", Some("plumbing")),
    ("HVAC", Some("hvac")),
    ("Net", Some("networking")),
    ("Sec", Some("security")),
    ("Seas", Some("seasonal")),
    ("Furn", Some("furniture")),
    ("Env", Some("environmental")),
    ("Appl", Some("appliance")),
];

impl SentinelStudioView {
    pub fn render_spatial_workspace(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_1()
            .size_full()
            .min_h(px(0.0))
            .when(self.show_left_sidebar, |d| d.child(self.render_outliner_panel(cx)))
            .child(self.render_metal_viewport(cx))
            .when(self.show_right_sidebar, |d| d.child(self.render_inspector_panel(cx)))
    }

    /// Left Blender/Figma-style Room -> Equipment Hierarchy Tree with visibility eye toggles & domain icons.
    fn render_outliner_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let (offline_set, protected_set) = self.outage_status_sets();

        let search_q = if self.active_field == Some(ActiveTextField::OutlinerSearch) {
            self.field_draft.trim().to_lowercase()
        } else {
            self.outliner_search.trim().to_lowercase()
        };
        let filtered_eq: Vec<(usize, &SceneEquipmentItem)> = self
            .scene
            .equipment
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                let dom_ok = self
                    .domain_filter
                    .as_deref()
                    .map(|f| f == item.asset.asset_category)
                    .unwrap_or(true);
                if !dom_ok {
                    return false;
                }
                if search_q.is_empty() {
                    return true;
                }
                item.asset.name.to_lowercase().contains(&search_q)
                    || item.model.equipment_class.to_lowercase().contains(&search_q)
                    || item
                        .asset
                        .manufacturer
                        .as_deref()
                        .map(|s| s.to_lowercase().contains(&search_q))
                        .unwrap_or(false)
                    || item
                        .asset
                        .model_number
                        .as_deref()
                        .map(|s| s.to_lowercase().contains(&search_q))
                        .unwrap_or(false)
                    || item
                        .room_name
                        .as_deref()
                        .map(|s| s.to_lowercase().contains(&search_q))
                        .unwrap_or(false)
                    || item.asset.specs_json.to_lowercase().contains(&search_q)
            })
            .collect();

        // Group rooms by Floor -> Room -> Equipment when floors exist
        let effective_hidden = self.effective_hidden_rooms();
        let mut tree_rows: Vec<AnyElement> = Vec::new();
        let mut rendered_rooms: std::collections::HashSet<String> = std::collections::HashSet::new();

        let push_room_rows = |ri: usize,
                              room: &sentinel_twin::models::SpatialElement,
                              indented: bool,
                              tree_rows: &mut Vec<AnyElement>,
                              cx: &mut Context<Self>| {
            let rid = room.id.clone();
            let rid_vis = room.id.clone();
            let rid_col = room.id.clone();
            let rid_focus = room.id.clone();
            let is_hidden = effective_hidden.contains(&rid);
            let is_collapsed = self.collapsed_rooms.contains(&rid);
            let room_assets: Vec<(usize, &SceneEquipmentItem)> = filtered_eq
                .iter()
                .copied()
                .filter(|(_, it)| it.asset.room_id.as_deref() == Some(rid.as_str()))
                .collect();
            if !search_q.is_empty()
                && room_assets.is_empty()
                && !room.name.to_lowercase().contains(&search_q)
            {
                return;
            }

            tree_rows.push(
                div()
                    .pl(px(if indented { 14.0 } else { 8.0 }))
                    .pr(px(8.0))
                    .py(px(5.0))
                    .rounded(px(6.5))
                    .bg(hex_alpha(t.bg1, if indented { 0.28 } else { 0.45 }))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(5.0))
                    .child(
                        div()
                            .id(("rm-col", ri))
                            .flex()
                            .flex_1()
                            .min_w(px(0.0))
                            .items_center()
                            .gap(px(5.0))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_room_collapse(rid_col.clone());
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(t.muted))
                                    .child(if room_assets.is_empty() {
                                        "·"
                                    } else if is_collapsed {
                                        "▸"
                                    } else {
                                        "▾"
                                    }),
                            )
                            .child(icon(IconKind::Layers, 11.0, if is_hidden { t.muted } else { t.aqua }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if is_hidden { rgb(t.muted) } else { rgb(t.fg0) })
                                    .truncate()
                                    .child(room.name.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .id(("rm-focus", ri))
                                    .px(px(4.0))
                                    .py(px(1.5))
                                    .rounded(px(5.0))
                                    .text_xs()
                                    .text_color(rgb(t.muted))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(t.bg2)).text_color(rgb(t.accent)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.focus_room(&rid_focus);
                                        cx.notify();
                                    }))
                                    .child("◎"),
                            )
                            .child(
                                div()
                                    .id(("rm-eye", ri))
                                    .p(px(3.0))
                                    .rounded(px(5.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(t.bg2)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_room_visibility(rid_vis.clone());
                                        cx.notify();
                                    }))
                                    .child(icon(
                                        if is_hidden { IconKind::EyeOff } else { IconKind::Eye },
                                        12.0,
                                        if is_hidden { t.muted } else { t.fg1 },
                                    )),
                            ),
                    )
                    .into_any_element(),
            );

            if !is_collapsed {
                for (ei, item) in room_assets {
                    tree_rows.push(
                        self.render_outliner_asset_row(ei, item, &offline_set, &protected_set, true, cx)
                            .into_any_element(),
                    );
                }
            }
        };

        for (fi, floor) in self.scene.floors.iter().enumerate() {
            let fid = floor.id.clone();
            let fid_col = floor.id.clone();
            let fid_vis = floor.id.clone();
            let fid_iso = floor.id.clone();
            let is_col = self.collapsed_floors.contains(&fid);
            let is_isolated = self.active_floor_id.as_deref() == Some(fid.as_str());
            let floor_rooms: Vec<(usize, &sentinel_twin::models::SpatialElement)> = self
                .scene
                .rooms
                .iter()
                .enumerate()
                .filter(|(_, r)| r.parent_id.as_deref() == Some(fid.as_str()))
                .collect();
            let all_hidden = !floor_rooms.is_empty()
                && floor_rooms.iter().all(|(_, r)| effective_hidden.contains(&r.id));

            tree_rows.push(
                div()
                    .px(px(7.0))
                    .py(px(5.5))
                    .rounded(px(7.0))
                    .bg(if is_isolated {
                        hex_alpha(t.accent, 0.16)
                    } else {
                        hex_alpha(t.bg1, 0.58)
                    })
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(4.0))
                    .child(
                        div()
                            .id(("fl-col", fi))
                            .flex()
                            .flex_1()
                            .min_w(px(0.0))
                            .items_center()
                            .gap(px(5.0))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_floor_collapse(fid_col.clone());
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(t.muted))
                                    .child(if is_col { "▸" } else { "▾" }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if all_hidden { rgb(t.muted) } else { rgb(t.fg0) })
                                    .truncate()
                                    .child(floor.name.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .id(("fl-solo", fi))
                                    .px(px(5.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(if is_isolated { rgb(t.accent) } else { hex_alpha(t.bg0, 0.0) })
                                    .text_xs()
                                    .text_color(if is_isolated { rgb(t.bg0_h) } else { rgb(t.muted) })
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(t.bg2)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if this.active_floor_id.as_deref() == Some(fid_iso.as_str()) {
                                            this.isolate_floor(None);
                                        } else {
                                            this.isolate_floor(Some(fid_iso.clone()));
                                        }
                                        cx.notify();
                                    }))
                                    .child("S"),
                            )
                            .child(
                                div()
                                    .id(("fl-eye", fi))
                                    .p(px(3.0))
                                    .rounded(px(5.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(t.bg2)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_floor_visibility(fid_vis.clone());
                                        cx.notify();
                                    }))
                                    .child(icon(
                                        if all_hidden { IconKind::EyeOff } else { IconKind::Eye },
                                        12.0,
                                        if all_hidden { t.muted } else { t.fg1 },
                                    )),
                            ),
                    )
                    .into_any_element(),
            );

            for (ri, room) in floor_rooms {
                rendered_rooms.insert(room.id.clone());
                if !is_col {
                    push_room_rows(ri, room, true, &mut tree_rows, cx);
                }
            }
        }

        for (ri, room) in self.scene.rooms.iter().enumerate() {
            if !rendered_rooms.contains(&room.id) {
                push_room_rows(ri, room, false, &mut tree_rows, cx);
            }
        }

        // Any unassigned equipment (e.g., placed manually before scanning a room)
        let assigned_rooms: std::collections::HashSet<&str> =
            self.scene.rooms.iter().map(|r| r.id.as_str()).collect();
        for (ei, item) in &filtered_eq {
            let orphan = item
                .asset
                .room_id
                .as_deref()
                .map(|r| !assigned_rooms.contains(r))
                .unwrap_or(true);
            if orphan {
                tree_rows.push(
                    self.render_outliner_asset_row(*ei, item, &offline_set, &protected_set, false, cx)
                        .into_any_element(),
                );
            }
        }

        div()
            .w(px(244.0))
            .h_full()
            .bg(rgb(t.bg0))
            .border_r_1()
            .border_color(hex_alpha(t.fg1, 0.06))
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(12.0))
                    .pt(px(11.0))
                    .pb(px(7.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(t.muted))
                            .child("Rooms"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(t.muted))
                                    .child(if search_q.is_empty() && self.domain_filter.is_none() {
                                        format!("{}", self.scene.equipment.len())
                                    } else {
                                        format!("{}/{}", filtered_eq.len(), self.scene.equipment.len())
                                    }),
                            )
                            .child(
                                div()
                                    .id("btn-collapse-left-inline")
                                    .px(px(5.0))
                                    .py(px(1.5))
                                    .rounded(px(4.5))
                                    .text_xs()
                                    .text_color(rgb(t.muted))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(t.bg1)).text_color(rgb(t.fg0)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_left_sidebar = false;
                                        this.status_line = "Left sidebar collapsed (⌘B)".into();
                                        cx.notify();
                                    }))
                                    .child("‹"),
                            ),
                    ),
            )
            // Live Outliner Search Bar (⌘F)
            .child(
                div()
                    .px(px(10.0))
                    .pb(px(7.0))
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(self.render_inline_input(
                                "ed-outliner-search",
                                ActiveTextField::OutlinerSearch,
                                self.outliner_search.clone(),
                                "Search assets…",
                                false,
                                cx,
                            )),
                    )
                    .when(search_q.is_empty() && self.active_field != Some(ActiveTextField::OutlinerSearch), |d| {
                        d.child(keycap_shortcut(t, "⌘F"))
                    })
                    .when(!search_q.is_empty(), |d| {
                        d.child(
                            div()
                                .id("btn-clear-outliner-search")
                                .px(px(6.0))
                                .py(px(4.0))
                                .rounded(px(5.0))
                                .bg(rgb(t.bg1))
                                .text_xs()
                                .text_color(rgb(t.muted))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(t.bg2)).text_color(rgb(t.fg0)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.outliner_search.clear();
                                    if this.active_field == Some(ActiveTextField::OutlinerSearch) {
                                        this.field_draft.clear();
                                        this.active_field = None;
                                    }
                                    cx.notify();
                                }))
                                .child("✕"),
                        )
                    }),
            )
            // Horizontally scrollable domain filters with breathing room
            .child(
                div()
                    .id("dom-flt-scroll")
                    .px(px(10.0))
                    .pb(px(9.0))
                    .border_b_1()
                    .border_color(hex_alpha(t.fg1, 0.06))
                    .overflow_x_scroll()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .children(DOMAIN_FILTERS.iter().enumerate().map(|(i, (lbl, dom))| {
                        let active = self.domain_filter.as_deref() == *dom;
                        let dom_owned = dom.map(|s| s.to_string());
                        div()
                            .id(("dom-flt", i))
                            .flex_shrink_0()
                            .px(px(7.5))
                            .py(px(3.0))
                            .rounded(px(5.5))
                            .bg(if active { rgb(t.bg2) } else { hex_alpha(t.bg0, 0.0) })
                            .text_xs()
                            .font_weight(if active { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                            .text_color(if active { rgb(t.fg0) } else { rgb(t.muted) })
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(t.bg1)).text_color(rgb(t.fg0)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.domain_filter = dom_owned.clone();
                                cx.notify();
                            }))
                            .child(*lbl)
                    })),
            )
            // Scrollable Floor -> Room -> Equipment Tree
            .child(
                div()
                    .id("outliner-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .p(px(8.0))
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .children(tree_rows),
            )
            // Quick-Add Equipment Drawer
            .when(self.show_add_asset_drawer, |d| {
                d.child(
                    div()
                        .p(px(10.0))
                        .border_t_1()
                        .border_color(hex_alpha(t.fg1, 0.08))
                        .bg(rgb(t.bg0_h))
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .items_center()
                                .pb(px(3.0))
                                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.fg0)).child("Place Equipment"))
                                .child(
                                    div()
                                        .id("btn-close-add-eq")
                                        .text_xs()
                                        .text_color(rgb(t.muted))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.show_add_asset_drawer = false;
                                            cx.notify();
                                        }))
                                        .child("✕"),
                                ),
                        )
                        .when(!self.library_assets.is_empty(), |drawer| {
                            drawer
                                .child(
                                    div()
                                        .pt(px(2.0))
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(t.accent))
                                        .child(format!("Scanned Asset Library ({})", self.library_assets.len())),
                                )
                                .children(self.library_assets.iter().take(6).enumerate().map(|(li, item)| {
                                    let lid = item.id.clone();
                                    let lbl = format!(
                                        "+ {} ({:.0}×{:.0}×{:.0}″)",
                                        item.name,
                                        item.width_m * 39.3701,
                                        item.depth_m * 39.3701,
                                        item.height_m * 39.3701
                                    );
                                    div()
                                        .id(("quick-add-lib", li))
                                        .px(px(8.0))
                                        .py(px(5.0))
                                        .rounded(px(5.0))
                                        .text_xs()
                                        .text_color(rgb(t.green))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(t.bg1)).text_color(rgb(t.fg0)))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.place_library_asset_now(lid.clone());
                                            cx.notify();
                                        }))
                                        .child(lbl)
                                }))
                        })
                        .children(QUICK_ADD_EQUIPMENT.iter().enumerate().map(|(i, &(cls, label))| {
                            div()
                                .id(("quick-add-eq", i))
                                .px(px(8.0))
                                .py(px(5.0))
                                .rounded(px(5.0))
                                .text_xs()
                                .text_color(rgb(t.fg1))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(t.bg1)).text_color(rgb(t.fg0)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.add_manual_equipment(cls);
                                    cx.notify();
                                }))
                                .child(format!("+ {label}"))
                        })),
                )
            })
            // Outliner Footer Actions
            .child(
                div()
                    .p(px(8.0))
                    .border_t_1()
                    .border_color(hex_alpha(t.fg1, 0.06))
                    .flex()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id("btn-outliner-import-room")
                            .flex_1()
                            .py(px(6.0))
                            .rounded(px(6.5))
                            .bg(rgb(t.bg1))
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(5.0))
                            .text_xs()
                            .text_color(rgb(t.fg1))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(t.bg2)).text_color(rgb(t.fg0)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.import_room_glb_via_dialog(cx);
                                cx.notify();
                            }))
                            .child(icon(IconKind::Folder, 11.5, t.muted))
                            .child("Room"),
                    )
                    .child(
                        div()
                            .id("btn-outliner-add-asset")
                            .flex_1()
                            .py(px(6.0))
                            .rounded(px(6.5))
                            .bg(rgb(t.bg1))
                            .border_1()
                            .border_color(hex_alpha(t.fg1, 0.08))
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(5.0))
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(t.fg0))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(t.bg2)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_add_asset_drawer = !this.show_add_asset_drawer;
                                cx.notify();
                            }))
                            .child(icon(IconKind::Plus, 11.5, t.accent))
                            .child("Asset"),
                    ),
            )
    }

    fn render_outliner_asset_row(
        &self,
        idx: usize,
        item: &SceneEquipmentItem,
        offline_set: &std::collections::HashSet<String>,
        protected_set: &std::collections::HashSet<String>,
        indented: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme;
        let asset_id = item.asset.id.clone();
        let is_sel = self.selected_asset_id.as_deref() == Some(asset_id.as_str());
        let col = t.domain_hex(&item.asset.asset_category);
        let is_backup = protected_set.contains(&asset_id);
        let is_off = self.show_outage_overlay && offline_set.contains(&asset_id);

        div()
            .id(("roster-item", idx))
            .pl(if indented { px(16.0) } else { px(10.0) })
            .pr(px(8.0))
            .py(px(6.0))
            .rounded(px(6.5))
            .bg(if is_sel { rgb(t.bg1) } else { hex_alpha(t.bg0, 0.0) })
            .cursor_pointer()
            .hover(|s| s.bg(hex_alpha(t.bg1, 0.65)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.focus_asset(&asset_id);
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .items_center()
                            .gap(px(7.0))
                            .min_w(px(0.0))
                            .overflow_hidden()
                            .child(icon(domain_icon(&item.asset.asset_category), 11.5, if is_off { t.red } else { col }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .text_xs()
                                    .font_weight(if is_sel { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                                    .text_color(if is_sel { rgb(t.fg0) } else { rgb(t.fg1) })
                                    .truncate()
                                    .child(item.asset.name.clone()),
                            ),
                    )
                    .when(is_backup, |d| {
                        d.child(
                            div()
                                .flex_shrink_0()
                                .size(px(5.5))
                                .rounded(px(99.0))
                                .bg(rgb(t.green)),
                        )
                    }),
            )
    }

    /// Right macOS Pro Inspector (316px) — sleek, minimal inline editing & rigging.
    fn render_inspector_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let mut root = div()
            .w(px(316.0))
            .h_full()
            .bg(rgb(t.bg0))
            .border_l_1()
            .border_color(hex_alpha(t.fg1, 0.06))
            .flex()
            .flex_col();

        let Some(ref page) = self.service_page else {
            return root
                .child(
                    div()
                        .px(px(14.0))
                        .pt(px(11.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(t.muted))
                                .child("Inspector"),
                        )
                        .child(
                            div()
                                .id("btn-collapse-right-empty")
                                .px(px(5.0))
                                .py(px(1.5))
                                .rounded(px(4.5))
                                .text_xs()
                                .text_color(rgb(t.muted))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(t.bg1)).text_color(rgb(t.fg0)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.show_right_sidebar = false;
                                    this.status_line = "Right inspector collapsed (⇧⌘B)".into();
                                    cx.notify();
                                }))
                                .child("›"),
                        ),
                )
                .child(
                    div()
                        .p(px(20.0))
                        .text_xs()
                        .text_color(rgb(t.muted))
                        .child("Select an asset"),
                );
        };

        let col = t.domain_hex(&page.asset.asset_category);
        let focus_aid = page.asset.id.clone();
        let tier_label = page
            .model_3d
            .as_ref()
            .map(|m| match m.model_tier.as_str() {
                "manufacturer_cad" => "3D Mesh",
                "scan_cropped" => "Scan",
                _ => "Box",
            })
            .unwrap_or("3D");

        // Asset Header (Name is click-to-edit inline)
        root = root
            .child(
                div()
                    .p(px(14.0))
                    .border_b_1()
                    .border_color(hex_alpha(t.fg1, 0.06))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(subtle_tag(page.asset.asset_category.clone(), col))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .id("btn-focus-selected-asset")
                                            .px(px(6.5))
                                            .py(px(2.0))
                                            .rounded(px(5.0))
                                            .bg(hex_alpha(t.accent, 0.14))
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(t.accent))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(hex_alpha(t.accent, 0.25)))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.focus_asset(&focus_aid);
                                                cx.notify();
                                            }))
                                            .child("◎ Focus"),
                                    )
                                    .child(div().text_xs().text_color(rgb(t.muted)).child(tier_label))
                                    .child(
                                        div()
                                            .id("btn-collapse-right-inline")
                                            .px(px(5.0))
                                            .py(px(1.5))
                                            .rounded(px(4.5))
                                            .text_xs()
                                            .text_color(rgb(t.muted))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgb(t.bg1)).text_color(rgb(t.fg0)))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.show_right_sidebar = false;
                                                this.status_line = "Right inspector collapsed (⇧⌘B)".into();
                                                cx.notify();
                                            }))
                                            .child("›"),
                                    ),
                            ),
                    )
                    .child(self.render_inline_input(
                        "edit-asset-name",
                        ActiveTextField::AssetName,
                        page.asset.name.clone(),
                        "Name…",
                        false,
                        cx,
                    )),
            )
            // Segmented Inspector Tabs
            .child(
                div()
                    .px(px(14.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(hex_alpha(t.fg1, 0.06))
                    .child(
                        div()
                            .p(px(2.5))
                            .rounded(px(7.5))
                            .bg(rgb(t.bg0_h))
                            .flex()
                            .gap(px(2.0))
                            .child(self.insp_tab_btn("tab-ov", "Info", InspectorTab::Overview, cx))
                            .child(self.insp_tab_btn("tab-rig", "Rig", InspectorTab::Rig3D, cx))
                            .child(self.insp_tab_btn(
                                "tab-svc",
                                &format!("Service ({})", page.parts.len() + page.maintenance.len()),
                                InspectorTab::Service,
                                cx,
                            )),
                    ),
            );

        let mut body = div()
            .id("inspector-scroll")
            .flex_1()
            .overflow_y_scroll()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(16.0));

        match self.inspector_tab {
            InspectorTab::Overview => {
                // Click-to-edit Equipment Identity fields!
                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(7.0))
                        .child(section_heading(t, "Equipment Identity (click to edit)"))
                        .child(labeled_edit(
                            t,
                            "Manufacturer",
                            self.render_inline_input(
                                "ed-mfr",
                                ActiveTextField::AssetManufacturer,
                                page.asset.manufacturer.clone().unwrap_or_default(),
                                "e.g. Square D, Rheem…",
                                false,
                                cx,
                            ),
                        ))
                        .child(labeled_edit(
                            t,
                            "Model Number",
                            self.render_inline_input(
                                "ed-mdl",
                                ActiveTextField::AssetModel,
                                page.asset.model_number.clone().unwrap_or_default(),
                                "e.g. QO140M200P",
                                false,
                                cx,
                            ),
                        ))
                        .child(labeled_edit(
                            t,
                            "Serial Number",
                            self.render_inline_input(
                                "ed-sn",
                                ActiveTextField::AssetSerial,
                                page.asset.serial_number.clone().unwrap_or_default(),
                                "Serial #",
                                false,
                                cx,
                            ),
                        ))
                        .child(
                            div()
                                .flex()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .child(labeled_edit(
                                            t,
                                            "Installed",
                                            self.render_inline_input(
                                                "ed-inst",
                                                ActiveTextField::AssetInstallDate,
                                                page.asset.install_date.clone().unwrap_or_default(),
                                                "YYYY-MM-DD",
                                                false,
                                                cx,
                                            ),
                                        )),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .child(labeled_edit(
                                            t,
                                            "Warranty",
                                            self.render_inline_input(
                                                "ed-war",
                                                ActiveTextField::AssetWarranty,
                                                page.asset.warranty_expires.clone().unwrap_or_default(),
                                                "YYYY-MM-DD",
                                                false,
                                                cx,
                                            ),
                                        )),
                                ),
                        ),
                );

                // Clickable System Graph links
                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(5.0))
                        .child(section_heading(t, &format!("System Graph ({})", page.connections.len())))
                        .when(page.connections.is_empty(), |d| {
                            d.child(div().text_xs().text_color(rgb(t.muted)).child("No system connections yet."))
                        })
                        .children(page.connections.iter().enumerate().map(|(i, c)| {
                            let peer_asset = c.peer_asset_id.clone();
                            let arrow = if c.direction == "downstream" { "→" } else { "←" };
                            div()
                                .id(("conn-jump", i))
                                .px(px(10.0))
                                .py(px(7.0))
                                .rounded(px(7.0))
                                .bg(rgb(t.bg0_h))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .text_xs()
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(t.bg1)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(ref aid) = peer_asset {
                                        this.select_asset(aid.clone());
                                        cx.notify();
                                    }
                                }))
                                .child(div().text_color(rgb(t.fg1)).truncate().child(format!("{arrow} {}", c.peer_label)))
                                .child(div().text_color(rgb(t.domain_hex(&c.domain))).child(c.edge_type.clone()))
                        })),
                );

                // 1-Click Botanical Tree Species & Maturity Switcher (for `landscape_tree` assets!)
                if page.model_3d.as_ref().map(|m| m.equipment_class == "landscape_tree").unwrap_or(false) {
                    let cur_species = page
                        .specs
                        .get("species_id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("red_maple")
                        .to_string();
                    let cur_sapling = page
                        .specs
                        .get("growth_stage")
                        .and_then(|v| v.as_str())
                        .map(|s| s == "sapling")
                        .unwrap_or(false);
                    let aid_for_tree = page.asset.id.clone();

                    body = body.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .p(px(10.0))
                            .rounded(px(8.0))
                            .bg(rgb(t.bg0_h))
                            .border_1()
                            .border_color(rgb(t.bg2))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(section_heading(t, "Tree Species & Stage"))
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(4.0))
                                            .children([(false, "Mature"), (true, "Sapling")].iter().enumerate().map(|(si, &(sap_flag, lbl))| {
                                                let active = cur_sapling == sap_flag;
                                                let aid_c = aid_for_tree.clone();
                                                let sp_c = cur_species.clone();
                                                div()
                                                    .id(("tree-stage-btn", si))
                                                    .px(px(8.0))
                                                    .py(px(3.0))
                                                    .rounded(px(5.0))
                                                    .bg(if active { rgb(t.green) } else { rgb(t.bg1) })
                                                    .text_xs()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(if active { rgb(t.bg0_h) } else { rgb(t.fg1) })
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.change_tree_species(&aid_c, &sp_c, sap_flag);
                                                        cx.notify();
                                                    }))
                                                    .child(lbl)
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(5.0))
                                    .children(sentinel_twin::tree_catalog::TREE_SPECIES.iter().enumerate().map(|(ti, sp)| {
                                        let active = cur_species == sp.id;
                                        let aid_c = aid_for_tree.clone();
                                        let sp_id = sp.id;
                                        div()
                                            .id(("tree-species-btn", ti))
                                            .px(px(8.0))
                                            .py(px(4.0))
                                            .rounded(px(6.0))
                                            .bg(if active { rgb(t.accent) } else { rgb(t.bg1) })
                                            .text_xs()
                                            .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                            .text_color(if active { rgb(t.bg0_h) } else { rgb(t.fg1) })
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgb(if active { t.accent } else { t.bg2 })))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.change_tree_species(&aid_c, sp_id, cur_sapling);
                                                cx.notify();
                                            }))
                                            .child(sp.display_name)
                                    })),
                            ),
                    );
                }

                if let Some(obj) = page.specs.as_object() {
                    body = body.child(
                        div()
                            .flex()
                            .flex_col()
                            .child(section_heading(t, "Engineering Specs"))
                            .children(obj.iter().map(|(k, v)| {
                                let val_str = match v {
                                    serde_json::Value::String(s) => s.clone(),
                                    serde_json::Value::Object(m) => format!("{} entries", m.len()),
                                    other => other.to_string(),
                                };
                                kv_hairline_row(t, k.replace('_', " "), val_str)
                            })),
                    );
                }
            }

            InspectorTab::Rig3D => {
                if let Some(ref mdl) = page.model_3d {
                    let step = self.rig_step_m;
                    let step_cm = (step * 100.0).round() as i32;

                    body = body
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(section_heading(t, "Transform Precision"))
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(3.0))
                                        .children([(0.01, "1 cm"), (0.05, "5 cm"), (0.10, "10 cm")].iter().enumerate().map(|(i, &(val, lbl))| {
                                            let act = (self.rig_step_m - val).abs() < 0.001;
                                            div()
                                                .id(("step-sel", i))
                                                .px(px(7.0))
                                                .py(px(3.0))
                                                .rounded(px(5.0))
                                                .bg(if act { rgb(t.bg2) } else { rgb(t.bg0_h) })
                                                .text_xs()
                                                .text_color(if act { rgb(t.fg0) } else { rgb(t.muted) })
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.rig_step_m = val;
                                                    cx.notify();
                                                }))
                                                .child(lbl)
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(section_heading(t, "Position (or use Move tool in 3D)"))
                                .child(stepper_row(
                                    t, "rig-x", "X  East", format!("{:.2} m", mdl.center_x), t.red,
                                    cx.listener(move |this, _, _, cx| { this.rig_selected_model(-step, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0); cx.notify(); }),
                                    cx.listener(move |this, _, _, cx| { this.rig_selected_model(step, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0); cx.notify(); }),
                                ))
                                .child(stepper_row(
                                    t, "rig-y", "Y  North", format!("{:.2} m", mdl.center_y), t.green,
                                    cx.listener(move |this, _, _, cx| { this.rig_selected_model(0.0, -step, 0.0, 0.0, 0.0, 0.0, 0.0); cx.notify(); }),
                                    cx.listener(move |this, _, _, cx| { this.rig_selected_model(0.0, step, 0.0, 0.0, 0.0, 0.0, 0.0); cx.notify(); }),
                                ))
                                .child(stepper_row(
                                    t, "rig-z", "Z  Height", format!("{:.2} m", mdl.center_z), t.aqua,
                                    cx.listener(move |this, _, _, cx| { this.rig_selected_model(0.0, 0.0, -step, 0.0, 0.0, 0.0, 0.0); cx.notify(); }),
                                    cx.listener(move |this, _, _, cx| { this.rig_selected_model(0.0, 0.0, step, 0.0, 0.0, 0.0, 0.0); cx.notify(); }),
                                ))
                                .child(stepper_row(
                                    t, "rig-yaw", "Yaw", format!("{:.0}°", mdl.yaw_deg), t.accent,
                                    cx.listener(|this, _, _, cx| { this.rig_selected_model(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -15.0); cx.notify(); }),
                                    cx.listener(|this, _, _, cx| { this.rig_selected_model(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 15.0); cx.notify(); }),
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(section_heading(t, "Bounding Dimensions"))
                                .child(stepper_row(
                                    t, "rig-w", "Width", format!("{:.2} m", mdl.size_x), t.fg1,
                                    cx.listener(move |this, _, _, cx| { this.rig_selected_model(0.0, 0.0, 0.0, -step, 0.0, 0.0, 0.0); cx.notify(); }),
                                    cx.listener(move |this, _, _, cx| { this.rig_selected_model(0.0, 0.0, 0.0, step, 0.0, 0.0, 0.0); cx.notify(); }),
                                ))
                                .child(stepper_row(
                                    t, "rig-d", "Depth", format!("{:.2} m", mdl.size_y), t.fg1,
                                    cx.listener(move |this, _, _, cx| { this.rig_selected_model(0.0, 0.0, 0.0, 0.0, -step, 0.0, 0.0); cx.notify(); }),
                                    cx.listener(move |this, _, _, cx| { this.rig_selected_model(0.0, 0.0, 0.0, 0.0, step, 0.0, 0.0); cx.notify(); }),
                                ))
                                .child(stepper_row(
                                    t, "rig-h", "Height", format!("{:.2} m", mdl.size_z), t.fg1,
                                    cx.listener(move |this, _, _, cx| { this.rig_selected_model(0.0, 0.0, 0.0, 0.0, 0.0, -step, 0.0); cx.notify(); }),
                                    cx.listener(move |this, _, _, cx| { this.rig_selected_model(0.0, 0.0, 0.0, 0.0, 0.0, step, 0.0); cx.notify(); }),
                                )),
                        )
                        .child({
                            let mint_st = self.blender_mint_state.lock().map(|s| s.clone()).unwrap_or_default();
                            div()
                                .p(px(10.0))
                                .rounded(px(10.0))
                                .bg(rgb(t.bg0_h))
                                .border_1()
                                .border_color(hex_alpha(t.accent, 0.22))
                                .flex()
                                .flex_col()
                                .gap(px(7.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(section_heading(t, "Blender Asset Studio (AI)"))
                                        .child(subtle_tag(
                                            if mint_st.active { "Minting…" } else { "Blender 4.1" },
                                            if mint_st.active { t.accent } else { t.aqua },
                                        )),
                                )
                                .child(self.render_inline_input(
                                    "ed-blender-prompt",
                                    ActiveTextField::BlenderPrompt,
                                    self.blender_prompt.clone(),
                                    "Describe 3D look (blank = template)…",
                                    false,
                                    cx,
                                ))
                                .child(primary_btn(
                                    t,
                                    "btn-blender-asset-mint",
                                    if mint_st.active {
                                        "Generating in Blender…"
                                    } else if self.blender_prompt.trim().is_empty() {
                                        "Rebuild PBR Template (.glb)"
                                    } else {
                                        "Generate Custom 3D Mesh (AI)"
                                    },
                                    cx.listener(|this, _, _, cx| {
                                        this.generate_selected_asset_with_blender(cx);
                                        cx.notify();
                                    }),
                                ))
                                .when(!mint_st.summary.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .text_xs()
                                            .text_color(if mint_st.ok == Some(false) {
                                                rgb(t.red)
                                            } else {
                                                rgb(t.aqua)
                                            })
                                            .child(mint_st.summary.clone()),
                                    )
                                })
                        })
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(section_heading(t, "3D Asset Mesh"))
                                .child(kv_hairline_row(t, "Step", format!("±{step_cm} cm")))
                                .child(kv_hairline_row(t, "File", mdl.glb_relative_path.clone()))
                                .child(
                                    div()
                                        .pt(px(10.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.0))
                                        .child(primary_btn(
                                            t,
                                            "btn-swap-blender-glb",
                                            "Swap Blender / OEM .glb…",
                                            cx.listener(|this, _, _, cx| {
                                                this.swap_selected_glb_via_dialog(cx);
                                                cx.notify();
                                            }),
                                        ))
                                        .child(
                                            div()
                                                .flex()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .child(secondary_btn(
                                                            t,
                                                            "btn-crop-scan-obj",
                                                            "Crop Scan .obj…",
                                                            cx.listener(|this, _, _, cx| {
                                                                this.crop_selected_from_obj_via_dialog(cx);
                                                                cx.notify();
                                                            }),
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .id("btn-delete-asset")
                                                        .px(px(12.0))
                                                        .py(px(8.0))
                                                        .rounded(px(9.0))
                                                        .bg(rgb(t.bg1))
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(5.0))
                                                        .text_xs()
                                                        .text_color(rgb(t.red))
                                                        .cursor_pointer()
                                                        .hover(|s| s.bg(rgb(t.bg2)))
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.delete_selected_equipment();
                                                            cx.notify();
                                                        }))
                                                        .child(icon(IconKind::Trash, 12.0, t.red))
                                                        .child("Delete"),
                                                ),
                                        ),
                                ),
                        );
                }
            }

            InspectorTab::Service => {
                // Inline Add Consumable / Replacement Part Form
                body = body
                    .child(
                        div()
                            .p(px(12.0))
                            .rounded(px(10.0))
                            .bg(rgb(t.bg0_h))
                            .border_1()
                            .border_color(hex_alpha(t.fg1, 0.08))
                            .flex()
                            .flex_col()
                            .gap(px(7.0))
                            .child(section_heading(t, "Add Replacement Part / Filter"))
                            .child(self.render_inline_input(
                                "ed-part-name",
                                ActiveTextField::NewPartName,
                                self.new_part_name.clone(),
                                "Part name (e.g. 20x25x4 MERV 13)",
                                false,
                                cx,
                            ))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(6.0))
                                    .child(div().flex_1().child(self.render_inline_input(
                                        "ed-part-num",
                                        ActiveTextField::NewPartNumber,
                                        self.new_part_number.clone(),
                                        "Part # (optional)",
                                        false,
                                        cx,
                                    )))
                                    .child(primary_btn(
                                        t,
                                        "btn-submit-part",
                                        "Add",
                                        cx.listener(|this, _, _, cx| {
                                            this.commit_active_field();
                                            this.submit_new_part();
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    )
                    // Inline Log Service / Maintenance Form
                    .child(
                        div()
                            .p(px(12.0))
                            .rounded(px(10.0))
                            .bg(rgb(t.bg0_h))
                            .border_1()
                            .border_color(hex_alpha(t.fg1, 0.08))
                            .flex()
                            .flex_col()
                            .gap(px(7.0))
                            .child(section_heading(t, "Log Maintenance Event"))
                            .child(self.render_inline_input(
                                "ed-maint-sum",
                                ActiveTextField::NewMaintSummary,
                                self.new_maint_summary.clone(),
                                "Summary (e.g. Flushed tank, replaced filter)",
                                false,
                                cx,
                            ))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(6.0))
                                    .child(div().flex_1().child(self.render_inline_input(
                                        "ed-maint-cost",
                                        ActiveTextField::NewMaintCost,
                                        self.new_maint_cost.clone(),
                                        "Cost USD (e.g. 45)",
                                        false,
                                        cx,
                                    )))
                                    .child(secondary_btn(
                                        t,
                                        "btn-submit-maint",
                                        "Log Today",
                                        cx.listener(|this, _, _, cx| {
                                            this.commit_active_field();
                                            this.submit_new_maintenance();
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    )
                    // Parts List
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(section_heading(t, &format!("Saved Parts ({})", page.parts.len())))
                            .children(page.parts.iter().map(|p| {
                                div()
                                    .p(px(10.0))
                                    .rounded(px(8.0))
                                    .bg(rgb(t.bg0_h))
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.0))
                                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.fg0)).child(p.part_name.clone()))
                                    .child(div().text_xs().text_color(rgb(t.muted)).child(format!(
                                        "P/N {}  ·  Due {}",
                                        p.part_number.as_deref().unwrap_or("OEM"),
                                        p.next_due_at.as_deref().unwrap_or("—")
                                    )))
                            })),
                    )
                    // Service Log List
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(section_heading(t, &format!("Service History ({})", page.maintenance.len())))
                            .children(page.maintenance.iter().map(|m| {
                                div()
                                    .p(px(10.0))
                                    .rounded(px(8.0))
                                    .bg(rgb(t.bg0_h))
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.0))
                                    .child(
                                        div()
                                            .flex()
                                            .justify_between()
                                            .text_xs()
                                            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.fg0)).child(m.performed_at.clone()))
                                            .child(div().text_color(rgb(t.green)).child(m.maintenance_type.clone())),
                                    )
                                    .child(div().text_xs().text_color(rgb(t.fg1)).child(m.summary.clone()))
                            })),
                    );
            }
        }

        root.child(body)
    }

    fn insp_tab_btn(
        &self,
        id: &'static str,
        label: &str,
        tab: InspectorTab,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme;
        let active = self.inspector_tab == tab;
        div()
            .id(id)
            .flex_1()
            .py(px(5.0))
            .rounded(px(6.0))
            .bg(if active { rgb(t.bg1) } else { hex_alpha(t.bg0, 0.0) })
            .text_xs()
            .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
            .text_color(if active { rgb(t.fg0) } else { rgb(t.muted) })
            .flex()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.text_color(rgb(t.fg0)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.inspector_tab = tab;
                this.active_field = None;
                cx.notify();
            }))
            .child(label.to_string())
    }
}

fn section_heading(t: &ThemePalette, label: &str) -> impl IntoElement {
    div()
        .pb(px(3.0))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(t.muted))
        .child(label.to_string())
}

fn labeled_edit(t: &ThemePalette, label: &'static str, input: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(div().text_xs().text_color(rgb(t.muted)).child(label))
        .child(input)
}

fn stepper_row(
    t: &ThemePalette,
    id_prefix: &'static str,
    label: &'static str,
    value: String,
    accent_hex: u32,
    on_dec: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_inc: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(8.0))
        .bg(rgb(t.bg0_h))
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(div().size(px(6.0)).rounded(px(99.0)).bg(rgb(accent_hex)))
                .child(div().text_xs().text_color(rgb(t.muted)).child(label)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .id((id_prefix, 0usize))
                        .w(px(24.0))
                        .h(px(22.0))
                        .rounded(px(5.0))
                        .bg(rgb(t.bg1))
                        .text_xs()
                        .text_color(rgb(t.fg0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(t.bg2)))
                        .on_click(on_dec)
                        .child("−"),
                )
                .child(
                    div()
                        .w(px(54.0))
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(t.fg0))
                        .flex()
                        .justify_center()
                        .child(value),
                )
                .child(
                    div()
                        .id((id_prefix, 1usize))
                        .w(px(24.0))
                        .h(px(22.0))
                        .rounded(px(5.0))
                        .bg(rgb(t.bg1))
                        .text_xs()
                        .text_color(rgb(t.fg0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(t.bg2)))
                        .on_click(on_inc)
                        .child("+"),
                ),
        )
}
