use std::path::Path;
use std::process::Command;

use base64::Engine;
use diesel::prelude::*;
use diesel::sqlite::SqliteConnection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::db::now_utc;
use crate::models::{SystemEdge, SystemNode};
use crate::schema::{system_edges, system_nodes};
use crate::vision::{VisionConfig, VisionProviderKind};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedBreakerSlot {
    pub slot: String,
    pub label: String,
    pub amps: Option<i32>,
    pub volts: Option<i32>,
    #[serde(default)]
    pub gfci: bool,
    #[serde(default)]
    pub afci: bool,
    #[serde(default)]
    pub backup_protected: bool,
}

#[derive(Debug, Deserialize)]
struct PanelDirectoryEnvelope {
    #[serde(default)]
    breakers: Vec<ParsedBreakerSlot>,
}

/// Calls Gemini / Ollama / MLX Vision to OCR an electrical panel door directory photo into
/// structured breaker/circuit records (`slot`, `label`, `amps`, `volts`, `gfci`, `afci`).
pub async fn extract_panel_directory_from_photo(
    config: &VisionConfig,
    image_path: &Path,
) -> Result<Vec<ParsedBreakerSlot>, String> {
    if config.provider == VisionProviderKind::AnnotationsOnly {
        return Err("Panel directory OCR requires --backend gemini, ollama, or mlx".into());
    }

    let tmp_jpg = std::env::temp_dir().join(format!("sentinel_pnl_{}.jpg", uuid::Uuid::new_v4()));
    let ext = image_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    let img_bytes = if ext == "jpg" || ext == "jpeg" {
        std::fs::read(image_path).map_err(|e| e.to_string())?
    } else {
        let out = Command::new("sips")
            .args(["-s", "format", "jpeg", "-Z", "2200"])
            .arg(image_path)
            .arg("--out")
            .arg(&tmp_jpg)
            .output()
            .map_err(|e| format!("sips failed: {e}"))?;
        if !out.status.success() {
            return Err(format!("sips error: {}", String::from_utf8_lossy(&out.stderr)));
        }
        let b = std::fs::read(&tmp_jpg).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&tmp_jpg);
        b
    };

    let b64 = base64::engine::general_purpose::STANDARD.encode(img_bytes);
    let prompt = "Read this residential electrical breaker panel directory carefully. \
Extract EVERY visible circuit/breaker slot in order. Return ONLY valid JSON matching: \
{\"breakers\": [{\"slot\": \"1\", \"label\": \"Kitchen GFCI\", \"amps\": 20, \"volts\": 120, \"gfci\": true, \"afci\": false, \"backup_protected\": false}]}. \
For 240V double-pole breakers, combine slot like \"1-3\" and set volts=240.";

    let client = reqwest::Client::new();
    let raw_text = match config.provider {
        VisionProviderKind::Gemini => {
            let key = config
                .api_key
                .as_deref()
                .ok_or("GEMINI_API_KEY env var required for Gemini panel OCR")?;
            let url = format!(
                "{}/models/{}:generateContent?key={}",
                config.endpoint_url.trim_end_matches('/'),
                config.model,
                key
            );
            let body = json!({
                "contents": [{ "parts": [
                    { "text": prompt },
                    { "inline_data": { "mime_type": "image/jpeg", "data": b64 } }
                ]}],
                "generationConfig": { "responseMimeType": "application/json", "temperature": 0.05 }
            });
            let resp: Value = client
                .post(&url)
                .json(&body)
                .send()
                .await
                .map_err(|e| e.to_string())?
                .error_for_status()
                .map_err(|e| e.to_string())?
                .json()
                .await
                .map_err(|e| e.to_string())?;
            resp["candidates"][0]["content"]["parts"][0]["text"]
                .as_str()
                .ok_or("Gemini missing text")?
                .to_string()
        }
        VisionProviderKind::Ollama => {
            let url = format!("{}/api/chat", config.endpoint_url.trim_end_matches('/'));
            let body = json!({
                "model": config.model,
                "stream": false,
                "format": "json",
                "messages": [{ "role": "user", "content": prompt, "images": [b64] }]
            });
            let resp: Value = client
                .post(&url)
                .json(&body)
                .send()
                .await
                .map_err(|e| e.to_string())?
                .error_for_status()
                .map_err(|e| e.to_string())?
                .json()
                .await
                .map_err(|e| e.to_string())?;
            resp["message"]["content"]
                .as_str()
                .ok_or("Ollama missing message.content")?
                .to_string()
        }
        VisionProviderKind::OpenAiCompat => {
            let mut req = client.post(&config.endpoint_url);
            if let Some(ref k) = config.api_key {
                req = req.bearer_auth(k);
            }
            let body = json!({
                "model": config.model,
                "response_format": { "type": "json_object" },
                "messages": [{ "role": "user", "content": [
                    { "type": "text", "text": prompt },
                    { "type": "image_url", "image_url": { "url": format!("data:image/jpeg;base64,{b64}") } }
                ]}]
            });
            let resp: Value = req
                .json(&body)
                .send()
                .await
                .map_err(|e| e.to_string())?
                .error_for_status()
                .map_err(|e| e.to_string())?
                .json()
                .await
                .map_err(|e| e.to_string())?;
            resp["choices"][0]["message"]["content"]
                .as_str()
                .ok_or("OpenAI-compat missing text")?
                .to_string()
        }
        VisionProviderKind::AnnotationsOnly => unreachable!(),
    };

    let cleaned = raw_text
        .trim()
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim();
    let parsed: PanelDirectoryEnvelope =
        serde_json::from_str(cleaned).map_err(|e| format!("panel JSON parse error: {e}"))?;
    Ok(parsed.breakers)
}

