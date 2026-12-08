use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path as AxumPath, Query, State};
use axum::http::{header, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, patch, post, put};
use axum::{Json, Router};
use serde_json::{json, Value};
use tower_http::cors::CorsLayer;
use tower_http::services::{ServeDir, ServeFile};

use crate::db::{
    add_asset_part, add_maintenance_record, approve_detection_and_mint_model, list_detections,
    load_asset_service_page, load_twin_scene, open_and_migrate, reject_detection, sha256_hex,
    update_asset, ApproveDetectionInput, NewMaintenanceInput, NewPartInput, UpdateAssetInput,
};
use crate::graph::{
    create_orthogonal_system_route, simulate_power_outage, trace_shutoff_valve_blast_radius,
    CreateSystemRouteInput,
};
use crate::asset_library::{
    ingest_object_capture_package, is_object_capture_package, list_library_assets,
    place_library_asset_in_scene,
};
use crate::ingest::{ingest_scpkg_with_progress, IngestOptions};
use crate::mcp::{execute_twin_command, mcp_tools_list};
use crate::registration::{fit_blueprint_sim2, fit_session_se3_kabsch};
use crate::rig_plan::{apply_rig_plan, inspect_twin_workspace, validate_twin_scene, RigPlan};
use crate::taxonomy::PERTINENT_EQUIPMENT_TAXONOMY;
use crate::theme::THEMES;
use crate::vision::VisionConfig;

#[derive(Clone, Debug, serde::Serialize)]
pub struct PipelineRuntimeState {
    pub auto_ingest_enabled: bool,
    pub auto_approve_threshold: Option<f64>,
    pub vision_provider: String,
    pub gemini_api_key: String,
    pub ollama_url: String,
    pub running: bool,
    pub active_package_id: Option<String>,
    pub progress: f32,
    pub detail: String,
    pub completed_revision: u64,
    pub last_summary: Option<String>,
    pub last_error: Option<String>,
    pub last_queued_detections: usize,
}

