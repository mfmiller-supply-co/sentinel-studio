use std::path::Path;

use diesel::sqlite::SqliteConnection;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::db::{load_asset_service_page, load_twin_scene, now_utc, sha256_hex};
use crate::glb_builder::{generate_procedural_equipment_glb, EquipmentGlbMetadata};
use crate::models::{AssetServicePageResponse, TwinSceneResponse};
use crate::shell_builder::ParametricHouseSpec;
use crate::tree_catalog::TREE_SPECIES;

/// Deterministic, Three.js/Web-optimized Sentinel Twin Export Bundle (`.stwin` directory).
/// Contains:
///   - `release_manifest.json` (schema v1.0.0, content-addressed SHA-256 index, glTF chunk URLs)
///   - `graph/scene.json` (rooms, clickable 3D equipment transforms, 3D system polylines)
///   - `graph/service_pages.json` (complete Service Page payloads keyed by `physical_asset_id`)
///   - `rooms/*.glb` (architectural shells in glTF Y-up)
///   - `models/*.glb` (clickable physical equipment models with embedded `extras.service_route`)
///   - `checksums.sha256`
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StwinArtifactEntry {
    pub relative_path: String,
    pub sha256: String,
    pub size_bytes: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StwinCompressionStats {
    pub codec: String,
    pub tool: String,
    pub glbs_total: usize,
    pub glbs_compressed: usize,
    pub glbs_skipped: usize,
    pub bytes_before: usize,
    pub bytes_after: usize,
    pub saved_pct: f64,
}

#[derive(Debug, Clone)]
pub struct StwinExportOptions {
    /// When true (default), run post-export `gltfpack -cc` (`EXT_meshopt_compression` +
    /// quantization + static mesh merging by material, preserving dynamic runtime mesh names
    /// such as `WindowGlass*`, `SiteTerrain`, `TreeFoliage_*`, `TreeNeedles_*`, `TreeTrunk`,
    /// and `LightBulbs_*`) on exported `.glb` assets before writing `release_manifest.json`
    /// and `checksums.sha256`. Gracefully falls back to raw GLBs if `gltfpack` is unavailable.
    pub compress_glbs: bool,
}

impl Default for StwinExportOptions {
    fn default() -> Self {
        Self {
            compress_glbs: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StwinReleaseManifest {
    pub format: String,
    pub schema_version: String,
    pub release_id: String,
    pub exported_at_utc: String,
    pub coordinate_frame: String,
    pub room_count: usize,
    pub equipment_count: usize,
    pub connection_count: usize,
    #[serde(default)]
    pub walls_count: usize,
    #[serde(default)]
    pub wires_count: usize,
    #[serde(default)]
    pub catalog_count: usize,
    #[serde(default)]
    pub materials_count: usize,
    #[serde(default)]
    pub events_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compression: Option<StwinCompressionStats>,
    pub artifacts: Vec<StwinArtifactEntry>,
}

pub fn export_stwin_bundle(
    conn: &mut SqliteConnection,
    assets_dir: &Path,
    out_bundle_dir: &Path,
) -> Result<StwinReleaseManifest, String> {
    export_stwin_bundle_with_options(
        conn,
        assets_dir,
        out_bundle_dir,
        &StwinExportOptions::default(),
    )
}

pub fn export_stwin_bundle_with_options(
    conn: &mut SqliteConnection,
    assets_dir: &Path,
    out_bundle_dir: &Path,
    options: &StwinExportOptions,
) -> Result<StwinReleaseManifest, String> {
    let scene: TwinSceneResponse = load_twin_scene(conn, assets_dir)?;

    if out_bundle_dir.exists() {
        std::fs::remove_dir_all(out_bundle_dir)
            .map_err(|e| format!("clean out bundle dir: {e}"))?;
    }
    std::fs::create_dir_all(out_bundle_dir.join("graph")).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(out_bundle_dir.join("rooms")).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(out_bundle_dir.join("models")).map_err(|e| e.to_string())?;

    let mut artifacts: Vec<StwinArtifactEntry> = Vec::new();
    let mut record_bytes = |rel: &str, bytes: &[u8]| -> Result<(), String> {
        let dest = out_bundle_dir.join(rel);
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        std::fs::write(&dest, bytes).map_err(|e| format!("write {rel}: {e}"))?;
        artifacts.push(StwinArtifactEntry {
            relative_path: rel.to_string(),
            sha256: sha256_hex(bytes),
            size_bytes: bytes.len(),
        });
        Ok(())
    };

    // 1. Copy room shell GLBs
    for shell in &scene.room_shells {
        let rel = shell.glb_url.trim_start_matches("/assets/");
        let src = assets_dir.join(rel);
        if src.is_file() {
            let bytes = std::fs::read(&src).map_err(|e| format!("read {rel}: {e}"))?;
            record_bytes(rel, &bytes)?;
        }
    }

    // 2. Copy clickable equipment GLBs + collect full Service Page payloads
    let mut service_pages: Vec<AssetServicePageResponse> = Vec::new();
    for item in &scene.equipment {
        let rel = &item.model.glb_relative_path;
        let src = assets_dir.join(rel);
        if src.is_file() {
            let bytes = std::fs::read(&src).map_err(|e| format!("read {rel}: {e}"))?;
            record_bytes(rel, &bytes)?;
        }
        if let Ok(page) = load_asset_service_page(conn, &item.asset.id) {
            service_pages.push(page);
        }
    }

    // 3. Emit Three.js/Sentinel scene graph + full Service Page index JSON
    let scene_bytes = serde_json::to_vec_pretty(&scene).map_err(|e| e.to_string())?;
    record_bytes("graph/scene.json", &scene_bytes)?;

    let pages_map: serde_json::Map<String, serde_json::Value> = service_pages
        .into_iter()
        .map(|p| (p.asset.id.clone(), serde_json::to_value(p).unwrap()))
        .collect();
    let pages_bytes = serde_json::to_vec_pretty(&json!({ "service_pages": pages_map }))
        .map_err(|e| e.to_string())?;
    record_bytes("graph/service_pages.json", &pages_bytes)?;

    // 4. Emit structured Wall Elevation + 16" OC Stud Grid metadata (`graph/walls.json`)
    let (walls_json_bytes, walls_count) = load_or_synthesize_walls_json(assets_dir);
    record_bytes("graph/walls.json", &walls_json_bytes)?;

    // 5. Emit editable stick-frame Wire & Box records (`graph/wiring.json`)
    let (wiring_json_bytes, wires_count) = load_or_synthesize_wiring_json(assets_dir, &scene);
    record_bytes("graph/wiring.json", &wiring_json_bytes)?;

    // 6. Emit Placeable Electrical & Low-Voltage Component Catalog (`models/catalog/*.glb` + `graph/catalog.json`)
    let catalog_items = emit_placeable_catalog(assets_dir, &mut record_bytes)?;
    let catalog_count = catalog_items.len();
    let catalog_bytes = serde_json::to_vec_pretty(&json!({
        "schema_version": "1.0.0",
        "forward_axis": "-Y",
        "coordinate_frame": "gltf_y_up_meters_origin_centered",
        "items": catalog_items,
    }))
    .map_err(|e| e.to_string())?;
    record_bytes("graph/catalog.json", &catalog_bytes)?;

    // 7. Emit Physical Materials, RF Attenuation & Photometric Lighting Catalog (`graph/materials.json`)
    let (materials_json_bytes, materials_count) = load_or_synthesize_materials_json(assets_dir, &scene);
    record_bytes("graph/materials.json", &materials_json_bytes)?;

    // 8. Emit Seasonal Events, Santa Tracker Flight Paths & Animated Clip Choreography (`graph/events.json`)
    let (events_json_bytes, events_count) = load_or_synthesize_events_json(assets_dir, &scene);
    record_bytes("graph/events.json", &events_json_bytes)?;

    // 9. Optional post-export gltfpack -cc compression (EXT_meshopt_compression + quantization +
    //    static mesh merging by material while preserving dynamic runtime node/mesh names &
    //    KHR_materials_emissive_strength) BEFORE writing release_manifest.json and checksums.sha256.
    let compression = if options.compress_glbs {
        optimize_exported_glbs_with_gltfpack(out_bundle_dir, &mut artifacts)
    } else {
        None
    };

    artifacts.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));

    let release_id = format!(
        "stwin_{}_{}",
        chrono::Utc::now().format("%Y%m%dT%H%M%SZ"),
        &uuid::Uuid::new_v4().to_string()[..6]
    );
    let manifest = StwinReleaseManifest {
        format: "sentinel-twin-runtime-bundle".to_string(),
        schema_version: "1.2.0".to_string(),
        release_id,
        exported_at_utc: now_utc(),
        coordinate_frame: "gltf_y_up_meters_from_canonical_building_z_up".to_string(),
        room_count: scene.rooms.len(),
        equipment_count: scene.equipment.len(),
        connection_count: scene.connections.len(),
        walls_count,
        wires_count,
        catalog_count,
        materials_count,
        events_count,
        compression,
        artifacts: artifacts.clone(),
    };

    let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    std::fs::write(out_bundle_dir.join("release_manifest.json"), &manifest_bytes)
        .map_err(|e| format!("write release_manifest.json: {e}"))?;

    let mut all_checksums = artifacts;
    all_checksums.push(StwinArtifactEntry {
        relative_path: "release_manifest.json".to_string(),
        sha256: sha256_hex(&manifest_bytes),
        size_bytes: manifest_bytes.len(),
    });
    all_checksums.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));

    let checksum_text = all_checksums
        .iter()
        .map(|a| format!("{}  {}", a.sha256, a.relative_path))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    std::fs::write(out_bundle_dir.join("checksums.sha256"), checksum_text)
        .map_err(|e| format!("write checksums.sha256: {e}"))?;

    Ok(manifest)
}

/// Returns true if a glTF node/mesh name must be preserved verbatim for Sentinel Core / Studio
/// runtime animations, seasonal shaders, glass tinting, or terrain hit-testing.
pub fn should_preserve_gltf_name(name: &str) -> bool {
    let lc = name.to_ascii_lowercase();
    lc.contains("windowglass")
        || lc.contains("doorglass")
        || lc.contains("sidelightglass")
        || lc == "siteterrain"
        || lc == "site_lawn"
        || lc.starts_with("treefoliage")
        || lc.starts_with("treeneedles")
        || lc.starts_with("treetrunk")
        || lc.starts_with("lightbulb")
        || lc.starts_with("holidaylights")
        || lc.starts_with("bistrolights")
        || lc.starts_with("entry_downlight")
        || lc.starts_with("ext_sconce_glow")
}

/// Parses the JSON chunk of a GLB binary (`magic == b"glTF"`).
fn parse_glb_json_chunk(raw: &[u8]) -> Option<(serde_json::Value, usize, &[u8])> {
    if raw.len() < 20 || &raw[0..4] != b"glTF" {
        return None;
    }
    let json_len = u32::from_le_bytes([raw[12], raw[13], raw[14], raw[15]]) as usize;
    let json_type = u32::from_le_bytes([raw[16], raw[17], raw[18], raw[19]]);
    if json_type != 0x4E4F_534A || raw.len() < 20 + json_len {
        return None;
    }
    let json_val: serde_json::Value = serde_json::from_slice(&raw[20..20 + json_len]).ok()?;
    let rest = &raw[20 + json_len..];
    Some((json_val, json_len, rest))
}

