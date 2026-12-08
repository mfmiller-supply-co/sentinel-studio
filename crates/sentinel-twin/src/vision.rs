use std::path::Path;
use std::process::Command;

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::taxonomy::{allowed_classes_csv, lookup_equipment};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisionProviderKind {
    /// Local Mac Ollama server (`OLLAMA_URL`, default `http://localhost:11434`, e.g. `qwen2.5vl:7b`)
    Ollama,
    /// Local MLX VLM / LM Studio / llama.cpp OpenAI-compatible endpoint (`OPENAI_COMPAT_URL`)
    OpenAiCompat,
    /// Google Gemini Vision API (`GEMINI_API_KEY`, e.g. `gemini-2.5-flash` or `gemini-2.5-pro`)
    Gemini,
    /// Zero-VLM fallback: lifts manual `.scpkg` annotations directly into the detection queue
    AnnotationsOnly,
}

#[derive(Debug, Clone)]
pub struct VisionConfig {
    pub provider: VisionProviderKind,
    pub model: String,
    pub endpoint_url: String,
    pub api_key: Option<String>,
}

impl VisionConfig {
    pub fn from_env(provider_name: &str, model_override: Option<String>) -> Self {
        match provider_name.to_lowercase().as_str() {
            "gemini" => Self {
                provider: VisionProviderKind::Gemini,
                model: model_override
                    .or_else(|| std::env::var("GEMINI_MODEL").ok())
                    .unwrap_or_else(|| "gemini-2.5-flash".to_string()),
                endpoint_url: "https://generativelanguage.googleapis.com/v1beta".to_string(),
                api_key: std::env::var("GEMINI_API_KEY").ok(),
            },
            "mlx" | "openai-compat" | "openai_compat" | "lmstudio" => Self {
                provider: VisionProviderKind::OpenAiCompat,
                model: model_override
                    .or_else(|| std::env::var("MLX_VLM_MODEL").ok())
                    .unwrap_or_else(|| "mlx-community/Qwen2.5-VL-7B-Instruct-4bit".to_string()),
                endpoint_url: std::env::var("MLX_VLM_URL")
                    .or_else(|_| std::env::var("OPENAI_COMPAT_URL"))
                    .unwrap_or_else(|_| "http://127.0.0.1:8000/v1/chat/completions".to_string()),
                api_key: std::env::var("OPENAI_COMPAT_API_KEY").ok(),
            },
            "annotations" | "none" => Self {
                provider: VisionProviderKind::AnnotationsOnly,
                model: "scpkg_annotations".to_string(),
                endpoint_url: String::new(),
                api_key: None,
            },
            _ => Self {
                provider: VisionProviderKind::Ollama,
                model: model_override
                    .or_else(|| std::env::var("OLLAMA_VISION_MODEL").ok())
                    .unwrap_or_else(|| "qwen2.5vl:7b".to_string()),
                endpoint_url: std::env::var("OLLAMA_URL")
                    .unwrap_or_else(|_| "http://127.0.0.1:11434".to_string()),
                api_key: None,
            },
        }
    }

    pub fn backend_label(&self) -> String {
        match self.provider {
            VisionProviderKind::Ollama => format!("ollama:{}", self.model),
            VisionProviderKind::OpenAiCompat => format!("mlx:{}", self.model),
            VisionProviderKind::Gemini => format!("gemini:{}", self.model),
            VisionProviderKind::AnnotationsOnly => "scpkg_annotation".to_string(),
        }
    }
}

/// Structured output returned by any Vision/OCR backend for one `.scpkg` frame.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VisionEquipmentHit {
    pub equipment_class: String,
    pub suggested_name: String,
    pub confidence: f64,
    /// Normalized 2D bounding box `[ymin, xmin, ymax, xmax]` in `0.0..=1.0`
    pub bbox_2d: [f64; 4],
    pub manufacturer: Option<String>,
    pub model_number: Option<String>,
    pub serial_number: Option<String>,
    #[serde(default)]
    pub specs: Value,
}

#[derive(Debug, Deserialize)]
struct VisionResponseEnvelope {
    #[serde(default)]
    detections: Vec<VisionEquipmentHit>,
}

fn build_equipment_prompt() -> String {
    format!(
        "You are Sentinel's residential infrastructure & smart-home inspector. \
Analyze this photograph and detect functional home infrastructure, serviceable equipment, smart lighting (Philips Hue / sconces / recessed lights), cameras/doorbells, and seasonal lighting or outdoor seasonal decor (holiday string lights, wreaths, pumpkins). \
IGNORE ordinary indoor furniture and clutter (chairs, couches, pillows, rugs, toys, dishes). \
Allowed equipment_class values ONLY: [{}]. \
For every pertinent item visible, estimate its normalized 2D bounding box [ymin, xmin, ymax, xmax] in 0.0..1.0 \
and OCR any visible nameplate details (manufacturer, model_number, serial_number, voltage, amps, btu, capacity, circuit_labels). \
Return ONLY valid JSON matching: \
{{\"detections\": [{{\"equipment_class\": \"...\", \"suggested_name\": \"...\", \"confidence\": 0.92, \
\"bbox_2d\": [0.1, 0.2, 0.7, 0.6], \"manufacturer\": null, \"model_number\": null, \"serial_number\": null, \"specs\": {{}}}}]}}.",
        allowed_classes_csv()
    )
}