impl Default for PipelineRuntimeState {
    fn default() -> Self {
        Self {
            auto_ingest_enabled: true,
            auto_approve_threshold: None,
            vision_provider: "gemini".to_string(),
            gemini_api_key: std::env::var("GEMINI_API_KEY").unwrap_or_default(),
            ollama_url: std::env::var("OLLAMA_URL")
                .unwrap_or_else(|_| "http://127.0.0.1:11434".to_string()),
            running: false,
            active_package_id: None,
            progress: 0.0,
            detail: String::new(),
            completed_revision: 0,
            last_summary: None,
            last_error: None,
            last_queued_detections: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ServerTarget {
    pub db_path: PathBuf,
    pub assets_dir: PathBuf,
    pub pipeline: Arc<Mutex<PipelineRuntimeState>>,
}

impl ServerTarget {
    pub fn new(db_path: PathBuf, assets_dir: PathBuf) -> Self {
        Self {
            db_path,
            assets_dir,
            pipeline: Arc::new(Mutex::new(PipelineRuntimeState::default())),
        }
    }
}

/// Spawns a non-blocking OS thread + Tokio runtime to run the full AI `.scpkg` pipeline
/// (SHA-256 verify -> room match -> pinned-frame Vision AI + OCR -> asset dedupe -> optional Blender auto-mint),
/// updating `target.pipeline` live for Sentinel Studio's titlebar & Vision Queue.
pub fn spawn_background_ingest_job(target: ServerTarget, pkg_dir: PathBuf, max_frames: usize) {
    let pkg_id = pkg_dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("scan")
        .trim_end_matches(".scpkg")
        .to_string();

    let (vision_cfg, auto_thresh) = {
        let Ok(mut p) = target.pipeline.lock() else {
            return;
        };
        if p.running && p.active_package_id.as_deref() == Some(pkg_id.as_str()) {
            return;
        }
        p.running = true;
        p.active_package_id = Some(pkg_id.clone());
        p.progress = 0.02;
        p.detail = format!("Queued '{pkg_id}' for AI pipeline…");
        p.last_error = None;

        let mut vc = VisionConfig::from_env(&p.vision_provider, None);
        if !p.gemini_api_key.trim().is_empty() && vc.provider == crate::vision::VisionProviderKind::Gemini {
            vc.api_key = Some(p.gemini_api_key.trim().to_string());
        }
        if !p.ollama_url.trim().is_empty() && vc.provider == crate::vision::VisionProviderKind::Ollama {
            vc.endpoint_url = p.ollama_url.trim().to_string();
        }
        // If Gemini selected but no API key configured, fall back cleanly to AnnotationsOnly so upload still ingests!
        if vc.provider == crate::vision::VisionProviderKind::Gemini
            && vc.api_key.as_deref().map(|k| k.trim().is_empty()).unwrap_or(true)
        {
            vc = VisionConfig::from_env("annotations", None);
        }
        (vc, p.auto_approve_threshold)
    };

    std::thread::spawn(move || {
        let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
            Ok(rt) => rt,
            Err(e) => {
                if let Ok(mut p) = target.pipeline.lock() {
                    p.running = false;
                    p.last_error = Some(format!("Pipeline runtime error: {e}"));
                    p.completed_revision += 1;
                }
                return;
            }
        };

        let pipeline_arc = target.pipeline.clone();
        let db_path = target.db_path.clone();
        let assets_dir = target.assets_dir.clone();

        // Route single-object scans (`capture_mode == "object_capture"`) directly into the reusable Asset Library!
        if is_object_capture_package(&pkg_dir) {
            std::thread::sleep(std::time::Duration::from_millis(250));
            let res = ingest_object_capture_package(&pkg_dir, &assets_dir, |frac, msg| {
                if let Ok(mut p) = pipeline_arc.lock() {
                    p.progress = frac.clamp(0.0, 1.0);
                    p.detail = msg.to_string();
                }
            });
            if let Ok(mut p) = target.pipeline.lock() {
                p.running = false;
                p.active_package_id = None;
                match res {
                    Ok(item) => {
                        p.progress = 1.0;
                        p.detail = format!("Added '{}' to Asset Library", item.name);
                        p.last_summary = Some(format!(
                            "Object '{}' ({:.0}×{:.0}×{:.0} in) added to Asset Library!",
                            item.name,
                            item.width_m * 39.3701,
                            item.depth_m * 39.3701,
                            item.height_m * 39.3701
                        ));
                        p.last_error = None;
                    }
                    Err(e) => {
                        p.progress = 0.0;
                        p.detail = "Object ingest error".to_string();
                        p.last_error = Some(e);
                    }
                }
                p.completed_revision += 1;
            }
            return;
        }

        let res = rt.block_on(async move {
            // Brief settle pause so trailing iOS files finish flushing to disk
            tokio::time::sleep(std::time::Duration::from_millis(350)).await;
            let mut conn = open_and_migrate(&db_path)?;
            ingest_scpkg_with_progress(
                &mut conn,
                &pkg_dir,
                &assets_dir,
                &vision_cfg,
                IngestOptions {
                    max_frames: max_frames.max(1),
                    auto_approve_threshold: auto_thresh,
                },
                |frac, msg| {
                    if let Ok(mut p) = pipeline_arc.lock() {
                        p.progress = frac.clamp(0.0, 1.0);
                        p.detail = msg.to_string();
                    }
                },
            )
            .await
        });

        if let Ok(mut p) = target.pipeline.lock() {
            p.running = false;
            p.active_package_id = None;
            match res {
                Ok(rep) => {
                    p.progress = 1.0;
                    p.detail = format!("Ingested '{}'", rep.room_name);
                    p.last_queued_detections = rep.queued_detections;
                    p.last_summary = Some(format!(
                        "AI ingested '{}' ({} detections, {} matched existing, {} auto-minted)",
                        rep.room_name,
                        rep.queued_detections,
                        rep.reconciled_matches,
                        rep.auto_approved
                    ));
                    p.last_error = None;
                }
                Err(e) => {
                    p.progress = 0.0;
                    p.detail = "Pipeline error".to_string();
                    p.last_error = Some(e);
                }
            }
            p.completed_revision += 1;
        }
    });
}

#[derive(Clone)]
pub struct AppState {
    pub target: Arc<Mutex<ServerTarget>>,
    pub web_dist_dir: Option<PathBuf>,
}

impl AppState {
    fn current_target(&self) -> Result<ServerTarget, (StatusCode, String)> {
        self.target
            .lock()
            .map(|g| g.clone())
            .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "target lock".into()))
    }
}