fn glb_has_emissive_strength(raw: &[u8]) -> bool {
    let Some((json_val, _, _)) = parse_glb_json_chunk(raw) else {
        return false;
    };
    json_val
        .get("materials")
        .and_then(|m| m.as_array())
        .map(|mats| {
            mats.iter().any(|mat| {
                mat.get("extensions")
                    .and_then(|e| e.get("KHR_materials_emissive_strength"))
                    .is_some()
            })
        })
        .unwrap_or(false)
}

/// Strips `name` from static non-preserved nodes & meshes in a GLB JSON chunk so that
/// `gltfpack -cc -ke -ce ext -kn` merges all static sub-meshes by material while keeping
/// `WindowGlass*`, `SiteTerrain`, `TreeFoliage_*`, `TreeNeedles_*`, `TreeTrunk`, and `LightBulbs_*`
/// intact with their exact runtime names.
pub fn prepare_glb_for_selective_merge(raw: &[u8]) -> Vec<u8> {
    let Some((mut json_val, _, rest)) = parse_glb_json_chunk(raw) else {
        return raw.to_vec();
    };
    let mut changed = false;
    for section in ["nodes", "meshes"] {
        if let Some(arr) = json_val.get_mut(section).and_then(|v| v.as_array_mut()) {
            for entry in arr.iter_mut() {
                if let Some(obj) = entry.as_object_mut() {
                    let keep = obj
                        .get("name")
                        .and_then(|n| n.as_str())
                        .map(should_preserve_gltf_name)
                        .unwrap_or(false);
                    if !keep && obj.remove("name").is_some() {
                        changed = true;
                    }
                }
            }
        }
    }
    if !changed {
        return raw.to_vec();
    }
    let Ok(mut new_json) = serde_json::to_vec(&json_val) else {
        return raw.to_vec();
    };
    while new_json.len() % 4 != 0 {
        new_json.push(b' ');
    }
    let total_len = 12 + 8 + new_json.len() + rest.len();
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(&raw[0..8]); // magic + version
    out.extend_from_slice(&(total_len as u32).to_le_bytes());
    out.extend_from_slice(&(new_json.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&new_json);
    out.extend_from_slice(rest);
    out
}

fn find_gltfpack_binary() -> Option<(String, String)> {
    let mut candidates: Vec<String> = Vec::new();
    if let Ok(env_bin) = std::env::var("SENTINEL_GLTFPACK_BIN") {
        let trimmed = env_bin.trim();
        if !trimmed.is_empty() {
            candidates.push(trimmed.to_string());
        }
    }
    candidates.push("gltfpack".to_string());
    candidates.push("/opt/homebrew/bin/gltfpack".to_string());
    candidates.push("/usr/local/bin/gltfpack".to_string());

    for cand in candidates {
        if let Ok(out) = std::process::Command::new(&cand).arg("-v").output() {
            if out.status.success() {
                let ver = String::from_utf8_lossy(&out.stdout).trim().to_string();
                return Some((cand, if ver.is_empty() { "gltfpack".to_string() } else { ver }));
            }
        }
    }
    None
}

fn optimize_exported_glbs_with_gltfpack(
    out_bundle_dir: &Path,
    artifacts: &mut [StwinArtifactEntry],
) -> Option<StwinCompressionStats> {
    let (gltfpack_bin, tool_ver) = find_gltfpack_binary()?;
    let glb_indices: Vec<usize> = artifacts
        .iter()
        .enumerate()
        .filter(|(_, a)| a.relative_path.ends_with(".glb"))
        .map(|(idx, _)| idx)
        .collect();
    if glb_indices.is_empty() {
        return None;
    }

    let tmp_root = std::env::temp_dir().join(format!(
        "sentinel_gltfpack_{}",
        &uuid::Uuid::new_v4().to_string()[..8]
    ));
    if std::fs::create_dir_all(&tmp_root).is_err() {
        return None;
    }

    let worker_count = std::thread::available_parallelism()
        .map(|n| n.get().clamp(1, 8))
        .unwrap_or(4)
        .min(glb_indices.len());
    let chunk_size = (glb_indices.len() + worker_count - 1) / worker_count;

    struct GlbJobResult {
        idx: usize,
        orig_len: usize,
        new_bytes: Option<Vec<u8>>,
    }

    let job_specs: Vec<(usize, std::path::PathBuf)> = glb_indices
        .iter()
        .map(|&idx| (idx, out_bundle_dir.join(&artifacts[idx].relative_path)))
        .collect();

    let mut all_results: Vec<GlbJobResult> = Vec::with_capacity(job_specs.len());
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for (wi, chunk) in job_specs.chunks(chunk_size).enumerate() {
            let bin = gltfpack_bin.as_str();
            let tmp_dir = tmp_root.as_path();
            handles.push(scope.spawn(move || {
                let mut local = Vec::with_capacity(chunk.len());
                for (ji, (idx, path)) in chunk.iter().enumerate() {
                    let Ok(orig) = std::fs::read(path) else {
                        continue;
                    };
                    let orig_len = orig.len();
                    let had_emissive = glb_has_emissive_strength(&orig);
                    let prepared = prepare_glb_for_selective_merge(&orig);
                    let tmp_in = tmp_dir.join(format!("in_{wi}_{ji}.glb"));
                    let tmp_out = tmp_dir.join(format!("out_{wi}_{ji}.glb"));
                    if std::fs::write(&tmp_in, &prepared).is_err() {
                        local.push(GlbJobResult { idx: *idx, orig_len, new_bytes: None });
                        continue;
                    }
                    let status = std::process::Command::new(bin)
                        .args(["-cc", "-ke", "-ce", "ext", "-kn", "-i"])
                        .arg(&tmp_in)
                        .arg("-o")
                        .arg(&tmp_out)
                        .output();
                    let _ = std::fs::remove_file(&tmp_in);
                    let accepted = match status {
                        Ok(out) if out.status.success() => std::fs::read(&tmp_out)
                            .ok()
                            .filter(|b| {
                                b.len() >= 20
                                    && &b[0..4] == b"glTF"
                                    && b.len() < orig_len
                                    && (!had_emissive || glb_has_emissive_strength(b))
                            }),
                        _ => None,
                    };
                    let _ = std::fs::remove_file(&tmp_out);
                    local.push(GlbJobResult {
                        idx: *idx,
                        orig_len,
                        new_bytes: accepted,
                    });
                }
                local
            }));
        }
        for h in handles {
            if let Ok(mut res) = h.join() {
                all_results.append(&mut res);
            }
        }
    });

    let _ = std::fs::remove_dir_all(&tmp_root);

    let mut bytes_before = 0usize;
    let mut bytes_after = 0usize;
    let mut glbs_compressed = 0usize;
    let mut glbs_skipped = 0usize;

    for r in all_results {
        bytes_before += r.orig_len;
        if let Some(compressed) = r.new_bytes {
            let dest = out_bundle_dir.join(&artifacts[r.idx].relative_path);
            if std::fs::write(&dest, &compressed).is_ok() {
                bytes_after += compressed.len();
                artifacts[r.idx].sha256 = sha256_hex(&compressed);
                artifacts[r.idx].size_bytes = compressed.len();
                glbs_compressed += 1;
            } else {
                bytes_after += r.orig_len;
                glbs_skipped += 1;
            }
        } else {
            bytes_after += r.orig_len;
            glbs_skipped += 1;
        }
    }

    let saved_pct = if bytes_before > 0 {
        ((1.0 - (bytes_after as f64 / bytes_before as f64)) * 1000.0).round() / 10.0
    } else {
        0.0
    };

    Some(StwinCompressionStats {
        codec: "EXT_meshopt_compression".to_string(),
        tool: tool_ver,
        glbs_total: glb_indices.len(),
        glbs_compressed,
        glbs_skipped,
        bytes_before,
        bytes_after,
        saved_pct,
    })
}

/// Uploads an exported `.stwin` bundle directly to a Sentinel Core server over LAN/HTTPS with SHA-256 verification.
pub async fn push_stwin_bundle(
    bundle_dir: &Path,
    sentinel_base_url: &str,
    bearer_token: Option<&str>,
) -> Result<usize, String> {
    push_stwin_bundle_with_progress(bundle_dir, sentinel_base_url, bearer_token, |_, _, _| {}).await
}

/// Uploads an exported `.stwin` bundle while streaming `(completed, total, relative_path)` progress updates.
pub async fn push_stwin_bundle_with_progress<F>(
    bundle_dir: &Path,
    sentinel_base_url: &str,
    bearer_token: Option<&str>,
    mut on_progress: F,
) -> Result<usize, String>
where
    F: FnMut(usize, usize, &str),
{
    let manifest_text = std::fs::read_to_string(bundle_dir.join("release_manifest.json"))
        .map_err(|e| format!("read release_manifest.json: {e}"))?;
    let manifest: StwinReleaseManifest =
        serde_json::from_str(&manifest_text).map_err(|e| format!("parse manifest: {e}"))?;

    let client = reqwest::Client::builder()
        .user_agent("SentinelStudio/1.0")
        .build()
        .map_err(|e| format!("http client: {e}"))?;
    let base = sentinel_base_url.trim().trim_end_matches('/');

    let mut files: Vec<(String, String)> = manifest
        .artifacts
        .iter()
        .map(|a| (a.relative_path.clone(), a.sha256.clone()))
        .collect();
    files.push((
        "release_manifest.json".to_string(),
        sha256_hex(manifest_text.as_bytes()),
    ));
    let total = files.len();
    let mut uploaded = 0usize;

    for (rel, sha) in files {
        on_progress(uploaded, total, &rel);
        let bytes = std::fs::read(bundle_dir.join(&rel))
            .map_err(|e| format!("read {rel}: {e}"))?;
        let url = format!(
            "{base}/api/v1/twin/releases/{}/files?path={}&sha256={}",
            manifest.release_id, rel, sha
        );
        let mut req = client
            .put(&url)
            .header("Content-Type", "application/octet-stream")
            .body(bytes);
        if let Some(tok) = bearer_token {
            if !tok.trim().is_empty() {
                req = req.bearer_auth(tok.trim());
            }
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("upload {rel} failed: {e}"))?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            let snippet: String = body.chars().take(140).collect();
            return Err(format!("HTTP {} on {rel}: {}", status.as_u16(), snippet.trim()));
        }
        uploaded += 1;
        on_progress(uploaded, total, &rel);
    }
    Ok(uploaded)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SentinelConnectionCheck {
    pub ok: bool,
    pub latency_ms: u64,
    pub version: Option<String>,
    pub twin_ready: bool,
    pub summary: String,
}