/// Mints breaker `system_nodes` and `feeds_breaker` `system_edges` attached to an electrical panel asset.
pub fn mint_breaker_nodes_for_panel(
    conn: &mut SqliteConnection,
    panel_asset_id: &str,
    breakers: &[ParsedBreakerSlot],
) -> Result<usize, String> {
    let panel_node: SystemNode = system_nodes::table
        .filter(system_nodes::physical_asset_id.eq(panel_asset_id))
        .select(SystemNode::as_select())
        .first(conn)
        .map_err(|e| format!("panel asset '{panel_asset_id}' has no system_node: {e}"))?;

    let ts = now_utc();
    let mut created = 0usize;

    for b in breakers {
        let slug = b
            .slot
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect::<String>()
            .to_lowercase();
        let node_id = format!("el_ckt_{}_{}", panel_asset_id, slug);

        let node = SystemNode {
            id: node_id.clone(),
            domain: "electrical".into(),
            node_type: "breaker".into(),
            label: format!("Breaker {} — {}", b.slot, b.label),
            spatial_element_id: panel_node.spatial_element_id.clone(),
            room_id: panel_node.room_id.clone(),
            physical_asset_id: None,
            sentinel_device_id: None,
            backup_power_protected: if b.backup_protected { 1 } else { 0 },
            provenance_id: panel_node.provenance_id.clone(),
            properties_json: json!({
                "slot": b.slot,
                "amps": b.amps,
                "volts": b.volts,
                "gfci": b.gfci,
                "afci": b.afci
            })
            .to_string(),
            created_at: ts.clone(),
            updated_at: ts.clone(),
        };

        if diesel::insert_or_ignore_into(system_nodes::table)
            .values(&node)
            .execute(conn)
            .is_ok()
        {
            let edge = SystemEdge {
                id: format!("edge_brk_{}_{}", panel_asset_id, slug),
                domain: "electrical".into(),
                edge_type: "feeds_breaker".into(),
                source_node_id: panel_node.id.clone(),
                target_node_id: node_id,
                routing_polyline_json: None,
                provenance_id: panel_node.provenance_id.clone(),
                properties_json: json!({ "slot": b.slot }).to_string(),
                created_at: ts.clone(),
            };
            let _ = diesel::insert_or_ignore_into(system_edges::table)
                .values(&edge)
                .execute(conn);
            created += 1;
        }
    }
    Ok(created)
}