pub async fn run_server(
    db_path: PathBuf,
    assets_dir: PathBuf,
    web_dist_dir: Option<PathBuf>,
    port: u16,
) -> Result<(), String> {
    let target = Arc::new(Mutex::new(ServerTarget::new(db_path, assets_dir)));
    run_server_with_target(target, web_dist_dir, port).await
}

pub async fn run_server_with_target(
    target: Arc<Mutex<ServerTarget>>,
    web_dist_dir: Option<PathBuf>,
    port: u16,
) -> Result<(), String> {
    {
        let t = target.lock().map_err(|_| "target lock".to_string())?;
        let _ = open_and_migrate(&t.db_path)?;
        let _ = std::fs::create_dir_all(t.assets_dir.join("incoming_packages"));
    }

    let state = AppState {
        target,
        web_dist_dir: web_dist_dir.clone(),
    };

    let mut app = Router::new()
        .route("/api/v1/twin/health", get(health))
        .route("/api/v1/twin/taxonomy", get(get_taxonomy))
        .route("/api/v1/twin/themes", get(get_themes))
        .route("/api/v1/twin/scene", get(get_scene))
        .route("/api/v1/twin/assets/:id", get(get_asset_service_page))
        .route("/api/v1/twin/assets/:id", patch(patch_asset))
        .route("/api/v1/twin/assets/:id/maintenance", post(post_maintenance))
        .route("/api/v1/twin/assets/:id/parts", post(post_part))
        .route("/api/v1/twin/detections", get(get_detections))
        .route("/api/v1/twin/detections/:id/approve", post(post_approve_detection))
        .route("/api/v1/twin/detections/:id/reject", post(post_reject_detection))
        // Operational Graph & Blast-Radius Simulation
        .route("/api/v1/twin/systems/outage", get(get_power_outage))
        .route("/api/v1/twin/systems/valve/:id/blast-radius", get(get_valve_blast_radius))
        .route("/api/v1/twin/systems/routes", post(post_system_route))
        // Precision Spatial Registration Solvers (nalgebra Sim(2) & SE(3) Kabsch SVD)
        .route("/api/v1/twin/registration/blueprint-sim2", post(post_blueprint_sim2))
        .route("/api/v1/twin/registration/session-se3", post(post_session_se3))
        // AI Command API & Declarative Rigging Endpoints (mirrors MCP tools 1:1)
        .route("/api/v1/twin/commands", get(get_command_manifest))
        .route("/api/v1/twin/command", post(post_twin_command))
        .route("/api/v1/twin/inspect", get(get_inspect))
        .route("/api/v1/twin/validate", get(get_validate))
        .route("/api/v1/twin/plan", post(post_rig_plan))
        // AI Pipeline status + Reusable Asset Library + Direct LAN ingest endpoint matching iOS LanUploader.swift!
        .route("/api/v1/twin/pipeline/status", get(get_pipeline_status))
        .route("/api/v1/twin/asset-library", get(get_asset_library))
        .route("/api/v1/twin/asset-library/:id/place", post(post_place_library_asset))
        .route("/api/v1/capture/settings", get(get_capture_settings))
        .route("/api/v1/capture/packages/:package_id/files", put(put_capture_package_file))
        .route("/api/v1/capture/documents", get(get_capture_documents).put(put_capture_document))
        // Dynamic asset serving so project switching works live without restarting server
        .route("/assets/*rel_path", get(serve_dynamic_asset))
        .layer(DefaultBodyLimit::max(512 * 1024 * 1024))
        .layer(CorsLayer::permissive())
        .with_state(state);

    if let Some(dist) = web_dist_dir {
        if dist.is_dir() {
            let index_html = dist.join("index.html");
            app = app.fallback_service(ServeDir::new(dist).fallback(ServeFile::new(index_html)));
        }
    }

    let addr = format!("0.0.0.0:{port}");
    println!("[sentinel-twin] Listening on http://{addr}");
    println!("[sentinel-twin] iOS LAN Ingest ready at PUT http://<mac-lan-ip>:{port}/api/v1/capture/packages/<id>/files");

    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .map_err(|e| format!("bind {addr}: {e}"))?;
    axum::serve(listener, app)
        .await
        .map_err(|e| format!("server error: {e}"))
}