/// Pings a Sentinel Core endpoint's `/api/v1/health` (and checks `.stwin` twin availability).
pub async fn test_sentinel_connection(
    sentinel_base_url: &str,
    bearer_token: Option<&str>,
) -> SentinelConnectionCheck {
    let base = sentinel_base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return SentinelConnectionCheck {
            ok: false,
            latency_ms: 0,
            version: None,
            twin_ready: false,
            summary: "Enter a Sentinel Core URL first".to_string(),
        };
    }

    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(4))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return SentinelConnectionCheck {
                ok: false,
                latency_ms: 0,
                version: None,
                twin_ready: false,
                summary: format!("HTTP client error: {e}"),
            }
        }
    };

    let t0 = std::time::Instant::now();
    let health_url = format!("{base}/api/v1/health");
    let mut req = client.get(&health_url);
    if let Some(tok) = bearer_token {
        if !tok.trim().is_empty() {
            req = req.bearer_auth(tok.trim());
        }
    }

    match req.send().await {
        Ok(resp) => {
            let latency_ms = t0.elapsed().as_millis() as u64;
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return SentinelConnectionCheck {
                    ok: false,
                    latency_ms,
                    version: None,
                    twin_ready: false,
                    summary: format!("HTTP {} from {health_url} ({latency_ms} ms)", status.as_u16()),
                };
            }
            let version = serde_json::from_str::<serde_json::Value>(&text)
                .ok()
                .and_then(|v| v.get("version").and_then(|s| s.as_str()).map(|s| s.to_string()));

            // Quick probe for Twin ingest support
            let twin_url = format!("{base}/api/v1/twin/health");
            let mut twin_req = client.get(&twin_url);
            if let Some(tok) = bearer_token {
                if !tok.trim().is_empty() {
                    twin_req = twin_req.bearer_auth(tok.trim());
                }
            }
            let twin_ready = twin_req
                .send()
                .await
                .map(|r| r.status().is_success() || r.status().as_u16() == 401)
                .unwrap_or(false);

            let ver_label = version
                .as_deref()
                .map(|v| format!("Sentinel v{v}"))
                .unwrap_or_else(|| "Sentinel Core".to_string());
            let twin_note = if twin_ready {
                "Twin ingest ready"
            } else {
                "Health OK · twin push endpoint not mounted yet"
            };
            SentinelConnectionCheck {
                ok: true,
                latency_ms,
                version,
                twin_ready,
                summary: format!("{ver_label} online ({latency_ms} ms) · {twin_note}"),
            }
        }
        Err(e) => {
            let latency_ms = t0.elapsed().as_millis() as u64;
            let msg = if e.is_timeout() {
                format!("Connection timed out after {latency_ms} ms")
            } else if e.is_connect() {
                format!("Could not connect to {base}")
            } else {
                format!("Request failed: {e}")
            };
            SentinelConnectionCheck {
                ok: false,
                latency_ms,
                version: None,
                twin_ready: false,
                summary: msg,
            }
        }
    }
}

/// Loads `specs/walls.json` (or `blender_build/walls.json`) if present; otherwise synthesizes
/// structured wall + 16" OC stud-grid JSON directly from any `specs/*_spec.json` (`ParametricHouseSpec`)
/// so Sentinel Core's 2D Wall Elevation Grid works automatically for EVERY house.
fn load_or_synthesize_walls_json(assets_dir: &Path) -> (Vec<u8>, usize) {
    for cand in [
        assets_dir.join("specs/walls.json"),
        assets_dir.join("blender_build/walls.json"),
    ] {
        if let Ok(bytes) = std::fs::read(&cand) {
            if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                let count = val
                    .get("walls")
                    .and_then(|w| w.as_array())
                    .map(|a| a.len())
                    .unwrap_or(0);
                return (bytes, count);
            }
        }
    }

    // Fallback: synthesize from any ParametricHouseSpec in specs/*_spec.json
    let oc16 = 0.4064_f64;
    let mut walls_out: Vec<serde_json::Value> = Vec::new();
    let specs_dir = assets_dir.join("specs");
    if let Ok(rd) = std::fs::read_dir(&specs_dir) {
        let mut files: Vec<std::path::PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|s| s.to_str())
                    .map(|n| n.ends_with("_spec.json"))
                    .unwrap_or(false)
            })
            .collect();
        files.sort();
        for f in files {
            if let Ok(txt) = std::fs::read_to_string(&f) {
                if let Ok(spec) = serde_json::from_str::<ParametricHouseSpec>(&txt) {
                    for (wi, w) in spec.walls.iter().enumerate() {
                        let dx = w.x1 - w.x0;
                        let dy = w.y1 - w.y0;
                        let len = (dx * dx + dy * dy).sqrt().max(0.01);
                        let nx = -dy / len;
                        let ny = dx / len;
                        let mut studs = vec![0.02];
                        let mut s = oc16;
                        while s < len - 0.04 {
                            studs.push((s * 1000.0).round() / 1000.0);
                            s += oc16;
                        }
                        studs.push(((len - 0.02) * 1000.0).round() / 1000.0);
                        let openings: Vec<serde_json::Value> = w
                            .openings
                            .iter()
                            .map(|op| {
                                let is_win = op.kind == "window";
                                let mat_id = if is_win {
                                    "opening_window_low_e_double"
                                } else if w.is_exterior {
                                    "opening_door_exterior_solid"
                                } else {
                                    "opening_door_interior_hollow"
                                };
                                let rf = if is_win {
                                    json!({"2.4ghz": 4.5, "5ghz": 7.5, "6ghz": 9.5})
                                } else if w.is_exterior {
                                    json!({"2.4ghz": 4.0, "5ghz": 5.8, "6ghz": 7.2})
                                } else {
                                    json!({"2.4ghz": 1.8, "5ghz": 2.5, "6ghz": 3.0})
                                };
                                json!({
                                    "kind": op.kind,
                                    "s0_m": op.offset_m,
                                    "s1_m": op.offset_m + op.width_m,
                                    "sill_z": op.sill_z,
                                    "head_z": op.sill_z + op.height_m,
                                    "material_id": mat_id,
                                    "rf_attenuation_db": rf,
                                    "visible_light_transmittance": if is_win { 0.71 } else { 0.0 },
                                })
                            })
                            .collect();
                        let wall_mat_id = if w.is_exterior {
                            "wall_exterior_wood_siding_2x6"
                        } else {
                            "wall_interior_drywall_2x4"
                        };
                        let wall_rf = if w.is_exterior {
                            json!({"2.4ghz": 6.0, "5ghz": 8.5, "6ghz": 10.5})
                        } else {
                            json!({"2.4ghz": 3.0, "5ghz": 4.2, "6ghz": 5.0})
                        };
                        walls_out.push(json!({
                            "wall_id": format!("wl_{}_{:02}", spec.floor_id, wi + 1),
                            "floor_id": spec.floor_id,
                            "name": format!("{} Wall #{}", spec.name, wi + 1),
                            "label": format!("{} Wall #{}", spec.name, wi + 1),
                            "room_ids": [],
                            "p0": [w.x0, w.y0],
                            "p1": [w.x1, w.y1],
                            "length_m": (len * 1000.0).round() / 1000.0,
                            "z_bottom": spec.elevation_z,
                            "height_m": w.height,
                            "thickness_m": w.thickness,
                            "is_exterior": w.is_exterior,
                            "material_id": wall_mat_id,
                            "surface_material_pos": "finish_drywall_warm_white",
                            "surface_material_neg": if w.is_exterior { "wall_exterior_wood_siding_2x6" } else { "finish_drywall_warm_white" },
                            "rf_attenuation_db": wall_rf,
                            "normal": [nx, ny],
                            "stud_spacing_m": oc16,
                            "stud_offsets_m": studs,
                            "openings": openings,
                        }));
                    }
                }
            }
        }
    }

    let count = walls_out.len();
    let payload = json!({
        "schema_version": "1.0.0",
        "coordinate_frame": "canonical_building_z_up_meters",
        "stud_spacing_m": oc16,
        "walls": walls_out,
    });
    (
        serde_json::to_vec_pretty(&payload).unwrap_or_else(|_| b"{}".to_vec()),
        count,
    )
}

/// Loads `specs/wiring.json` (or `blender_build/wiring.json`) if present; otherwise synthesizes
/// editable electrical & low-voltage wire runs directly from `scene.connections`.
fn load_or_synthesize_wiring_json(assets_dir: &Path, scene: &TwinSceneResponse) -> (Vec<u8>, usize) {
    for cand in [
        assets_dir.join("specs/wiring.json"),
        assets_dir.join("blender_build/wiring.json"),
    ] {
        if let Ok(bytes) = std::fs::read(&cand) {
            if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                let count = val
                    .get("wires")
                    .and_then(|w| w.as_array())
                    .map(|a| a.len())
                    .unwrap_or(0);
                return (bytes, count);
            }
        }
    }

    let mut wires: Vec<serde_json::Value> = Vec::new();
    for c in &scene.connections {
        if c.domain != "electrical" && c.domain != "networking" {
            continue;
        }
        let cable_type = c
            .cable_type
            .clone()
            .unwrap_or_else(|| if c.domain == "networking" { "cat6a_blue".into() } else { "14/2_white".into() });
        let color_hex = match cable_type.as_str() {
            "6/3_black" => "#242629",
            "10/2_orange" => "#F0610F",
            "10/3_pink" => "#E63D5C",
            "12/2_yellow" => "#F0C71A",
            "cat6a_blue" => "#1A70E0",
            _ => "#EDEDEA",
        };
        let gauge_awg: Option<u32> = match cable_type.as_str() {
            "6/3_black" => Some(6),
            "10/2_orange" | "10/3_pink" => Some(10),
            "12/2_yellow" => Some(12),
            "14/2_white" => Some(14),
            _ => None,
        };
        wires.push(json!({
            "wire_id": format!("wr_{}", c.edge_id),
            "edge_id": c.edge_id,
            "label": c.label.clone().unwrap_or_else(|| format!("{} -> {}", c.source_label, c.target_label)),
            "domain": c.domain,
            "panel_asset_id": c.source_asset_id,
            "target_asset_id": c.target_asset_id,
            "breaker_slot": c.breaker_slot,
            "cable_type": cable_type,
            "gauge_awg": gauge_awg,
            "color_hex": color_hex,
            "amperage": c.amperage,
            "verification_status": if c.verification_tier == "measured" { "verified" } else { "estimated" },
            "points_bldg_z_up": c.points_bldg_z_up,
        }));
    }
    let count = wires.len();
    let payload = json!({
        "schema_version": "1.0.0",
        "coordinate_frame": "canonical_building_z_up_meters",
        "reference_mesh_room_id": "rm_framing_wiring",
        "mep_static_room_id": "rm_framing_mep",
        "wires": wires,
        "boxes": [],
    });
    (
        serde_json::to_vec_pretty(&payload).unwrap_or_else(|_| b"{}".to_vec()),
        count,
    )
}