/// Ensures HEIC images from iOS `.scpkg` bundles are converted to JPEG (via macOS `sips`) before base64 encoding.
fn load_image_as_jpeg_base64(image_path: &Path) -> Result<(String, &'static str), String> {
    let ext = image_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();

    if ext == "jpg" || ext == "jpeg" {
        let bytes = std::fs::read(image_path).map_err(|e| format!("read jpeg: {e}"))?;
        return Ok((base64::engine::general_purpose::STANDARD.encode(bytes), "image/jpeg"));
    }
    if ext == "png" {
        let bytes = std::fs::read(image_path).map_err(|e| format!("read png: {e}"))?;
        return Ok((base64::engine::general_purpose::STANDARD.encode(bytes), "image/png"));
    }

    // Convert HEIC (or other Apple image format) to temporary JPEG using built-in macOS `sips`
    let tmp_jpg = std::env::temp_dir().join(format!("sentinel_vis_{}.jpg", uuid::Uuid::new_v4()));
    let status = Command::new("sips")
        .args(["-s", "format", "jpeg", "-Z", "1600"])
        .arg(image_path)
        .arg("--out")
        .arg(&tmp_jpg)
        .output()
        .map_err(|e| format!("failed to run sips for HEIC conversion: {e}"))?;

    if !status.status.success() {
        return Err(format!(
            "sips failed converting {}: {}",
            image_path.display(),
            String::from_utf8_lossy(&status.stderr)
        ));
    }
    let bytes = std::fs::read(&tmp_jpg).map_err(|e| format!("read converted jpg: {e}"))?;
    let _ = std::fs::remove_file(&tmp_jpg);
    Ok((base64::engine::general_purpose::STANDARD.encode(bytes), "image/jpeg"))
}

fn parse_vision_json(raw_text: &str) -> Result<Vec<VisionEquipmentHit>, String> {
    // Strip optional markdown code fences if a local VLM wraps its JSON
    let cleaned = raw_text
        .trim()
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim();

    let parsed: VisionResponseEnvelope =
        serde_json::from_str(cleaned).map_err(|e| format!("vision JSON parse error: {e} (raw: {cleaned})"))?;

    // Strictly filter to our pertinent equipment whitelist (rejects any hallucinated decor!)
    let filtered = parsed
        .detections
        .into_iter()
        .filter(|hit| lookup_equipment(&hit.equipment_class).is_some())
        .collect();
    Ok(filtered)
}

pub async fn detect_equipment_in_image(
    config: &VisionConfig,
    image_path: &Path,
) -> Result<Vec<VisionEquipmentHit>, String> {
    if config.provider == VisionProviderKind::AnnotationsOnly {
        return Ok(Vec::new());
    }

    let (b64, mime) = load_image_as_jpeg_base64(image_path)?;
    let prompt = build_equipment_prompt();
    let client = reqwest::Client::new();

    match config.provider {
        VisionProviderKind::Ollama => {
            let url = format!("{}/api/chat", config.endpoint_url.trim_end_matches('/'));
            let body = json!({
                "model": config.model,
                "stream": false,
                "format": "json",
                "messages": [{
                    "role": "user",
                    "content": prompt,
                    "images": [b64]
                }]
            });
            let resp: Value = client
                .post(&url)
                .json(&body)
                .send()
                .await
                .map_err(|e| format!("Ollama request failed ({url}): {e}"))?
                .error_for_status()
                .map_err(|e| format!("Ollama HTTP error: {e}"))?
                .json()
                .await
                .map_err(|e| format!("Ollama decode error: {e}"))?;
            let content = resp["message"]["content"]
                .as_str()
                .ok_or_else(|| "Ollama response missing message.content".to_string())?;
            parse_vision_json(content)
        }
        VisionProviderKind::OpenAiCompat => {
            let mut req = client.post(&config.endpoint_url);
            if let Some(ref key) = config.api_key {
                req = req.bearer_auth(key);
            }
            let data_url = format!("data:{mime};base64,{b64}");
            let body = json!({
                "model": config.model,
                "response_format": { "type": "json_object" },
                "messages": [{
                    "role": "user",
                    "content": [
                        { "type": "text", "text": prompt },
                        { "type": "image_url", "image_url": { "url": data_url } }
                    ]
                }]
            });
            let resp: Value = req
                .json(&body)
                .send()
                .await
                .map_err(|e| format!("OpenAI-compat request failed: {e}"))?
                .error_for_status()
                .map_err(|e| format!("OpenAI-compat HTTP error: {e}"))?
                .json()
                .await
                .map_err(|e| format!("OpenAI-compat decode error: {e}"))?;
            let content = resp["choices"][0]["message"]["content"]
                .as_str()
                .ok_or_else(|| "OpenAI-compat response missing choices[0].message.content".to_string())?;
            parse_vision_json(content)
        }
        VisionProviderKind::Gemini => {
            let key = config.api_key.as_deref().ok_or_else(|| {
                "GEMINI_API_KEY environment variable is required for --backend gemini".to_string()
            })?;
            let url = format!(
                "{}/models/{}:generateContent?key={}",
                config.endpoint_url.trim_end_matches('/'),
                config.model,
                key
            );
            let body = json!({
                "contents": [{
                    "parts": [
                        { "text": prompt },
                        { "inline_data": { "mime_type": mime, "data": b64 } }
                    ]
                }],
                "generationConfig": {
                    "responseMimeType": "application/json",
                    "temperature": 0.1
                }
            });
            let resp: Value = client
                .post(&url)
                .json(&body)
                .send()
                .await
                .map_err(|e| format!("Gemini request failed: {e}"))?
                .error_for_status()
                .map_err(|e| format!("Gemini HTTP error: {e}"))?
                .json()
                .await
                .map_err(|e| format!("Gemini decode error: {e}"))?;
            let content = resp["candidates"][0]["content"]["parts"][0]["text"]
                .as_str()
                .ok_or_else(|| "Gemini response missing candidates[0].content.parts[0].text".to_string())?;
            parse_vision_json(content)
        }
        VisionProviderKind::AnnotationsOnly => Ok(Vec::new()),
    }
}