async fn serve_dynamic_asset(
    State(state): State<AppState>,
    AxumPath(rel_path): AxumPath<String>,
) -> impl IntoResponse {
    if rel_path.contains("..") || rel_path.starts_with('/') {
        return (StatusCode::BAD_REQUEST, "invalid path").into_response();
    }
    let Ok(t) = state.current_target() else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "lock error").into_response();
    };
    let full = t.assets_dir.join(&rel_path);
    let resolved = if full.is_file() {
        Some(full)
    } else {
        state
            .web_dist_dir
            .as_ref()
            .map(|d| d.join("assets").join(&rel_path))
            .filter(|p| p.is_file())
    };
    let Some(path) = resolved else {
        return (StatusCode::NOT_FOUND, "asset not found").into_response();
    };
    match std::fs::read(&path) {
        Ok(bytes) => {
            let mime = if rel_path.ends_with(".glb") {
                "model/gltf-binary"
            } else if rel_path.ends_with(".js") || rel_path.ends_with(".mjs") {
                "application/javascript; charset=utf-8"
            } else if rel_path.ends_with(".css") {
                "text/css; charset=utf-8"
            } else if rel_path.ends_with(".svg") {
                "image/svg+xml"
            } else if rel_path.ends_with(".wasm") {
                "application/wasm"
            } else if rel_path.ends_with(".json") {
                "application/json"
            } else if rel_path.ends_with(".png") {
                "image/png"
            } else if rel_path.ends_with(".jpg") || rel_path.ends_with(".jpeg") {
                "image/jpeg"
            } else if rel_path.ends_with(".woff2") {
                "font/woff2"
            } else {
                "application/octet-stream"
            };
            ([(header::CONTENT_TYPE, mime)], bytes).into_response()
        }
        Err(_) => (StatusCode::NOT_FOUND, "asset not found").into_response(),
    }
}

async fn health() -> Json<Value> {
    Json(json!({ "status": "ok", "service": "sentinel-twin", "engine": "rust+diesel+axum" }))
}

async fn get_taxonomy() -> Json<Value> {
    Json(json!({ "equipment_classes": PERTINENT_EQUIPMENT_TAXONOMY }))
}

async fn get_themes() -> Json<Value> {
    let list: Vec<Value> = THEMES.iter().map(|t| t.to_css_json()).collect();
    Json(json!({ "default": "miller-slate", "themes": list }))
}

async fn get_scene(State(state): State<AppState>) -> Result<Json<Value>, (StatusCode, String)> {
    let t = state.current_target()?;
    let mut conn = open_and_migrate(&t.db_path).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let scene = load_twin_scene(&mut conn, &t.assets_dir)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::to_value(scene).unwrap()))
}

async fn get_asset_service_page(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let t = state.current_target()?;
    let mut conn = open_and_migrate(&t.db_path).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let page = load_asset_service_page(&mut conn, &id).map_err(|e| (StatusCode::NOT_FOUND, e))?;
    Ok(Json(serde_json::to_value(page).unwrap()))
}

async fn patch_asset(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(input): Json<UpdateAssetInput>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let t = state.current_target()?;
    let mut conn = open_and_migrate(&t.db_path).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let updated = update_asset(&mut conn, &id, input).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::to_value(updated).unwrap()))
}

async fn post_maintenance(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(input): Json<NewMaintenanceInput>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, String)> {
    let t = state.current_target()?;
    let mut conn = open_and_migrate(&t.db_path).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let rec =
        add_maintenance_record(&mut conn, &id, input).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok((StatusCode::CREATED, Json(serde_json::to_value(rec).unwrap())))
}

async fn post_part(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(input): Json<NewPartInput>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, String)> {
    let t = state.current_target()?;
    let mut conn = open_and_migrate(&t.db_path).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let part = add_asset_part(&mut conn, &id, input).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok((StatusCode::CREATED, Json(serde_json::to_value(part).unwrap())))
}