/// Emits reusable placeable electrical & low-voltage GLB prefabs into `models/catalog/*.glb`
/// and returns the catalog manifest array for `graph/catalog.json`.
fn emit_placeable_catalog<F>(
    assets_dir: &Path,
    record_bytes: &mut F,
) -> Result<Vec<serde_json::Value>, String>
where
    F: FnMut(&str, &[u8]) -> Result<(), String>,
{
    struct CatalogDef {
        id: &'static str,
        kind: &'static str,
        name: &'static str,
        category: &'static str,
        equipment_class: &'static str,
        domain: &'static str,
        file: &'static str,
        size_m: [f32; 3],
        default_height_m: f64,
        default_amps: Option<u32>,
        wall_offset_m: f64,
        gangs: u8,
    }
    const DEFS: &[CatalogDef] = &[
        CatalogDef { id: "outlet_15a",  kind: "outlet_15a",  name: "15A Duplex Outlet",         category: "receptacle", equipment_class: "electrical_outlet", domain: "electrical", file: "outlet_15a.glb",  size_m: [0.075, 0.014, 0.118], default_height_m: 0.44, default_amps: Some(15), wall_offset_m: 0.0, gangs: 1 },
        CatalogDef { id: "outlet_20a",  kind: "outlet_20a",  name: "20A T-Slot Duplex Outlet",  category: "receptacle", equipment_class: "electrical_outlet", domain: "electrical", file: "outlet_20a.glb",  size_m: [0.075, 0.014, 0.118], default_height_m: 0.44, default_amps: Some(20), wall_offset_m: 0.0, gangs: 1 },
        CatalogDef { id: "gfci",        kind: "gfci",        name: "20A GFCI Outlet",           category: "receptacle", equipment_class: "electrical_outlet", domain: "electrical", file: "gfci.glb",        size_m: [0.075, 0.016, 0.118], default_height_m: 1.12, default_amps: Some(20), wall_offset_m: 0.0, gangs: 1 },
        CatalogDef { id: "usb_outlet",  kind: "usb_outlet",  name: "15A USB-C Duplex Outlet",   category: "receptacle", equipment_class: "electrical_outlet", domain: "electrical", file: "usb_outlet.glb",  size_m: [0.075, 0.015, 0.118], default_height_m: 0.44, default_amps: Some(15), wall_offset_m: 0.0, gangs: 1 },
        CatalogDef { id: "outlet_240v", kind: "outlet_240v", name: "240V 30A/50A Receptacle",   category: "receptacle", equipment_class: "electrical_outlet", domain: "electrical", file: "outlet_240v.glb", size_m: [0.118, 0.030, 0.118], default_height_m: 0.40, default_amps: Some(50), wall_offset_m: 0.0, gangs: 2 },
        CatalogDef { id: "switch_1g",   kind: "switch_1g",   name: "1-Gang Decora Switch",      category: "switch",     equipment_class: "electrical_outlet", domain: "electrical", file: "switch_1g.glb",   size_m: [0.075, 0.016, 0.118], default_height_m: 1.22, default_amps: Some(15), wall_offset_m: 0.0, gangs: 1 },
        CatalogDef { id: "switch_2g",   kind: "switch_2g",   name: "2-Gang Decora Switch Bank", category: "switch",     equipment_class: "electrical_outlet", domain: "electrical", file: "switch_2g.glb",   size_m: [0.120, 0.016, 0.118], default_height_m: 1.22, default_amps: Some(15), wall_offset_m: 0.0, gangs: 2 },
        CatalogDef { id: "switch_3g",   kind: "switch_3g",   name: "3-Gang Decora Switch Bank", category: "switch",     equipment_class: "electrical_outlet", domain: "electrical", file: "switch_3g.glb",   size_m: [0.165, 0.016, 0.118], default_height_m: 1.22, default_amps: Some(15), wall_offset_m: 0.0, gangs: 3 },
        CatalogDef { id: "dimmer",      kind: "dimmer",      name: "Smart Decora Dimmer",       category: "switch",     equipment_class: "electrical_outlet", domain: "electrical", file: "dimmer.glb",      size_m: [0.075, 0.018, 0.118], default_height_m: 1.22, default_amps: Some(15), wall_offset_m: 0.0, gangs: 1 },
        CatalogDef { id: "cat6a_jack",  kind: "cat6a_jack",  name: "Cat6A Ethernet Wall Jack",  category: "low_voltage",equipment_class: "electrical_outlet", domain: "networking", file: "cat6a_jack.glb",  size_m: [0.075, 0.014, 0.118], default_height_m: 0.44, default_amps: None,     wall_offset_m: 0.0, gangs: 1 },
        CatalogDef { id: "carlon_1g",   kind: "carlon_1g",   name: "Carlon 1-Gang Nail-On Box", category: "rough_in",   equipment_class: "electrical_outlet", domain: "electrical", file: "carlon_1g.glb",   size_m: [0.058, 0.082, 0.098], default_height_m: 0.44, default_amps: None,     wall_offset_m: -0.041, gangs: 1 },
        CatalogDef { id: "carlon_2g",   kind: "carlon_2g",   name: "Carlon 2-Gang Nail-On Box", category: "rough_in",   equipment_class: "electrical_outlet", domain: "electrical", file: "carlon_2g.glb",   size_m: [0.114, 0.082, 0.098], default_height_m: 1.22, default_amps: None,     wall_offset_m: -0.041, gangs: 2 },
        CatalogDef { id: "carlon_3g",   kind: "carlon_3g",   name: "Carlon 3-Gang Nail-On Box", category: "rough_in",   equipment_class: "electrical_outlet", domain: "electrical", file: "carlon_3g.glb",   size_m: [0.168, 0.082, 0.098], default_height_m: 1.22, default_amps: None,     wall_offset_m: -0.041, gangs: 3 },
    ];

    let mut out = Vec::with_capacity(DEFS.len());
    for def in DEFS {
        let rel = format!("models/catalog/{}", def.file);
        let bytes = [
            assets_dir.join(&rel),
            assets_dir.join("blender_build").join(&rel),
        ]
        .into_iter()
        .find_map(|p| std::fs::read(p).ok())
        .unwrap_or_else(|| {
            generate_procedural_equipment_glb(
                def.size_m,
                &EquipmentGlbMetadata {
                    physical_asset_id: format!("cat_{}", def.id),
                    spatial_element_id: format!("el_cat_{}", def.id),
                    equipment_class: def.equipment_class.to_string(),
                    domain: def.domain.to_string(),
                    name: def.name.to_string(),
                    service_route: format!("/twin/catalog/{}", def.id),
                    verification_tier: "documented".to_string(),
                },
            )
        });
        record_bytes(&rel, &bytes)?;
        out.push(json!({
            "catalog_id": def.id,
            "kind": def.kind,
            "label": def.name,
            "name": def.name,
            "category": def.category,
            "equipment_class": def.equipment_class,
            "domain": def.domain,
            "glb_relative_path": rel,
            "size_m": def.size_m,
            "default_height_m": def.default_height_m,
            "default_amps": def.default_amps,
            "forward_axis": "-Y",
            "wall_offset_m": def.wall_offset_m,
            "gangs": def.gangs,
            "mount_type": "wall",
        }));
    }

    // Also emit all 8 Pennsylvania Tree Species + 8 Sapling Variants (`models/catalog/tree_*.glb`)!
    for sp in TREE_SPECIES {
        for is_sap in [false, true] {
            let cid = if is_sap {
                format!("tree_{}_sapling", sp.id)
            } else {
                format!("tree_{}", sp.id)
            };
            let rel = format!("models/catalog/{cid}.glb");
            let sz = if is_sap { sp.sapling_size_m } else { sp.mature_size_m };
            let label = if is_sap {
                format!("{} Sapling", sp.display_name)
            } else {
                format!("{} (Mature)", sp.display_name)
            };
            let bytes = [
                assets_dir.join(&rel),
                assets_dir.join("blender_build").join(&rel),
            ]
            .into_iter()
            .find_map(|p| std::fs::read(p).ok())
            .unwrap_or_else(|| {
                generate_procedural_equipment_glb(
                    sz,
                    &EquipmentGlbMetadata {
                        physical_asset_id: format!("cat_{cid}"),
                        spatial_element_id: format!("el_cat_{cid}"),
                        equipment_class: "landscape_tree".to_string(),
                        domain: "environmental".to_string(),
                        name: label.clone(),
                        service_route: format!("/twin/catalog/{cid}"),
                        verification_tier: "documented".to_string(),
                    },
                )
            });
            record_bytes(&rel, &bytes)?;
            out.push(json!({
                "catalog_id": cid,
                "kind": cid,
                "label": label,
                "name": label,
                "category": "landscape_tree",
                "equipment_class": "landscape_tree",
                "domain": "environmental",
                "species_id": sp.id,
                "species": sp.scientific_name,
                "growth_stage": if is_sap { "sapling" } else { "mature" },
                "foliage_type": sp.foliage_type,
                "rig_target": "seasonal_foliage",
                "trunk_mesh": "TreeTrunk",
                "foliage_mesh_prefix": if sp.foliage_type == "evergreen" { "TreeNeedles" } else { "TreeFoliage" },
                "seasonal_states": crate::tree_catalog::build_tree_seasonal_states(sp),
                "glb_relative_path": rel,
                "size_m": sz,
                "mount_type": "exterior_pad",
                "removable": true,
            }));
        }
    }

    // Emit Seasonal Event Actor Prefabs (`santa_sleigh_team`, `halloween_ghost`, `firework_star`)
    let event_actors: &[(&str, &str, &str, [f64; 3], &str)] = &[
        (
            "santa_sleigh_team",
            "Santa's Sleigh & Reindeer Team",
            "winter_holiday",
            [1.9, 6.2, 1.8],
            "#FF2A2A",
        ),
        (
            "halloween_ghost",
            "Glowing Spectral Ghost",
            "autumn",
            [0.9, 0.9, 1.6],
            "#99F6FF",
        ),
        (
            "firework_star",
            "Luminous Firework Starburst",
            "summer",
            [3.2, 3.2, 3.2],
            "#FFD166",
        ),
    ];
    for (cid, label, season, sz, accent_hex) in event_actors {
        let rel = format!("models/catalog/{cid}.glb");
        let bytes = [
            assets_dir.join(&rel),
            assets_dir.join("blender_build").join(&rel),
        ]
        .into_iter()
        .find_map(|p| std::fs::read(p).ok())
        .unwrap_or_else(|| {
            generate_procedural_equipment_glb(
                [sz[0] as f32, sz[1] as f32, sz[2] as f32],
                &EquipmentGlbMetadata {
                    physical_asset_id: format!("cat_{cid}"),
                    spatial_element_id: format!("el_cat_{cid}"),
                    equipment_class: "seasonal_event_actor".to_string(),
                    domain: "seasonal".to_string(),
                    name: (*label).to_string(),
                    service_route: format!("/twin/catalog/{cid}"),
                    verification_tier: "documented".to_string(),
                },
            )
        });
        record_bytes(&rel, &bytes)?;
        out.push(json!({
            "catalog_id": cid,
            "kind": cid,
            "label": label,
            "name": label,
            "category": "seasonal_event_actor",
            "equipment_class": "seasonal_event_actor",
            "domain": "seasonal",
            "season": season,
            "accent_color_hex": accent_hex,
            "forward_axis": "+Y",
            "glb_relative_path": rel,
            "size_m": sz,
            "removable": false,
        }));
    }

    Ok(out)
}

