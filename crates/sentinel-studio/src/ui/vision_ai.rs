use gpui::prelude::FluentBuilder;
use gpui::*;
use sentinel_twin::models::EquipmentDetection;

use crate::state::{ActiveTextField, SentinelStudioView};
use crate::ui::viewport::hex_alpha;
use crate::ui::{
    editorial_inner, editorial_page, panel_card, primary_btn, progress_bar, secondary_btn,
    subtle_tag,
};

const PROVIDERS: [(&str, &str, &str, &str); 4] = [
    ("ollama", "Ollama", "On-device", "qwen2.5vl:7b"),
    ("mlx", "Apple MLX", "Metal", "Qwen2.5-VL"),
    ("gemini", "Gemini", "OCR & panels", "2.5-flash"),
    ("annotations", "Manual Pins", "Offline", "No AI"),
];

impl SentinelStudioView {
    pub fn render_ai_vision_workspace(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let pipe = self.pipeline_snapshot();
        let pending: Vec<&EquipmentDetection> = self
            .detections
            .iter()
            .filter(|d| d.review_status == "pending_review")
            .collect();
        let high_conf_cnt = pending.iter().filter(|d| d.confidence >= 0.85).count();
        let reviewed_cnt = self.detections.len().saturating_sub(pending.len());

        editorial_page("vision-scroll").child(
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
                                .child("Vision"),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .child(subtle_tag(
                                    if self.gemini_key_present() { "Gemini Ready" } else { "Local" },
                                    if self.gemini_key_present() { t.green } else { t.aqua },
                                )),
                        ),
                )
                // 2x2 Engine Grid + Credentials
                .child(
                    panel_card(t)
                        .w_full()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(t.fg0))
                                .child("Engine"),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .gap(px(10.0))
                                .children(PROVIDERS.iter().take(2).enumerate().map(|(i, p)| {
                                    self.render_provider_card(i, *p, cx)
                                })),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .gap(px(10.0))
                                .children(PROVIDERS.iter().skip(2).take(2).enumerate().map(|(i, p)| {
                                    self.render_provider_card(i + 2, *p, cx)
                                })),
                        )
                        .child(
                            div()
                                .w_full()
                                .pt(px(8.0))
                                .border_t_1()
                                .border_color(hex_alpha(t.fg1, 0.06))
                                .flex()
                                .gap(px(12.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.0))
                                        .child(div().text_xs().text_color(rgb(t.muted)).child("Gemini API Key"))
                                        .child(self.render_inline_input(
                                            "ed-gemini-key",
                                            ActiveTextField::GeminiApiKey,
                                            self.gemini_api_key.clone(),
                                            "AIza…",
                                            true,
                                            cx,
                                        )),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.0))
                                        .child(div().text_xs().text_color(rgb(t.muted)).child("Ollama URL"))
                                        .child(self.render_inline_input(
                                            "ed-ollama-url",
                                            ActiveTextField::OllamaUrl,
                                            self.ollama_url.clone(),
                                            "http://127.0.0.1:11434",
                                            false,
                                            cx,
                                        )),
                                ),
                        ),
                )
                // Automatic iOS-to-Twin AI Pipeline Controls + Live Background Progress
                .child(
                    panel_card(t)
                        .w_full()
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(12.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(3.0))
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(t.fg0))
                                                .child("Automatic iOS Upload Pipeline"),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(t.muted))
                                                .child("Auto-verify, match room, OCR nameplates, dedupe & Blender-mint on Wi-Fi upload"),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .id("btn-toggle-auto-ingest")
                                                .px(px(10.0))
                                                .py(px(6.0))
                                                .rounded(px(8.0))
                                                .bg(if self.auto_ingest_on_upload {
                                                    hex_alpha(t.green, 0.16)
                                                } else {
                                                    rgb(t.bg0_h)
                                                })
                                                .border_1()
                                                .border_color(if self.auto_ingest_on_upload {
                                                    hex_alpha(t.green, 0.45)
                                                } else {
                                                    hex_alpha(t.fg1, 0.10)
                                                })
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(if self.auto_ingest_on_upload {
                                                    rgb(t.green)
                                                } else {
                                                    rgb(t.muted)
                                                })
                                                .cursor_pointer()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.auto_ingest_on_upload = !this.auto_ingest_on_upload;
                                                    this.persist_user_settings();
                                                    this.status_line = if this.auto_ingest_on_upload {
                                                        "Auto-Ingest on iOS upload enabled".into()
                                                    } else {
                                                        "Auto-Ingest paused (manual Capture ingest only)".into()
                                                    };
                                                    cx.notify();
                                                }))
                                                .child(if self.auto_ingest_on_upload {
                                                    "● Auto-Ingest: ON"
                                                } else {
                                                    "○ Auto-Ingest: OFF"
                                                }),
                                        )
                                        .child(
                                            div()
                                                .id("btn-toggle-auto-approve")
                                                .px(px(10.0))
                                                .py(px(6.0))
                                                .rounded(px(8.0))
                                                .bg(if self.auto_approve_high_conf {
                                                    hex_alpha(t.accent, 0.18)
                                                } else {
                                                    rgb(t.bg0_h)
                                                })
                                                .border_1()
                                                .border_color(if self.auto_approve_high_conf {
                                                    hex_alpha(t.accent, 0.48)
                                                } else {
                                                    hex_alpha(t.fg1, 0.10)
                                                })
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(if self.auto_approve_high_conf {
                                                    rgb(t.accent)
                                                } else {
                                                    rgb(t.muted)
                                                })
                                                .cursor_pointer()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.auto_approve_high_conf = !this.auto_approve_high_conf;
                                                    this.persist_user_settings();
                                                    this.status_line = if this.auto_approve_high_conf {
                                                        "Auto-Approve ≥ 90% ON (high-confidence items auto-mint in Blender)".into()
                                                    } else {
                                                        "Semi-Auto mode ON (review all items before minting)".into()
                                                    };
                                                    cx.notify();
                                                }))
                                                .child(if self.auto_approve_high_conf {
                                                    "⚡ Auto-Approve ≥ 90%"
                                                } else {
                                                    "Review First (Semi-Auto)"
                                                }),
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
                        }),
                )
                // Compact Breaker Panel OCR Bar
                .child(
                    panel_card(t)
                        .w_full()
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(16.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .flex()
                                        .items_center()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(t.fg0))
                                                .child("Breaker Panel OCR"),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(t.muted))
                                                .child("Auto-map circuits from panel schedule photo"),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .child(primary_btn(
                                            t,
                                            "btn-panel-ocr-picker",
                                            "Scan Photo…",
                                            cx.listener(|this, _, _, cx| {
                                                this.ocr_breaker_panel_via_dialog(cx);
                                                cx.notify();
                                            }),
                                        )),
                                ),
                        ),
                )
                // Pending Review Queue Feed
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
                                        .child(format!("Detected Equipment ({})", pending.len())),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(t.muted))
                                                .child(format!("{reviewed_cnt} previously reviewed")),
                                        )
                                        .when(high_conf_cnt > 0, |d| {
                                            d.child(primary_btn(
                                                t,
                                                "btn-approve-all-hc",
                                                format!("Approve All ≥ 85% ({high_conf_cnt})"),
                                                cx.listener(|this, _, _, cx| {
                                                    this.approve_all_high_confidence(0.85);
                                                    cx.notify();
                                                }),
                                            ))
                                        }),
                                ),
                        )
                        .when(pending.is_empty(), |d| {
                            d.child(
                                div()
                                    .py(px(26.0))
                                    .rounded(px(10.0))
                                    .bg(rgb(t.bg0_h))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(rgb(t.fg0)).child("All caught up"))
                                    .child(div().text_xs().text_color(rgb(t.muted)).child("Upload a room scan from iPhone — Auto-Ingest will queue & preview assets here.")),
                            )
                        })
                        .children(pending.into_iter().enumerate().map(|(i, det)| {
                            let id_approve = det.id.clone();
                            let id_reject = det.id.clone();
                            let col = t.domain_hex(&det.domain);
                            let thumb_opt = self.detection_thumbnail(det);
                            let specs_v: serde_json::Value =
                                serde_json::from_str(&det.ocr_specs_json).unwrap_or_default();
                            let matched_name = specs_v
                                .get("matched_asset_name")
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string());
                            let approve_label = if matched_name.is_some() {
                                "Merge Specs into Existing Asset"
                            } else {
                                "Mint in Blender & Add to Twin"
                            };

                            div()
                                .p(px(14.0))
                                .rounded(px(11.0))
                                .bg(rgb(t.bg0_h))
                                .border_1()
                                .border_color(hex_alpha(t.fg1, 0.08))
                                .flex()
                                .gap(px(14.0))
                                .items_start()
                                .when_some(thumb_opt, |card, thumb| {
                                    card.child(
                                        div()
                                            .w(px(116.0))
                                            .h(px(88.0))
                                            .flex_shrink_0()
                                            .rounded(px(8.0))
                                            .overflow_hidden()
                                            .bg(rgb(t.bg1))
                                            .border_1()
                                            .border_color(hex_alpha(t.fg1, 0.10))
                                            .child(
                                                img(thumb)
                                                    .w(px(116.0))
                                                    .h(px(88.0))
                                                    .object_fit(ObjectFit::Cover),
                                            ),
                                    )
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .flex()
                                                .justify_between()
                                                .items_start()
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
                                                                .child(subtle_tag(det.domain.clone(), col))
                                                                .child(if let Some(ref mn) = matched_name {
                                                                    subtle_tag(format!("Update · {mn}"), t.aqua)
                                                                } else {
                                                                    subtle_tag("New Asset".to_string(), t.green)
                                                                })
                                                                .child(
                                                                    div()
                                                                        .text_xs()
                                                                        .text_color(rgb(t.muted))
                                                                        .child(det.equipment_class.replace('_', " ")),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_base()
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(rgb(t.fg0))
                                                                .child(det.suggested_name.clone()),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .w(px(104.0))
                                                        .flex()
                                                        .flex_col()
                                                        .items_end()
                                                        .gap(px(4.0))
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(rgb(t.muted))
                                                                .child(format!("{:.0}% match", det.confidence * 100.0)),
                                                        )
                                                        .child(progress_bar(t, det.confidence as f32, t.green)),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(t.muted))
                                                .child(format!(
                                                    "Room: {}  ·  OCR: {} {}  ·  Serial {}  ·  via {}",
                                                    det.room_hint.as_deref().unwrap_or("Unassigned"),
                                                    det.ocr_manufacturer.as_deref().unwrap_or("Unlisted"),
                                                    det.ocr_model_number.as_deref().unwrap_or(""),
                                                    det.ocr_serial_number.as_deref().unwrap_or("—"),
                                                    det.vision_backend
                                                )),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .gap(px(10.0))
                                                .pt(px(2.0))
                                                .child(primary_btn(
                                                    t,
                                                    ("ai-approve", i),
                                                    approve_label,
                                                    cx.listener(move |this, _, _, cx| {
                                                        this.approve_detection(id_approve.clone());
                                                        cx.notify();
                                                    }),
                                                ))
                                                .child(secondary_btn(
                                                    t,
                                                    ("ai-reject", i),
                                                    "Dismiss",
                                                    cx.listener(move |this, _, _, cx| {
                                                        this.reject_det(id_reject.clone());
                                                        cx.notify();
                                                    }),
                                                )),
                                        ),
                                )
                        })),
                ),
        )
    }

    fn render_provider_card(
        &self,
        idx: usize,
        (id, title, subtitle, model_badge): (&'static str, &'static str, &'static str, &'static str),
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme;
        let active = self.vision_backend == id;
        let bid = id.to_string();

        div()
            .id(("vis-prov", idx))
            .flex_1()
            .min_w(px(0.0))
            .p(px(14.0))
            .rounded(px(11.0))
            .bg(if active { rgb(t.bg1) } else { rgb(t.bg0_h) })
            .border_1()
            .border_color(if active {
                rgb(t.accent)
            } else {
                hex_alpha(t.fg1, 0.08)
            })
            .flex()
            .flex_col()
            .gap(px(6.0))
            .cursor_pointer()
            .hover(|s| s.border_color(hex_alpha(t.accent, 0.6)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.vision_backend = bid.clone();
                this.sync_pipeline_config();
                this.status_line = format!("Active Vision provider → {}", bid);
                cx.notify();
            }))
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
                            .child(title),
                    )
                    .child(subtle_tag(
                        if active { "Selected" } else { model_badge },
                        if active { t.accent } else { t.muted },
                    )),
            )
            .child(div().text_xs().text_color(rgb(t.muted)).child(subtitle))
    }
}