async fn get_detections(State(state): State<AppState>) -> Result<Json<Value>, (StatusCode, String)> {
    let t = state.current_target()?;
    let mut conn = open_and_migrate(&t.db_path).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let list = list_detections(&mut conn).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({ "detections": list })))
}

async fn post_approve_detection(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(input): Json<ApproveDetectionInput>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, String)> {
    let t = state.current_target()?;
    let mut conn = open_and_migrate(&t.db_path).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let minted = approve_detection_and_mint_model(&mut conn, &t.assets_dir, &id, input)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok((StatusCode::CREATED, Json(serde_json::to_value(minted).unwrap())))
}

async fn post_reject_detection(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let t = state.current_target()?;
    let mut conn = open_and_migrate(&t.db_path).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    reject_detection(&mut conn, &id).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(json!({ "status": "rejected", "id": id })))
}

/// Receives individual `.scpkg` files directly from iOS `Sentinel Capture` over LAN with SHA-256 verification.
async fn put_capture_package_file(
    State(state): State<AppState>,
    AxumPath(package_id): AxumPath<String>,
    Query(params): Query<HashMap<String, String>>,
    body: Bytes,
) -> Result<(StatusCode, Json<Value>), (StatusCode, String)> {
    let rel = params
        .get("path")
        .ok_or_else(|| (StatusCode::BAD_REQUEST, "missing ?path= query param".into()))?;
    if rel.contains("..") || rel.starts_with('/') {
        return Err((StatusCode::BAD_REQUEST, "invalid relative path".into()));
    }
    if let Some(expected_sha) = params.get("sha256") {
        let actual = sha256_hex(&body);
        if &actual != expected_sha {
            return Err((
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("SHA-256 mismatch for {rel}: expected {expected_sha}, got {actual}"),
            ));
        }
    }

    let t = state.current_target()?;
    let safe_pkg = package_id.replace("..", "").replace('/', "");
    let dest = t
        .assets_dir
        .join("incoming_packages")
        .join(format!("{safe_pkg}.scpkg"))
        .join(rel);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("mkdir: {e}")))?;
    }
    std::fs::write(&dest, &body)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("write file: {e}")))?;

    // Automatic AI pipeline trigger: iOS LanUploader uploads `manifest.json` as the final commit file!
    let mut auto_triggered = false;
    if rel == "manifest.json" {
        let should_run = t
            .pipeline
            .lock()
            .map(|p| p.auto_ingest_enabled)
            .unwrap_or(false);
        if should_run {
            let pkg_root = t
                .assets_dir
                .join("incoming_packages")
                .join(format!("{safe_pkg}.scpkg"));
            spawn_background_ingest_job(t.clone(), pkg_root, 8);
            auto_triggered = true;
        }
    }

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "status": "stored",
            "package_id": safe_pkg,
            "path": rel,
            "bytes": body.len(),
            "auto_ingest_triggered": auto_triggered
        })),
    ))
}

async fn get_pipeline_status(
    State(state): State<AppState>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let t = state.current_target()?;
    let st = t
        .pipeline
        .lock()
        .map(|g| g.clone())
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "pipeline lock".into()))?;
    Ok(Json(serde_json::to_value(st).unwrap()))
}

async fn get_asset_library(
    State(state): State<AppState>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let t = state.current_target()?;
    let items = list_library_assets(&t.assets_dir);
    Ok(Json(json!({ "items": items })))
}

#[derive(serde::Deserialize, Default)]
struct PlaceLibraryAssetRequest {
    room_id: Option<String>,
    center: Option<[f64; 3]>,
}

async fn post_place_library_asset(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<PlaceLibraryAssetRequest>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, String)> {
    let t = state.current_target()?;
    let mut conn = open_and_migrate(&t.db_path).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let placed = place_library_asset_in_scene(&mut conn, &t.assets_dir, &id, req.room_id, req.center)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok((StatusCode::CREATED, Json(serde_json::to_value(placed).unwrap())))
}

async fn get_power_outage(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let backup = params
        .get("backup")
        .map(|v| v == "true" || v == "1")
        .unwrap_or(true);
    let t = state.current_target()?;
    let mut conn = open_and_migrate(&t.db_path).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let report = simulate_power_outage(&mut conn, backup)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::to_value(report).unwrap()))
}