/// Loads `specs/materials.json` (or `blender_build/materials.json`) if present and enriches it
/// with live `lighting_fixtures` and `rf_emitters` from `scene.equipment`; otherwise synthesizes
/// a complete physically-based RF attenuation + optical/lighting materials catalog for ANY house.
fn load_or_synthesize_materials_json(
    assets_dir: &Path,
    scene: &TwinSceneResponse,
) -> (Vec<u8>, usize) {
    // Extract live RF emitters (Wi-Fi APs) and Photometric Lighting Fixtures from `scene.equipment`
    let mut rf_emitters: Vec<serde_json::Value> = Vec::new();
    let mut lighting_fixtures: Vec<serde_json::Value> = Vec::new();

    for item in &scene.equipment {
        let cls = item.model.equipment_class.as_str();
        let name_lo = item.asset.name.to_lowercase();
        let specs: serde_json::Value =
            serde_json::from_str(&item.asset.specs_json).unwrap_or_else(|_| json!({}));
        let pos = [item.model.center_x, item.model.center_y, item.model.center_z];

        if cls == "wifi_ap" {
            let is_ceiling = item.model.mount_type == "ceiling";
            rf_emitters.push(json!({
                "asset_id": item.asset.id,
                "name": item.asset.name,
                "room_id": item.asset.room_id,
                "position_bldg_z_up": pos,
                "mount_type": item.model.mount_type,
                "manufacturer": item.asset.manufacturer,
                "model_number": item.asset.model_number,
                "radiation_pattern": if is_ceiling { "ceiling_omni_hemisphere" } else { "wall_directional_hemisphere" },
                "bands": {
                    "2.4ghz": { "tx_power_dbm": 20.0, "antenna_gain_dbi": 4.0, "channel_width_mhz": 20 },
                    "5ghz":   { "tx_power_dbm": 23.0, "antenna_gain_dbi": 6.0, "channel_width_mhz": 80 },
                    "6ghz":   { "tx_power_dbm": 21.0, "antenna_gain_dbi": 5.8, "channel_width_mhz": 160 }
                }
            }));
        }

        let is_light = cls == "light_fixture"
            || cls == "seasonal_light"
            || (cls == "seasonal_decor"
                && specs.get("rig_target").and_then(|v| v.as_str()) == Some("emissive_bulbs"))
            || cls == "ceiling_fan";
        if is_light {
            let (fixture_type, lumens, cct_k, beam_deg, dir, rgb) = if cls == "seasonal_light" {
                ("string_lights", 320, 2400, 360.0, [0.0, 0.0, -1.0], true)
            } else if cls == "seasonal_decor" {
                ("christmas_tree", 420, 2400, 360.0, [0.0, 0.0, 0.0], true)
            } else if cls == "ceiling_fan" {
                ("ceiling_fan_led", 1100, 3000, 130.0, [0.0, 0.0, -1.0], false)
            } else if name_lo.contains("pendant") {
                ("pendant", 1600, 2700, 120.0, [0.0, 0.0, -1.0], true)
            } else if name_lo.contains("vanity") {
                ("vanity_bar", 1800, 3000, 140.0, [0.0, 0.0, -0.35], true)
            } else if name_lo.contains("sconce") {
                ("exterior_sconce", 800, 2700, 160.0, [0.0, 0.0, -0.45], true)
            } else if name_lo.contains("signe") {
                ("gradient_floor_lamp", 1800, 2200, 160.0, [0.0, 1.0, 0.0], true)
            } else if name_lo.contains("floor lamp") {
                ("floor_lamp", 800, 2700, 260.0, [0.0, 0.0, 0.2], true)
            } else if name_lo.contains("shop") || name_lo.contains("garage") {
                ("shop_led_linear", 4800, 4000, 120.0, [0.0, 0.0, -1.0], false)
            } else if name_lo.contains("string") {
                ("string_lights", 650, 2400, 360.0, [0.0, 0.0, -1.0], true)
            } else {
                ("recessed_downlight", 1100, 2700, 105.0, [0.0, 0.0, -1.0], true)
            };

            let default_hex = specs
                .get("default_color_hex")
                .and_then(|v| v.as_str())
                .unwrap_or(if cct_k >= 3800 {
                    "#F4F8FF"
                } else if cct_k <= 2450 {
                    "#FFD29D"
                } else {
                    "#FFE6C4"
                });

            lighting_fixtures.push(json!({
                "asset_id": item.asset.id,
                "name": item.asset.name,
                "room_id": item.asset.room_id,
                "equipment_class": cls,
                "fixture_type": fixture_type,
                "position_bldg_z_up": pos,
                "direction_bldg_z_up": dir,
                "lumens": lumens,
                "cct_kelvin": cct_k,
                "cri": 90,
                "beam_angle_deg": beam_deg,
                "dimmable": true,
                "rgb_capable": rgb,
                "default_color_hex": default_hex,
                "smart_platform": specs.get("smart_platform").and_then(|v| v.as_str()),
                "rig_target": specs.get("rig_target").and_then(|v| v.as_str()),
                "bulb_mesh": specs.get("bulb_mesh").and_then(|v| v.as_str()),
                "bulb_material": specs.get("bulb_material").and_then(|v| v.as_str()),
                "is_seasonal": specs.get("seasonal").and_then(|v| v.as_bool()).unwrap_or(false),
                "season": specs.get("season").and_then(|v| v.as_str()),
            }));
        }
    }

    for cand in [
        assets_dir.join("specs/materials.json"),
        assets_dir.join("blender_build/materials.json"),
    ] {
        if let Ok(bytes) = std::fs::read(&cand) {
            if let Ok(mut val) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                if let Some(obj) = val.as_object_mut() {
                    obj.insert("rf_emitters".to_string(), json!(rf_emitters));
                    obj.insert("lighting_fixtures".to_string(), json!(lighting_fixtures));
                }
                let count = val
                    .get("materials")
                    .and_then(|m| m.as_object())
                    .map(|o| o.len())
                    .unwrap_or(0);
                let out_bytes = serde_json::to_vec_pretty(&val).unwrap_or(bytes);
                return (out_bytes, count);
            }
        }
    }

    // Fallback synthesis for any house created without a custom Blender materials.json
    let materials = default_physical_materials_map();
    let count = materials.as_object().map(|o| o.len()).unwrap_or(0);
    let room_surfaces: Vec<serde_json::Value> = scene
        .rooms
        .iter()
        .filter(|r| r.parent_id.as_deref() != Some("fl_site") && r.parent_id.as_deref() != Some("fl_framing"))
        .map(|r| {
            let nl = r.name.to_lowercase();
            let is_garage = nl.contains("garage") || nl.contains("service");
            let is_bath = nl.contains("bath") || nl.contains("powder");
            let floor_mat = if is_garage {
                "finish_floor_concrete"
            } else if is_bath {
                "finish_floor_carrara_hex"
            } else {
                "finish_floor_fresh_oak_lvp"
            };
            let floor_rf = if is_garage || r.bbox_min_z < 0.5 {
                "floor_concrete_slab"
            } else if is_bath {
                "floor_porcelain_tile"
            } else {
                "floor_wood_joist_lvp"
            };
            json!({
                "room_id": r.id,
                "room_name": r.name,
                "floor_id": r.parent_id,
                "wall_material_id": "finish_drywall_warm_white",
                "floor_material_id": floor_mat,
                "floor_rf_material_id": floor_rf,
                "ceiling_material_id": "ceiling_drywall_truss_insul",
                "average_lrv": if is_garage { 0.45 } else { 0.68 },
            })
        })
        .collect();

    let payload = json!({
        "schema_version": "1.0.0",
        "coordinate_frame": "canonical_building_z_up_meters",
        "rf_standard": "ITU-R P.2040 / NIST Residential 2.4/5/6 GHz",
        "materials": materials,
        "room_surfaces": room_surfaces,
        "horizontal_barriers": [],
        "rf_emitters": rf_emitters,
        "lighting_fixtures": lighting_fixtures,
    });
    (
        serde_json::to_vec_pretty(&payload).unwrap_or_else(|_| b"{}".to_vec()),
        count,
    )
}

fn default_physical_materials_map() -> serde_json::Value {
    json!({
        "wall_interior_drywall_2x4": {
            "name": "Interior 2x4 Wood Stud & 1/2\" Drywall",
            "category": "wall_assembly",
            "thickness_m": 0.114,
            "rf": { "attenuation_2_4ghz_db": 3.0, "attenuation_5ghz_db": 4.2, "attenuation_6ghz_db": 5.0, "reflection_loss_db": 10.5, "relative_permittivity": 2.94, "conductivity_s_m": 0.0116 },
            "optical": { "albedo_hex": "#ECEBE6", "reflectance_lrv": 0.82, "roughness": 0.86, "metallic": 0.0, "transmission": 0.0, "ior": 1.48 },
            "acoustic": { "stc": 34, "absorption_nrc": 0.05 }
        },
        "wall_interior_wet_plumbing": {
            "name": "Interior Wet Wall (Drywall, Plumbing, Tile/Mirror)",
            "category": "wall_assembly",
            "thickness_m": 0.140,
            "rf": { "attenuation_2_4ghz_db": 6.5, "attenuation_5ghz_db": 9.0, "attenuation_6ghz_db": 11.0, "reflection_loss_db": 7.5, "relative_permittivity": 5.2, "conductivity_s_m": 0.045 },
            "optical": { "albedo_hex": "#E2E4E1", "reflectance_lrv": 0.74, "roughness": 0.35, "metallic": 0.05, "transmission": 0.0, "ior": 1.52 },
            "acoustic": { "stc": 42, "absorption_nrc": 0.04 }
        },
        "wall_exterior_wood_siding_2x6": {
            "name": "Exterior 2x6 Stud, R-19, OSB & Lap Siding",
            "category": "wall_assembly",
            "thickness_m": 0.190,
            "rf": { "attenuation_2_4ghz_db": 6.0, "attenuation_5ghz_db": 8.5, "attenuation_6ghz_db": 10.5, "reflection_loss_db": 9.0, "relative_permittivity": 3.4, "conductivity_s_m": 0.018 },
            "optical": { "albedo_hex": "#7D8B7B", "reflectance_lrv": 0.26, "roughness": 0.72, "metallic": 0.0, "transmission": 0.0, "ior": 1.49 },
            "acoustic": { "stc": 45, "absorption_nrc": 0.08 }
        },
        "wall_foundation_poured_concrete": {
            "name": "8\"-10\" Reinforced Poured Concrete Foundation Wall",
            "category": "wall_assembly",
            "thickness_m": 0.254,
            "rf": { "attenuation_2_4ghz_db": 14.0, "attenuation_5ghz_db": 20.0, "attenuation_6ghz_db": 25.0, "reflection_loss_db": 5.5, "relative_permittivity": 5.31, "conductivity_s_m": 0.066 },
            "optical": { "albedo_hex": "#8E8D89", "reflectance_lrv": 0.28, "roughness": 0.82, "metallic": 0.0, "transmission": 0.0, "ior": 1.50 },
            "acoustic": { "stc": 54, "absorption_nrc": 0.02 }
        },
        "wall_garage_fire_rated": {
            "name": "Garage 5/8\" Type-X Fire-Rated Demising Wall",
            "category": "wall_assembly",
            "thickness_m": 0.135,
            "rf": { "attenuation_2_4ghz_db": 4.5, "attenuation_5ghz_db": 6.2, "attenuation_6ghz_db": 7.5, "reflection_loss_db": 9.5, "relative_permittivity": 3.1, "conductivity_s_m": 0.015 },
            "optical": { "albedo_hex": "#E6E4DF", "reflectance_lrv": 0.78, "roughness": 0.88, "metallic": 0.0, "transmission": 0.0, "ior": 1.48 },
            "acoustic": { "stc": 40, "absorption_nrc": 0.05 }
        },
        "floor_wood_joist_lvp": {
            "name": "2x10 Wood Joist Floor, 3/4\" OSB & LVP + Drywall Ceiling",
            "category": "floor_assembly",
            "thickness_m": 0.285,
            "rf": { "attenuation_2_4ghz_db": 7.5, "attenuation_5ghz_db": 11.0, "attenuation_6ghz_db": 13.5, "reflection_loss_db": 8.0, "relative_permittivity": 2.6, "conductivity_s_m": 0.014 },
            "optical": { "albedo_hex": "#B6936C", "reflectance_lrv": 0.37, "roughness": 0.42, "metallic": 0.0, "transmission": 0.0, "ior": 1.50 },
            "acoustic": { "stc": 44, "absorption_nrc": 0.06 }
        },
        "floor_concrete_slab": {
            "name": "4\" Poured Concrete Slab on Grade",
            "category": "floor_assembly",
            "thickness_m": 0.102,
            "rf": { "attenuation_2_4ghz_db": 15.0, "attenuation_5ghz_db": 22.0, "attenuation_6ghz_db": 28.0, "reflection_loss_db": 5.0, "relative_permittivity": 5.31, "conductivity_s_m": 0.066 },
            "optical": { "albedo_hex": "#8E8D89", "reflectance_lrv": 0.28, "roughness": 0.78, "metallic": 0.0, "transmission": 0.0, "ior": 1.50 },
            "acoustic": { "stc": 55, "absorption_nrc": 0.02 }
        },
        "floor_porcelain_tile": {
            "name": "Porcelain / Marble Tile over Cement Backer & Subfloor",
            "category": "floor_assembly",
            "thickness_m": 0.300,
            "rf": { "attenuation_2_4ghz_db": 9.0, "attenuation_5ghz_db": 13.0, "attenuation_6ghz_db": 16.0, "reflection_loss_db": 7.0, "relative_permittivity": 6.0, "conductivity_s_m": 0.03 },
            "optical": { "albedo_hex": "#E6E4DF", "reflectance_lrv": 0.72, "roughness": 0.25, "metallic": 0.0, "transmission": 0.0, "ior": 1.54 },
            "acoustic": { "stc": 46, "absorption_nrc": 0.02 }
        },
        "ceiling_drywall_truss_insul": {
            "name": "1/2\" Drywall Ceiling + R-38 Attic Insulation & Trusses",
            "category": "ceiling_assembly",
            "thickness_m": 0.320,
            "rf": { "attenuation_2_4ghz_db": 4.5, "attenuation_5ghz_db": 6.5, "attenuation_6ghz_db": 8.0, "reflection_loss_db": 10.0, "relative_permittivity": 2.2, "conductivity_s_m": 0.010 },
            "optical": { "albedo_hex": "#F7F6F2", "reflectance_lrv": 0.88, "roughness": 0.90, "metallic": 0.0, "transmission": 0.0, "ior": 1.48 },
            "acoustic": { "stc": 38, "absorption_nrc": 0.10 }
        },
        "opening_window_low_e_double": {
            "name": "Double-Pane Low-E Insulated Window Glass",
            "category": "opening",
            "thickness_m": 0.024,
            "rf": { "attenuation_2_4ghz_db": 4.5, "attenuation_5ghz_db": 7.5, "attenuation_6ghz_db": 9.5, "reflection_loss_db": 6.5, "relative_permittivity": 6.27, "conductivity_s_m": 0.0043 },
            "optical": { "albedo_hex": "#DDF0F6", "reflectance_lrv": 0.12, "roughness": 0.05, "metallic": 0.0, "transmission": 0.78, "visible_light_transmittance": 0.71, "shgc": 0.34, "ior": 1.52 },
            "acoustic": { "stc": 31, "absorption_nrc": 0.04 }
        },
        "opening_door_interior_hollow": {
            "name": "Interior Hollow-Core Painted Door",
            "category": "opening",
            "thickness_m": 0.035,
            "rf": { "attenuation_2_4ghz_db": 1.8, "attenuation_5ghz_db": 2.5, "attenuation_6ghz_db": 3.0, "reflection_loss_db": 13.0, "relative_permittivity": 1.99, "conductivity_s_m": 0.0047 },
            "optical": { "albedo_hex": "#F2F1EC", "reflectance_lrv": 0.85, "roughness": 0.45, "metallic": 0.0, "transmission": 0.0, "ior": 1.49 },
            "acoustic": { "stc": 22, "absorption_nrc": 0.08 }
        },
        "opening_door_exterior_solid": {
            "name": "Exterior Solid-Core Craftsman Entry Door",
            "category": "opening",
            "thickness_m": 0.045,
            "rf": { "attenuation_2_4ghz_db": 4.0, "attenuation_5ghz_db": 5.8, "attenuation_6ghz_db": 7.2, "reflection_loss_db": 10.0, "relative_permittivity": 2.4, "conductivity_s_m": 0.012 },
            "optical": { "albedo_hex": "#5C3D2E", "reflectance_lrv": 0.14, "roughness": 0.42, "metallic": 0.0, "transmission": 0.0, "ior": 1.50 },
            "acoustic": { "stc": 33, "absorption_nrc": 0.06 }
        },
        "opening_garage_door_insulated_steel": {
            "name": "Insulated Steel Carriage Overhead Garage Door",
            "category": "opening",
            "thickness_m": 0.050,
            "rf": { "attenuation_2_4ghz_db": 13.0, "attenuation_5ghz_db": 18.0, "attenuation_6ghz_db": 22.0, "reflection_loss_db": 2.5, "relative_permittivity": 1.0, "conductivity_s_m": 1000000.0 },
            "optical": { "albedo_hex": "#F1F0EB", "reflectance_lrv": 0.84, "roughness": 0.38, "metallic": 0.85, "transmission": 0.0, "ior": 1.50 },
            "acoustic": { "stc": 28, "absorption_nrc": 0.04 }
        },
        "structural_steel_beam": {
            "name": "W12x22 Structural Steel I-Beam & Columns",
            "category": "structural_metal",
            "thickness_m": 0.310,
            "rf": { "attenuation_2_4ghz_db": 18.0, "attenuation_5ghz_db": 24.0, "attenuation_6ghz_db": 28.0, "reflection_loss_db": 1.2, "relative_permittivity": 1.0, "conductivity_s_m": 6000000.0 },
            "optical": { "albedo_hex": "#4A4E54", "reflectance_lrv": 0.14, "roughness": 0.48, "metallic": 0.92, "transmission": 0.0, "ior": 2.50 },
            "acoustic": { "stc": 58, "absorption_nrc": 0.01 }
        },
        "mep_galvanized_duct": {
            "name": "Galvanized Sheet-Metal HVAC Ductwork",
            "category": "mep_metal",
            "thickness_m": 0.090,
            "rf": { "attenuation_2_4ghz_db": 16.0, "attenuation_5ghz_db": 22.0, "attenuation_6ghz_db": 26.0, "reflection_loss_db": 1.5, "relative_permittivity": 1.0, "conductivity_s_m": 5000000.0 },
            "optical": { "albedo_hex": "#BFC4C9", "reflectance_lrv": 0.62, "roughness": 0.30, "metallic": 0.90, "transmission": 0.0, "ior": 2.20 },
            "acoustic": { "stc": 30, "absorption_nrc": 0.02 }
        },
        "finish_drywall_warm_white": {
            "name": "Warm Alabaster Matte Drywall Paint",
            "category": "surface_finish",
            "thickness_m": 0.013,
            "rf": { "attenuation_2_4ghz_db": 0.5, "attenuation_5ghz_db": 0.7, "attenuation_6ghz_db": 0.9, "reflection_loss_db": 14.0, "relative_permittivity": 2.94, "conductivity_s_m": 0.0116 },
            "optical": { "albedo_hex": "#F2EFE9", "reflectance_lrv": 0.86, "roughness": 0.88, "metallic": 0.0, "transmission": 0.0, "ior": 1.48 },
            "acoustic": { "stc": 10, "absorption_nrc": 0.05 }
        },
        "finish_floor_fresh_oak_lvp": {
            "name": "Lifeproof Fresh Oak 22 MIL LVP",
            "category": "surface_finish",
            "thickness_m": 0.007,
            "rf": { "attenuation_2_4ghz_db": 0.6, "attenuation_5ghz_db": 0.8, "attenuation_6ghz_db": 1.0, "reflection_loss_db": 13.0, "relative_permittivity": 2.7, "conductivity_s_m": 0.008 },
            "optical": { "albedo_hex": "#B6936C", "reflectance_lrv": 0.37, "roughness": 0.42, "metallic": 0.0, "transmission": 0.0, "ior": 1.50 },
            "acoustic": { "stc": 12, "absorption_nrc": 0.05 }
        },
        "finish_floor_carrara_hex": {
            "name": "2\" Carrara Marble Hexagon Mosaic Tile",
            "category": "surface_finish",
            "thickness_m": 0.010,
            "rf": { "attenuation_2_4ghz_db": 1.2, "attenuation_5ghz_db": 1.8, "attenuation_6ghz_db": 2.2, "reflection_loss_db": 9.5, "relative_permittivity": 6.5, "conductivity_s_m": 0.02 },
            "optical": { "albedo_hex": "#E6E4DF", "reflectance_lrv": 0.78, "roughness": 0.24, "metallic": 0.0, "transmission": 0.0, "ior": 1.55 },
            "acoustic": { "stc": 15, "absorption_nrc": 0.02 }
        },
        "finish_floor_concrete": {
            "name": "Troweled Concrete Floor",
            "category": "surface_finish",
            "thickness_m": 0.020,
            "rf": { "attenuation_2_4ghz_db": 2.0, "attenuation_5ghz_db": 3.0, "attenuation_6ghz_db": 3.8, "reflection_loss_db": 8.0, "relative_permittivity": 5.31, "conductivity_s_m": 0.066 },
            "optical": { "albedo_hex": "#8E8D89", "reflectance_lrv": 0.28, "roughness": 0.78, "metallic": 0.0, "transmission": 0.0, "ior": 1.50 },
            "acoustic": { "stc": 20, "absorption_nrc": 0.02 }
        }
    })
}

/// Summary returned when pulling live web overlay edits (walls/wiring/assets) from Sentinel Core back into Studio.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SentinelPullReport {
    pub ok: bool,
    pub walls_present: bool,
    pub wires_count: usize,
    pub custom_wires_merged: usize,
    pub saved_overlay_path: String,
    pub summary: String,
}