async fn get_valve_blast_radius(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let t = state.current_target()?;
    let mut conn = open_and_migrate(&t.db_path).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let report = trace_shutoff_valve_blast_radius(&mut conn, &id)
        .map_err(|e| (StatusCode::NOT_FOUND, e))?;
    Ok(Json(serde_json::to_value(report).unwrap()))
}

async fn post_system_route(
    State(state): State<AppState>,
    Json(input): Json<CreateSystemRouteInput>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, String)> {
    let t = state.current_target()?;
    let mut conn = open_and_migrate(&t.db_path).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let edge = create_orthogonal_system_route(&mut conn, input)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok((StatusCode::CREATED, Json(serde_json::to_value(edge).unwrap())))
}

async fn get_command_manifest() -> Json<Value> {
    Json(json!({
        "api": "sentinel-twin-command-api",
        "version": env!("CARGO_PKG_VERSION"),
        "endpoint": "POST /api/v1/twin/command",
        "mcp_command": "sentinel-twin --house mcp",
        "tools": mcp_tools_list()
    }))
}

#[derive(serde::Deserialize)]
struct CommandRequest {
    command: String,
    #[serde(default)]
    params: Value,
}

async fn post_twin_command(
    State(state): State<AppState>,
    Json(req): Json<CommandRequest>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let t = state
        .current_target()
        .map_err(|(c, m)| (c, Json(json!({ "ok": false, "error": m }))))?;
    match execute_twin_command(&t.db_path, &t.assets_dir, &req.command, &req.params).await {
        Ok(result) => Ok(Json(json!({ "ok": true, "command": req.command, "result": result }))),
        Err(msg) => Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "command": req.command, "error": msg })),
        )),
    }
}

async fn get_inspect(State(state): State<AppState>) -> Result<Json<Value>, (StatusCode, String)> {
    let t = state.current_target()?;
    let mut conn = open_and_migrate(&t.db_path).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let rep = inspect_twin_workspace(&mut conn, &t.assets_dir)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::to_value(rep).unwrap()))
}

async fn get_validate(State(state): State<AppState>) -> Result<Json<Value>, (StatusCode, String)> {
    let t = state.current_target()?;
    let mut conn = open_and_migrate(&t.db_path).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let rep = validate_twin_scene(&mut conn, &t.assets_dir)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::to_value(rep).unwrap()))
}

async fn post_rig_plan(
    State(state): State<AppState>,
    Json(plan): Json<RigPlan>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let t = state.current_target()?;
    let mut conn = open_and_migrate(&t.db_path).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let rep = apply_rig_plan(&mut conn, &t.assets_dir, &plan, Some(&t.assets_dir))
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::to_value(rep).unwrap()))
}

#[derive(serde::Deserialize)]
struct BlueprintSim2Request {
    src_px: Vec<[f64; 2]>,
    dst_m: Vec<[f64; 2]>,
}

async fn post_blueprint_sim2(
    Json(req): Json<BlueprintSim2Request>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let res = fit_blueprint_sim2(&req.src_px, &req.dst_m).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::to_value(res).unwrap()))
}

#[derive(serde::Deserialize)]
struct SessionSe3Request {
    src_arkit: Vec<[f64; 3]>,
    dst_building: Vec<[f64; 3]>,
}

async fn post_session_se3(
    Json(req): Json<SessionSe3Request>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let res = fit_session_se3_kabsch(&req.src_arkit, &req.dst_building)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::to_value(res).unwrap()))
}