/// Pulls live wall/wiring overlay state from Sentinel Core back into Studio's workspace so
/// edits made in the Sentinel web dashboard stay synchronized with Studio.
pub async fn pull_sentinel_core_edits(
    sentinel_base_url: &str,
    bearer_token: Option<&str>,
    assets_dir: &Path,
) -> Result<SentinelPullReport, String> {
    let base = sentinel_base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("Sentinel Core URL is empty".to_string());
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .user_agent("SentinelStudio/1.0")
        .build()
        .map_err(|e| format!("http client: {e}"))?;

    let mut req_wiring = client.get(format!("{base}/api/v1/twin/wiring"));
    let mut req_walls = client.get(format!("{base}/api/v1/twin/walls"));
    if let Some(tok) = bearer_token.map(str::trim).filter(|s| !s.is_empty()) {
        req_wiring = req_wiring.header("Authorization", format!("Bearer {tok}"));
        req_walls = req_walls.header("Authorization", format!("Bearer {tok}"));
    }

    let wiring_resp = req_wiring
        .send()
        .await
        .map_err(|e| format!("GET /api/v1/twin/wiring failed: {e}"))?;
    if !wiring_resp.status().is_success() {
        return Err(format!(
            "Sentinel Core /api/v1/twin/wiring returned HTTP {}",
            wiring_resp.status()
        ));
    }
    let wiring_json: serde_json::Value = wiring_resp
        .json()
        .await
        .map_err(|e| format!("parse wiring json: {e}"))?;

    let walls_present = match req_walls.send().await {
        Ok(r) if r.status().is_success() => r
            .json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|v| v.get("present").and_then(|b| b.as_bool()))
            .unwrap_or(true),
        _ => false,
    };

    let wires = wiring_json
        .get("wires")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let custom_wires_merged = wires
        .iter()
        .filter(|w| {
            w.get("verification_status")
                .and_then(|s| s.as_str())
                .map(|s| s == "measured" || s == "user_edited")
                .unwrap_or(false)
                || w.get("source")
                    .and_then(|s| s.as_str())
                    .map(|s| s.contains("overlay") || s.contains("core"))
                    .unwrap_or(false)
        })
        .count();

    let specs_dir = assets_dir.join("specs");
    std::fs::create_dir_all(&specs_dir).map_err(|e| format!("mkdir specs: {e}"))?;
    let overlay_path = specs_dir.join("core_edits_pull.json");
    let snapshot = json!({
        "pulled_at_utc": now_utc(),
        "source_url": base,
        "walls_present": walls_present,
        "wires_count": wires.len(),
        "wiring_payload": wiring_json,
    });
    std::fs::write(
        &overlay_path,
        serde_json::to_vec_pretty(&snapshot).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("write core_edits_pull.json: {e}"))?;

    let summary = format!(
        "Pulled from Sentinel Core: {} wire runs ({} user/overlay edits), walls={}",
        wires.len(),
        custom_wires_merged,
        if walls_present { "synced" } else { "n/a" }
    );
    Ok(SentinelPullReport {
        ok: true,
        walls_present,
        wires_count: wires.len(),
        custom_wires_merged,
        saved_overlay_path: overlay_path.to_string_lossy().to_string(),
        summary,
    })
}