/// Live companion settings endpoint polled by Sentinel Capture (iOS) on QR pairing and launch
/// so the iPhone inherits Sentinel Studio's theme, auto-upload preference, and room roster.
async fn get_capture_settings(
    State(state): State<AppState>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let t = state.current_target()?;
    let active_theme = crate::theme::load_persisted_theme();
    let auto_ingest = t
        .pipeline
        .lock()
        .map(|p| p.auto_ingest_enabled)
        .unwrap_or(true);

    let mut rooms_json: Vec<Value> = Vec::new();
    if let Ok(mut conn) = open_and_migrate(&t.db_path) {
        if let Ok(scene) = load_twin_scene(&mut conn, &t.assets_dir) {
            for r in scene.rooms {
                let zone = match r.parent_id.as_deref() {
                    Some("fl_lower") => "fl00",
                    Some("fl_exterior") | Some("fl_site") => "ext",
                    _ => "fl01",
                };
                let slug: String = r
                    .name
                    .to_lowercase()
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                    .collect::<String>()
                    .split('-')
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("-");
                rooms_json.push(serde_json::json!({
                    "id": r.id,
                    "title": r.name,
                    "slug": if slug.is_empty() { "room".to_string() } else { slug },
                    "zone": zone,
                }));
            }
        }
    }

    let host_name = std::env::var("USER")
        .map(|u| format!("Sentinel Studio ({u})"))
        .unwrap_or_else(|_| "Sentinel Studio".to_string());

    // Identify the active house profile so Sentinel Capture iOS always displays which home it is uploading to!
    let registry = crate::houses::load_house_registry(&t.assets_dir, &t.assets_dir);
    let active_house = registry
        .houses
        .iter()
        .find(|h| h.id == registry.active_house_id)
        .or_else(|| registry.houses.first());
    let active_house_id = active_house.map(|h| h.id.clone()).unwrap_or_else(|| "my-house".to_string());
    let active_house_name = active_house.map(|h| h.name.clone()).unwrap_or_else(|| "My House".to_string());
    let active_house_address = active_house.map(|h| h.address.clone()).unwrap_or_default();

    Ok(Json(serde_json::json!({
        "studio_name": host_name,
        "active_house_id": active_house_id,
        "active_house_name": active_house_name,
        "active_house_address": active_house_address,
        "theme_id": active_theme.id,
        "theme_name": active_theme.name,
        "auto_upload": auto_ingest,
        "rooms": rooms_json,
    })))
}

#[derive(serde::Deserialize)]
struct PutDocumentQuery {
    name: String,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    sha256: Option<String>,
}

/// Receives a VisionKit perspective-corrected scanned paper plan (garden plan, floorplan,
/// panel schedule, or site survey) from Sentinel Capture iOS into `<assets_dir>/plans/`.
async fn put_capture_document(
    State(state): State<AppState>,
    Query(q): Query<PutDocumentQuery>,
    body: Bytes,
) -> Result<Json<Value>, (StatusCode, String)> {
    let t = state.current_target()?;
    let safe_name: String = q
        .name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || *c == '.')
        .collect();
    if safe_name.is_empty() || safe_name.contains("..") {
        return Err((StatusCode::BAD_REQUEST, "invalid document name".to_string()));
    }
    let actual_sha = sha256_hex(&body);
    if let Some(expected) = q.sha256.as_deref() {
        if !expected.is_empty() && !expected.eq_ignore_ascii_case(&actual_sha) {
            return Err((
                StatusCode::BAD_REQUEST,
                format!("sha256 mismatch: expected {expected}, got {actual_sha}"),
            ));
        }
    }
    let plans_dir = t.assets_dir.join("plans");
    std::fs::create_dir_all(&plans_dir)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("mkdir plans: {e}")))?;
    let dest = plans_dir.join(&safe_name);
    std::fs::write(&dest, &body)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("write plan: {e}")))?;

    if let Ok(mut p) = t.pipeline.lock() {
        p.last_summary = Some(format!(
            "Received scanned {} '{}'",
            q.category.as_deref().unwrap_or("plan"),
            safe_name
        ));
        p.completed_revision += 1;
    }

    Ok(Json(json!({
        "ok": true,
        "name": safe_name,
        "category": q.category.unwrap_or_else(|| "plan".to_string()),
        "bytes": body.len(),
        "sha256": actual_sha,
        "relative_path": format!("plans/{safe_name}"),
    })))
}

async fn get_capture_documents(
    State(state): State<AppState>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let t = state.current_target()?;
    let plans_dir = t.assets_dir.join("plans");
    let mut items: Vec<Value> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&plans_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() {
                if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                    let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                    items.push(json!({
                        "name": name,
                        "relative_path": format!("plans/{name}"),
                        "size_bytes": size,
                    }));
                }
            }
        }
    }
    Ok(Json(json!({ "documents": items })))
}