/// Loads `specs/events.json` (or `blender_build/events.json`) if present, otherwise synthesizes
/// rich declarative 3D Seasonal Event choreography (Santa Tracker Roof Landing, Santa Yard Visit,
/// Halloween Haunt, Spring Fireflies, Summer Fireworks) scaled automatically to the house's exact roof & lawn!
fn load_or_synthesize_events_json(
    assets_dir: &Path,
    scene: &TwinSceneResponse,
) -> (Vec<u8>, usize) {
    for candidate in [
        assets_dir.join("specs/events.json"),
        assets_dir.join("blender_build/events.json"),
    ] {
        if let Ok(raw) = std::fs::read(&candidate) {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&raw) {
                if let Some(arr) = v.get("events").and_then(|e| e.as_array()) {
                    return (raw, arr.len());
                }
            }
        }
    }

    // Derive exact roof center, ridge height, and front lawn touchdown coordinates from scene rooms
    let mut hx_min = f64::MAX;
    let mut hx_max = f64::MIN;
    let mut hy_min = f64::MAX;
    let mut hy_max = f64::MIN;
    let mut hz_max = 6.2_f64;

    for r in &scene.rooms {
        if r.id == "rm_site_terrain" || r.id.starts_with("rm_framing") {
            continue;
        }
        if r.bbox_max_x > r.bbox_min_x && r.bbox_max_y > r.bbox_min_y {
            hx_min = hx_min.min(r.bbox_min_x);
            hx_max = hx_max.max(r.bbox_max_x);
            hy_min = hy_min.min(r.bbox_min_y);
            hy_max = hy_max.max(r.bbox_max_y);
            hz_max = hz_max.max(r.bbox_max_z);
        }
    }
    if hx_min > hx_max {
        hx_min = 0.0;
        hx_max = 26.8;
        hy_min = 0.0;
        hy_max = 10.6;
        hz_max = 7.4;
    }

    let roof_cx = ((hx_min + hx_max) * 0.5 * 100.0).round() / 100.0;
    let roof_cy = ((hy_min + hy_max) * 0.5 * 100.0).round() / 100.0;
    // Main roof ridge sits ~0.6m above upper ceiling bounds for a clean runner landing
    let roof_z = ((hz_max + 0.55) * 100.0).round() / 100.0;
    let lawn_x = ((roof_cx - 4.0) * 100.0).round() / 100.0;
    let lawn_y = ((hy_min - 9.2) * 100.0).round() / 100.0;
    let lawn_z = 2.65_f64;

    let tree_pos = scene
        .equipment
        .iter()
        .find(|e| e.asset.id.contains("xmas_tree") || e.asset.name.to_lowercase().contains("christmas tree"))
        .map(|e| [e.model.center_x, e.model.center_y, e.model.center_z])
        .unwrap_or([roof_cx, roof_cy, 3.8]);

    let events = vec![
        json!({
            "event_id": "evt_santa_roof_landing",
            "title": "Santa's Roof Landing",
            "subtitle": "Sleigh & Rudolph swoop over the pines, touch down on the roof ridge, deliver gifts, and blast off!",
            "season": "winter_holiday",
            "category": "santa_tracker",
            "duration_s": 18.0,
            "loopable": true,
            "night_recommended": true,
            "snowfall": true,
            "camera_preset": {
                "target_bldg_z_up": [roof_cx, roof_cy - 1.5, roof_z - 1.2],
                "yaw_deg": 32.0,
                "pitch_deg": 24.0,
                "dist_m": 32.0
            },
            "clip_export": {
                "recommended_fps": 30,
                "recommended_resolution": [1920, 1080],
                "aspect": "16:9",
                "title_card": "Santa Visited Our House!",
                "subtitle_card": "Caught on 3D Radar — Roof Touchdown"
            },
            "actors": [
                {
                    "actor_id": "santa_sleigh_primary",
                    "label": "Santa's Sleigh & Rudolph",
                    "catalog_id": "santa_sleigh_team",
                    "glb_relative_path": "models/catalog/santa_sleigh_team.glb",
                    "scale": 1.0,
                    "trail_color_hex": "#FFD76A",
                    "rudolph_nose_hex": "#FF1E1E",
                    "emissive_pulse": true,
                    "keyframes": [
                        { "t_s": 0.0,  "pos_bldg_z_up": [roof_cx + 34.0, roof_cy + 22.0, roof_z + 18.0], "yaw_deg": 215.0, "pitch_deg": -10.0, "roll_deg": -14.0, "action": "approach" },
                        { "t_s": 3.2,  "pos_bldg_z_up": [roof_cx + 16.0, roof_cy - 14.0, roof_z + 10.5], "yaw_deg": 255.0, "pitch_deg": -8.0,  "roll_deg": -22.0, "action": "bank" },
                        { "t_s": 6.0,  "pos_bldg_z_up": [roof_cx - 8.0,  roof_cy - 12.0, roof_z + 5.2],  "yaw_deg": 35.0,  "pitch_deg": -6.0,  "roll_deg": -16.0, "action": "final_approach" },
                        { "t_s": 8.0,  "pos_bldg_z_up": [roof_cx - 1.5,  roof_cy,        roof_z + 0.15], "yaw_deg": 90.0,  "pitch_deg": 4.0,   "roll_deg": 0.0,   "action": "touchdown" },
                        { "t_s": 11.8, "pos_bldg_z_up": [roof_cx + 0.8,  roof_cy,        roof_z + 0.12], "yaw_deg": 90.0,  "pitch_deg": 0.0,   "roll_deg": 0.0,   "action": "deliver_gifts" },
                        { "t_s": 13.6, "pos_bldg_z_up": [roof_cx + 11.0, roof_cy - 4.0,  roof_z + 4.8],  "yaw_deg": 110.0, "pitch_deg": 22.0,  "roll_deg": 8.0,   "action": "takeoff" },
                        { "t_s": 18.0, "pos_bldg_z_up": [roof_cx + 38.0, roof_cy - 26.0, roof_z + 24.0], "yaw_deg": 130.0, "pitch_deg": 28.0,  "roll_deg": 14.0,  "action": "depart" }
                    ]
                }
            ],
            "effects": [
                { "kind": "stardust_trail", "actor_id": "santa_sleigh_primary", "t_start_s": 0.0, "t_end_s": 18.0, "color_hex": "#FFE28A" },
                { "kind": "rudolph_nose_beacon", "actor_id": "santa_sleigh_primary", "t_start_s": 0.0, "t_end_s": 18.0, "color_hex": "#FF1E1E" },
                { "kind": "roof_sparkle", "pos_bldg_z_up": [roof_cx, roof_cy, roof_z + 0.4], "t_start_s": 7.8, "t_end_s": 12.6, "color_hex": "#FFF2B2" },
                { "kind": "tree_gifts_reveal", "pos_bldg_z_up": tree_pos, "t_start_s": 9.4, "t_end_s": 18.0, "color_hex": "#4ADE80" }
            ]
        }),
        json!({
            "event_id": "evt_santa_yard_landing",
            "title": "Santa's Front Yard Visit",
            "subtitle": "Sleigh glides over the treeline and lands gently on the front lawn!",
            "season": "winter_holiday",
            "category": "santa_tracker",
            "duration_s": 16.0,
            "loopable": true,
            "night_recommended": true,
            "snowfall": true,
            "camera_preset": {
                "target_bldg_z_up": [lawn_x + 2.0, lawn_y + 2.0, lawn_z + 1.5],
                "yaw_deg": 22.0,
                "pitch_deg": 20.0,
                "dist_m": 26.0
            },
            "clip_export": {
                "recommended_fps": 30,
                "recommended_resolution": [1920, 1080],
                "aspect": "16:9",
                "title_card": "Santa Landed in Our Front Yard!",
                "subtitle_card": "Live Yard Camera Playback"
            },
            "actors": [
                {
                    "actor_id": "santa_sleigh_yard",
                    "label": "Santa's Sleigh & Rudolph",
                    "catalog_id": "santa_sleigh_team",
                    "glb_relative_path": "models/catalog/santa_sleigh_team.glb",
                    "scale": 1.0,
                    "trail_color_hex": "#FFD76A",
                    "rudolph_nose_hex": "#FF1E1E",
                    "emissive_pulse": true,
                    "keyframes": [
                        { "t_s": 0.0,  "pos_bldg_z_up": [lawn_x - 28.0, lawn_y - 14.0, lawn_z + 14.0], "yaw_deg": 62.0,  "pitch_deg": -12.0, "roll_deg": 12.0,  "action": "approach" },
                        { "t_s": 4.2,  "pos_bldg_z_up": [lawn_x - 8.5,  lawn_y - 3.5,  lawn_z + 3.6],  "yaw_deg": 78.0,  "pitch_deg": -6.0,  "roll_deg": 6.0,   "action": "final_approach" },
                        { "t_s": 6.5,  "pos_bldg_z_up": [lawn_x,        lawn_y,        lawn_z + 0.25], "yaw_deg": 85.0,  "pitch_deg": 3.0,   "roll_deg": 0.0,   "action": "touchdown" },
                        { "t_s": 10.5, "pos_bldg_z_up": [lawn_x + 1.6,  lawn_y + 0.3,  lawn_z + 0.25], "yaw_deg": 85.0,  "pitch_deg": 0.0,   "roll_deg": 0.0,   "action": "deliver_gifts" },
                        { "t_s": 12.6, "pos_bldg_z_up": [lawn_x + 13.0, lawn_y + 3.0,  lawn_z + 6.0],  "yaw_deg": 72.0,  "pitch_deg": 24.0,  "roll_deg": -10.0, "action": "takeoff" },
                        { "t_s": 16.0, "pos_bldg_z_up": [lawn_x + 36.0, lawn_y + 18.0, lawn_z + 24.0], "yaw_deg": 55.0,  "pitch_deg": 28.0,  "roll_deg": -12.0, "action": "depart" }
                    ]
                }
            ],
            "effects": [
                { "kind": "stardust_trail", "actor_id": "santa_sleigh_yard", "t_start_s": 0.0, "t_end_s": 16.0, "color_hex": "#FFE28A" },
                { "kind": "roof_sparkle", "pos_bldg_z_up": [lawn_x + 1.0, lawn_y, lawn_z + 0.5], "t_start_s": 6.2, "t_end_s": 11.2, "color_hex": "#FFF2B2" }
            ]
        }),
        json!({
            "event_id": "evt_halloween_haunt",
            "title": "Halloween Porch Haunt",
            "subtitle": "Glowing spectral ghosts circle the eaves, front porch pumpkins, and ancient oaks!",
            "season": "autumn",
            "category": "seasonal_event",
            "duration_s": 14.0,
            "loopable": true,
            "night_recommended": true,
            "camera_preset": {
                "target_bldg_z_up": [roof_cx, hy_min - 2.0, 4.5],
                "yaw_deg": 26.0,
                "pitch_deg": 22.0,
                "dist_m": 28.0
            },
            "actors": [
                {
                    "actor_id": "ghost_porch_orbit",
                    "label": "Friendly Porch Ghost",
                    "catalog_id": "halloween_ghost",
                    "glb_relative_path": "models/catalog/halloween_ghost.glb",
                    "scale": 1.15,
                    "trail_color_hex": "#A855F7",
                    "emissive_pulse": true,
                    "keyframes": [
                        { "t_s": 0.0,  "pos_bldg_z_up": [roof_cx - 10.0, hy_min - 5.0, 5.2], "yaw_deg": 90.0,  "pitch_deg": 0.0, "roll_deg": 6.0,  "action": "hover" },
                        { "t_s": 3.5,  "pos_bldg_z_up": [roof_cx + 2.0,  hy_min - 3.0, 6.4], "yaw_deg": 140.0, "pitch_deg": 5.0, "roll_deg": -8.0, "action": "hover" },
                        { "t_s": 7.0,  "pos_bldg_z_up": [roof_cx + 12.0, hy_min - 6.0, 5.0], "yaw_deg": 240.0, "pitch_deg": -4.0,"roll_deg": 6.0,  "action": "hover" },
                        { "t_s": 10.5, "pos_bldg_z_up": [roof_cx,        hy_min - 8.0, 6.8], "yaw_deg": 310.0, "pitch_deg": 4.0, "roll_deg": -6.0, "action": "hover" },
                        { "t_s": 14.0, "pos_bldg_z_up": [roof_cx - 10.0, hy_min - 5.0, 5.2], "yaw_deg": 90.0,  "pitch_deg": 0.0, "roll_deg": 6.0,  "action": "hover" }
                    ]
                }
            ],
            "effects": [
                { "kind": "ghost_orbit", "actor_id": "ghost_porch_orbit", "t_start_s": 0.0, "t_end_s": 14.0, "color_hex": "#A855F7" }
            ]
        }),
        json!({
            "event_id": "evt_spring_fireflies",
            "title": "Spring Fireflies & Blossoms",
            "subtitle": "Warm golden fireflies drift across the stamped patio, Dogwood, and Mailbox Redbud.",
            "season": "spring",
            "category": "seasonal_event",
            "duration_s": 12.0,
            "loopable": true,
            "night_recommended": true,
            "camera_preset": {
                "target_bldg_z_up": [roof_cx, hy_min - 4.0, 3.8],
                "yaw_deg": 28.0,
                "pitch_deg": 20.0,
                "dist_m": 26.0
            },
            "actors": [],
            "effects": [
                { "kind": "fireflies", "pos_bldg_z_up": [roof_cx, hy_min - 6.0, 3.6], "t_start_s": 0.0, "t_end_s": 12.0, "color_hex": "#D9F99D" },
                { "kind": "fireflies", "pos_bldg_z_up": [roof_cx + 10.0, hy_max + 4.0, 2.2], "t_start_s": 0.0, "t_end_s": 12.0, "color_hex": "#FDE68A" }
            ]
        }),
        json!({
            "event_id": "evt_summer_fireworks",
            "title": "4th of July Backyard Fireworks",
            "subtitle": "Festive red, white, and gold starbursts launch above the rear wooded treeline!",
            "season": "summer",
            "category": "seasonal_event",
            "duration_s": 12.0,
            "loopable": true,
            "night_recommended": true,
            "camera_preset": {
                "target_bldg_z_up": [roof_cx, roof_cy + 4.0, roof_z + 5.0],
                "yaw_deg": 18.0,
                "pitch_deg": 18.0,
                "dist_m": 36.0
            },
            "actors": [
                {
                    "actor_id": "firework_burst_1",
                    "label": "Gold Finale Starburst",
                    "catalog_id": "firework_star",
                    "glb_relative_path": "models/catalog/firework_star.glb",
                    "scale": 1.35,
                    "trail_color_hex": "#FBBF24",
                    "emissive_pulse": true,
                    "keyframes": [
                        { "t_s": 0.0,  "pos_bldg_z_up": [roof_cx - 6.0, roof_cy + 14.0, roof_z + 2.0],  "yaw_deg": 0.0,   "pitch_deg": 0.0, "roll_deg": 0.0, "action": "takeoff" },
                        { "t_s": 2.4,  "pos_bldg_z_up": [roof_cx - 6.0, roof_cy + 14.0, roof_z + 17.5], "yaw_deg": 45.0,  "pitch_deg": 0.0, "roll_deg": 0.0, "action": "hover" },
                        { "t_s": 6.0,  "pos_bldg_z_up": [roof_cx + 8.0, roof_cy + 16.0, roof_z + 19.0], "yaw_deg": 135.0, "pitch_deg": 0.0, "roll_deg": 0.0, "action": "hover" },
                        { "t_s": 12.0, "pos_bldg_z_up": [roof_cx,       roof_cy + 15.0, roof_z + 21.0], "yaw_deg": 270.0, "pitch_deg": 0.0, "roll_deg": 0.0, "action": "hover" }
                    ]
                }
            ],
            "effects": [
                { "kind": "firework_burst", "pos_bldg_z_up": [roof_cx - 6.0, roof_cy + 14.0, roof_z + 17.5], "t_start_s": 2.2, "t_end_s": 5.5, "color_hex": "#EF4444" },
                { "kind": "firework_burst", "pos_bldg_z_up": [roof_cx + 8.0, roof_cy + 16.0, roof_z + 19.0], "t_start_s": 5.6, "t_end_s": 9.0, "color_hex": "#38BDF8" },
                { "kind": "firework_burst", "pos_bldg_z_up": [roof_cx,       roof_cy + 15.0, roof_z + 21.0], "t_start_s": 8.8, "t_end_s": 12.0, "color_hex": "#FDE047" }
            ]
        }),
    ];

    let count = events.len();
    let payload = json!({
        "schema_version": "1.0.0",
        "coordinate_frame": "canonical_building_z_up_meters",
        "events": events,
    });
    let bytes = serde_json::to_vec_pretty(&payload).unwrap_or_else(|_| b"{\"events\":[]}".to_vec());
    (bytes, count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_dynamic_runtime_gltf_names_only() {
        assert!(should_preserve_gltf_name("WindowGlass_Front"));
        assert!(should_preserve_gltf_name("SiteTerrain"));
        assert!(should_preserve_gltf_name("TreeFoliage_0"));
        assert!(should_preserve_gltf_name("TreeNeedles_2"));
        assert!(should_preserve_gltf_name("TreeTrunk"));
        assert!(should_preserve_gltf_name("LightBulbs_Eave"));
        assert!(!should_preserve_gltf_name("siding_plank_14"));
        assert!(!should_preserve_gltf_name("rm_great_room_ws_p0"));
    }

    #[test]
    fn selective_merge_prepass_strips_static_names_and_keeps_emissive() {
        let doc = json!({
            "asset": { "version": "2.0" },
            "nodes": [
                { "name": "WindowGlass_South", "mesh": 0 },
                { "name": "siding_wall_1", "mesh": 1 },
                { "name": "TreeFoliage_0", "mesh": 2 }
            ],
            "meshes": [
                { "name": "WindowGlass_South", "primitives": [] },
                { "name": "siding_wall_1", "primitives": [] },
                { "name": "LightBulbs_Porch", "primitives": [] }
            ],
            "materials": [
                {
                    "name": "warm_bulb",
                    "extensions": { "KHR_materials_emissive_strength": { "emissiveStrength": 4.2 } }
                }
            ]
        });
        let mut json_bytes = serde_json::to_vec(&doc).unwrap();
        while json_bytes.len() % 4 != 0 {
            json_bytes.push(b' ');
        }
        let total = 12 + 8 + json_bytes.len();
        let mut glb = Vec::with_capacity(total);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total as u32).to_le_bytes());
        glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
        glb.extend_from_slice(&json_bytes);

        let prepared = prepare_glb_for_selective_merge(&glb);
        assert!(glb_has_emissive_strength(&prepared));
        let (parsed, _, _) = parse_glb_json_chunk(&prepared).expect("valid GLB");
        let nodes = parsed["nodes"].as_array().unwrap();
        assert_eq!(nodes[0]["name"].as_str(), Some("WindowGlass_South"));
        assert!(nodes[1].get("name").is_none());
        assert_eq!(nodes[2]["name"].as_str(), Some("TreeFoliage_0"));
        let meshes = parsed["meshes"].as_array().unwrap();
        assert_eq!(meshes[0]["name"].as_str(), Some("WindowGlass_South"));
        assert!(meshes[1].get("name").is_none());
        assert_eq!(meshes[2]["name"].as_str(), Some("LightBulbs_Porch"));
    }
}
