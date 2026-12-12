use std::path::PathBuf;

use clap::{Parser, Subcommand};

use sentinel_twin::db::{
    add_asset_part, add_maintenance_record, approve_detection_and_mint_model,
    crop_equipment_glb_from_obj, delete_equipment_asset, import_room_glb_file,
    init_real_house_workspace, list_detections, mint_manual_equipment, open_and_migrate,
    reject_detection, swap_equipment_glb_file, ApproveDetectionInput, NewMaintenanceInput,
    NewPartInput, UpdateAssetInput,
};
use sentinel_twin::demo::seed_synthetic_calibration_workbench;
use sentinel_twin::export::{
    export_stwin_bundle_with_options, push_stwin_bundle, test_sentinel_connection,
    StwinExportOptions,
};
use sentinel_twin::graph::{
    create_orthogonal_system_route, simulate_power_outage, trace_shutoff_valve_blast_radius,
    CreateSystemRouteInput,
};
use sentinel_twin::ingest::ingest_scpkg;
use sentinel_twin::mcp::run_mcp_stdio_server;
use sentinel_twin::panel_ocr::{extract_panel_directory_from_photo, mint_breaker_nodes_for_panel};
use sentinel_twin::rig_plan::{
    apply_rig_plan, inspect_twin_workspace, rig_asset_internal, validate_twin_scene,
    RigAssetPatch, RigPlan,
};
use sentinel_twin::server::run_server;
use sentinel_twin::vision::VisionConfig;

fn default_house_dir() -> PathBuf {
    std::env::var("HOME")
        .map(|h| PathBuf::from(h).join("Library/Application Support/Sentinel Studio/my-house"))
        .unwrap_or_else(|_| PathBuf::from("my-house-data"))
}

fn resolve_db_assets(house: bool, db: Option<PathBuf>, assets: Option<PathBuf>) -> (PathBuf, PathBuf) {
    if house {
        let root = default_house_dir();
        let d = db.unwrap_or_else(|| root.join("sentinel_house.sqlite"));
        let a = assets.unwrap_or(root);
        (d, a)
    } else {
        let a = assets.unwrap_or_else(|| PathBuf::from("workbench-data"));
        let d = db.unwrap_or_else(|| a.join("sentinel_twin_demo.sqlite"));
        (d, a)
    }
}

#[derive(Parser)]
#[command(name = "sentinel-twin")]
#[command(about = "Sentinel Digital Twin AI-Native Rigging CLI, Spatial Engine & LAN Server")]
struct Cli {
    /// Target the real production My House workspace (~/Library/Application Support/Sentinel Studio/my-house)
    #[arg(long, global = true, default_value_t = false)]
    house: bool,

    /// Override SQLite database path
    #[arg(long, global = true)]
    db: Option<PathBuf>,

    /// Override assets root directory
    #[arg(long, global = true)]
    assets: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Initialize a clean production My House workspace (floors, folders, empty SQLite DB)
    InitHouse {
        /// Optional custom workspace directory (defaults to ~/Library/Application Support/Sentinel Studio/my-house)
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    /// Seed an explicitly synthetic calibration mechanical room with 7 clickable 3D GLB models & 2 pending AI detections
    Demo {
        #[arg(long, default_value = "workbench-data")]
        out: PathBuf,
    },
    /// Dump complete structured JSON of floors, rooms, equipment, routes, pending detections, .scpkg scans & validation
    Inspect,
    /// Run spatial collision, floor-contact, room-bounds & GLB integrity checks (JSON report)
    Validate,
    /// Apply a declarative, idempotent JSON rigging plan (floors, Blender rooms, assets, swaps, parts, maintenance, routes)
    ApplyPlan {
        /// Path to declarative house_plan.json
        plan_path: PathBuf,
    },
    /// Import a Blender-authored room shell .glb directly into the canonical scene
    ImportRoom {
        glb_path: PathBuf,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        floor: Option<String>,
    },
    /// Mint a new clickable 3D equipment asset headlessly
    AddAsset {
        #[arg(long = "class")]
        equipment_class: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        room: Option<String>,
        #[arg(long, default_value_t = 1.0, allow_hyphen_values = true)]
        x: f64,
        #[arg(long, default_value_t = 1.0, allow_hyphen_values = true)]
        y: f64,
        #[arg(long, default_value_t = 0.5, allow_hyphen_values = true)]
        z: f64,
        #[arg(long)]
        glb: Option<PathBuf>,
    },
    /// Rig an existing equipment asset's 3D pose, dimensions, yaw, room, or identity metadata
    RigAsset {
        asset_id: String,
        #[arg(long, allow_hyphen_values = true)]
        x: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        y: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        z: Option<f64>,
        #[arg(long)]
        sx: Option<f64>,
        #[arg(long)]
        sy: Option<f64>,
        #[arg(long)]
        sz: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        yaw: Option<f64>,
        #[arg(long)]
        room: Option<String>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        manufacturer: Option<String>,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        serial: Option<String>,
        #[arg(long)]
        install_date: Option<String>,
        #[arg(long)]
        warranty_expires: Option<String>,
        #[arg(long)]
        backup_protected: Option<bool>,
        #[arg(long)]
        specs_json: Option<String>,
    },
    /// Delete an equipment asset and all its graph nodes/edges cleanly
    DeleteAsset {
        asset_id: String,
    },
    /// Wire a 3D orthogonal electrical/plumbing/HVAC/network/security route between two assets
    AddRoute {
        #[arg(long)]
        from: String,
        #[arg(long)]
        to: String,
        #[arg(long)]
        domain: String,
        #[arg(long)]
        edge_type: String,
        #[arg(long)]
        label: Option<String>,
    },
    /// Add a replacement part or consumable to an asset's Service Page
    AddPart {
        asset_id: String,
        #[arg(long)]
        role: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        part_number: Option<String>,
        #[arg(long)]
        manufacturer: Option<String>,
        #[arg(long)]
        interval_days: Option<i32>,
    },
    /// Log a maintenance record on an asset's Service Page
    AddMaintenance {
        asset_id: String,
        #[arg(long)]
        date: String,
        #[arg(long = "type", default_value = "inspection")]
        maintenance_type: String,
        #[arg(long)]
        summary: String,
        #[arg(long)]
        cost_usd: Option<f64>,
    },
    /// Approve one or all pending Vision AI detections and mint clickable 3D models
    ApproveDetections {
        #[arg(long)]
        id: Option<String>,
        #[arg(long, default_value_t = false)]
        all: bool,
        #[arg(long, default_value_t = 0.70)]
        min_confidence: f64,
    },
    /// Reject a pending Vision AI detection
    RejectDetection {
        detection_id: String,
    },
    /// Ingest a real .scpkg capture bundle, run Vision + OCR + LiDAR 3D OBB lift, and queue detections
    Ingest {
        package_dir: PathBuf,
        /// Vision backend: ollama | mlx | gemini | annotations
        #[arg(long, default_value = "annotations")]
        backend: String,
        /// Optional model override (e.g. qwen2.5vl:7b, gemini-2.5-flash, gemini-2.5-pro)
        #[arg(long)]
        model: Option<String>,
        #[arg(long, default_value_t = 12)]
        max_frames: usize,
    },
    /// Export a self-contained, Three.js/Sentinel-optimized .stwin runtime bundle
    Export {
        #[arg(long)]
        out: Option<PathBuf>,
        /// Disable post-export gltfpack -cc (EXT_meshopt_compression) GLB optimization
        #[arg(long, default_value_t = false)]
        no_compress: bool,
    },
    /// Test connectivity to a Sentinel Core server (/api/v1/health + /api/v1/twin/health)
    TestConnection {
        #[arg(long, default_value = "https://sentinel.local")]
        sentinel_url: String,
        #[arg(long)]
        token: Option<String>,
    },
    /// Upload an exported .stwin bundle directly to a Sentinel Core server
    Push {
        bundle_dir: PathBuf,
        #[arg(long, default_value = "https://sentinel.local")]
        sentinel_url: String,
        #[arg(long)]
        token: Option<String>,
    },
    /// Start the local Sentinel Twin API, static GLB server, and iOS LAN capture receiver
    Serve {
        #[arg(long)]
        web_dist: Option<PathBuf>,
        #[arg(long, default_value_t = 8765)]
        port: u16,
    },
    /// Run a Model Context Protocol (MCP) JSON-RPC 2.0 stdio server exposing all 18 digital twin rigging & Blender tools
    Mcp,
    /// OCR an electrical panel breaker directory photo (Gemini / Ollama / MLX) and mint breaker system nodes
    PanelOcr {
        photo_path: PathBuf,
        #[arg(long)]
        panel_asset: String,
        /// Vision backend: gemini | ollama | mlx
        #[arg(long, default_value = "gemini")]
        backend: String,
        #[arg(long)]
        model: Option<String>,
    },
    /// Simulate a grid power outage across the canonical system graph
    Outage {
        #[arg(long, default_value_t = true)]
        backup: bool,
    },
    /// Trace downstream plumbing assets isolated when a shutoff valve is closed
    Valve {
        valve_id: String,
    },
    /// Tier 3 OEM/Blender CAD swap: attach a custom .glb file to an existing physical asset
    SwapGlb {
        asset_id: String,
        glb_path: PathBuf,
    },
    /// Tier 2 Scan-Cropped Mesh upgrade: crop triangles from a captured .obj into an asset's clickable .glb
    CropGlb {
        asset_id: String,
        obj_path: PathBuf,
        #[arg(long, default_value_t = 0.08)]
        padding_m: f64,
    },
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let (db, assets) = resolve_db_assets(cli.house, cli.db, cli.assets);

    match cli.command {
        Commands::InitHouse { dir } => {
            let root = dir.unwrap_or_else(default_house_dir);
            let db_path = init_real_house_workspace(&root)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": true,
                    "house_dir": root,
                    "db_path": db_path,
                    "incoming_packages": root.join("incoming_packages"),
                    "rooms_dir": root.join("rooms"),
                    "models_dir": root.join("models"),
                }))?
            );
        }
        Commands::Demo { out } => {
            seed_synthetic_calibration_workbench(&out)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": true,
                    "out": out,
                    "db_path": out.join("sentinel_twin_demo.sqlite"),
                }))?
            );
        }
        Commands::Inspect => {
            let mut conn = open_and_migrate(&db)?;
            let rep = inspect_twin_workspace(&mut conn, &assets)?;
            println!("{}", serde_json::to_string_pretty(&rep)?);
        }
        Commands::Validate => {
            let mut conn = open_and_migrate(&db)?;
            let rep = validate_twin_scene(&mut conn, &assets)?;
            println!("{}", serde_json::to_string_pretty(&rep)?);
            if !rep.ok {
                std::process::exit(2);
            }
        }
        Commands::ApplyPlan { plan_path } => {
            let text = std::fs::read_to_string(&plan_path)?;
            let plan: RigPlan = serde_json::from_str(&text)?;
            let mut conn = open_and_migrate(&db)?;
            let report = apply_rig_plan(&mut conn, &assets, &plan, plan_path.parent())?;
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        Commands::ImportRoom { glb_path, name, floor } => {
            let mut conn = open_and_migrate(&db)?;
            let elem = import_room_glb_file(&mut conn, &assets, &glb_path, name.as_deref(), floor.as_deref())?;
            println!("{}", serde_json::to_string_pretty(&elem)?);
        }
        Commands::AddAsset {
            equipment_class,
            name,
            room,
            x,
            y,
            z,
            glb,
        } => {
            let mut conn = open_and_migrate(&db)?;
            let mut item = mint_manual_equipment(
                &mut conn,
                &assets,
                &equipment_class,
                name.as_deref(),
                [x, y, z],
                room,
            )?;
            if let Some(glb_path) = glb {
                item.model = swap_equipment_glb_file(&mut conn, &assets, &item.asset.id, &glb_path)?;
            }
            println!("{}", serde_json::to_string_pretty(&item)?);
        }
        Commands::RigAsset {
            asset_id,
            x,
            y,
            z,
            sx,
            sy,
            sz,
            yaw,
            room,
            name,
            manufacturer,
            model,
            serial,
            install_date,
            warranty_expires,
            backup_protected,
            specs_json,
        } => {
            let mut conn = open_and_migrate(&db)?;
            let specs = match specs_json {
                Some(s) => Some(serde_json::from_str(&s)?),
                None => None,
            };
            let updated = rig_asset_internal(
                &mut conn,
                &asset_id,
                RigAssetPatch {
                    center_x: x,
                    center_y: y,
                    center_z: z,
                    size_x: sx,
                    size_y: sy,
                    size_z: sz,
                    yaw_deg: yaw,
                    pitch_deg: None,
                    roll_deg: None,
                    room_id: room,
                    backup_power_protected: backup_protected,
                    meta: UpdateAssetInput {
                        name,
                        manufacturer,
                        model_number: model,
                        serial_number: serial,
                        install_date,
                        warranty_expires,
                        specs,
                    },
                },
            )?;
            println!("{}", serde_json::to_string_pretty(&updated)?);
        }
        Commands::DeleteAsset { asset_id } => {
            let mut conn = open_and_migrate(&db)?;
            delete_equipment_asset(&mut conn, &asset_id)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({ "ok": true, "deleted": asset_id }))?
            );
        }
        Commands::AddRoute {
            from,
            to,
            domain,
            edge_type,
            label,
        } => {
            let mut conn = open_and_migrate(&db)?;
            let conn_rec = create_orthogonal_system_route(
                &mut conn,
                CreateSystemRouteInput {
                    source_asset_id: from,
                    target_asset_id: to,
                    domain,
                    edge_type,
                    label_notes: label,
                    route_ceiling_z: None,
                    waypoints: None,
                },
            )?;
            println!("{}", serde_json::to_string_pretty(&conn_rec)?);
        }
        Commands::AddPart {
            asset_id,
            role,
            name,
            part_number,
            manufacturer,
            interval_days,
        } => {
            let mut conn = open_and_migrate(&db)?;
            let part = add_asset_part(
                &mut conn,
                &asset_id,
                NewPartInput {
                    part_role: role,
                    part_name: name,
                    part_number,
                    manufacturer,
                    quantity_required: Some(1),
                    replacement_interval_days: interval_days,
                    next_due_at: None,
                    estimated_cost_usd: None,
                    notes: None,
                },
            )?;
            println!("{}", serde_json::to_string_pretty(&part)?);
        }
        Commands::AddMaintenance {
            asset_id,
            date,
            maintenance_type,
            summary,
            cost_usd,
        } => {
            let mut conn = open_and_migrate(&db)?;
            let rec = add_maintenance_record(
                &mut conn,
                &asset_id,
                NewMaintenanceInput {
                    performed_at: date,
                    maintenance_type,
                    summary,
                    performed_by: None,
                    cost_usd,
                    next_due_date: None,
                    notes: None,
                },
            )?;
            println!("{}", serde_json::to_string_pretty(&rec)?);
        }
        Commands::ApproveDetections {
            id,
            all,
            min_confidence,
        } => {
            let mut conn = open_and_migrate(&db)?;
            let mut approved = Vec::new();
            if let Some(det_id) = id {
                let item = approve_detection_and_mint_model(
                    &mut conn,
                    &assets,
                    &det_id,
                    ApproveDetectionInput::default(),
                )?;
                approved.push(item);
            } else if all {
                let pending = list_detections(&mut conn)?;
                for d in pending
                    .into_iter()
                    .filter(|d| d.review_status == "pending_review" && d.confidence >= min_confidence)
                {
                    let item = approve_detection_and_mint_model(
                        &mut conn,
                        &assets,
                        &d.id,
                        ApproveDetectionInput::default(),
                    )?;
                    approved.push(item);
                }
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "approved_count": approved.len(),
                    "assets": approved,
                }))?
            );
        }
        Commands::RejectDetection { detection_id } => {
            let mut conn = open_and_migrate(&db)?;
            reject_detection(&mut conn, &detection_id)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({ "ok": true, "rejected": detection_id }))?
            );
        }
        Commands::Ingest {
            package_dir,
            backend,
            model,
            max_frames,
        } => {
            let mut conn = open_and_migrate(&db)?;
            let vision_cfg = VisionConfig::from_env(&backend, model);
            let report = ingest_scpkg(&mut conn, &package_dir, &assets, &vision_cfg, max_frames).await?;
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        Commands::Export { out, no_compress } => {
            let mut conn = open_and_migrate(&db)?;
            let out_dir = out.unwrap_or_else(|| assets.join("sentinel_release.stwin"));
            let opts = StwinExportOptions {
                compress_glbs: !no_compress,
            };
            let manifest = export_stwin_bundle_with_options(&mut conn, &assets, &out_dir, &opts)?;
            println!("{}", serde_json::to_string_pretty(&manifest)?);
        }
        Commands::TestConnection {
            sentinel_url,
            token,
        } => {
            let res = test_sentinel_connection(&sentinel_url, token.as_deref()).await;
            println!("{}", serde_json::to_string_pretty(&res)?);
            if !res.ok {
                std::process::exit(1);
            }
        }
        Commands::Push {
            bundle_dir,
            sentinel_url,
            token,
        } => {
            let count = push_stwin_bundle(&bundle_dir, &sentinel_url, token.as_deref()).await?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": true,
                    "uploaded_files": count,
                    "sentinel_url": sentinel_url,
                }))?
            );
        }
        Commands::Serve { web_dist, port } => {
            run_server(db, assets, web_dist, port).await?;
        }
        Commands::Mcp => {
            run_mcp_stdio_server(db, assets).await?;
        }
        Commands::PanelOcr {
            photo_path,
            panel_asset,
            backend,
            model,
        } => {
            let vision_cfg = VisionConfig::from_env(&backend, model);
            let breakers = extract_panel_directory_from_photo(&vision_cfg, &photo_path).await?;
            let mut conn = open_and_migrate(&db)?;
            let minted = mint_breaker_nodes_for_panel(&mut conn, &panel_asset, &breakers)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": true,
                    "parsed_breakers": breakers.len(),
                    "minted_nodes": minted,
                    "panel_asset": panel_asset,
                    "model": vision_cfg.model,
                }))?
            );
        }
        Commands::Outage { backup } => {
            let mut conn = open_and_migrate(&db)?;
            let rep = simulate_power_outage(&mut conn, backup)?;
            println!("{}", serde_json::to_string_pretty(&rep)?);
        }
        Commands::Valve { valve_id } => {
            let mut conn = open_and_migrate(&db)?;
            let rep = trace_shutoff_valve_blast_radius(&mut conn, &valve_id)?;
            println!("{}", serde_json::to_string_pretty(&rep)?);
        }
        Commands::SwapGlb { asset_id, glb_path } => {
            let mut conn = open_and_migrate(&db)?;
            let mdl = swap_equipment_glb_file(&mut conn, &assets, &asset_id, &glb_path)?;
            println!("{}", serde_json::to_string_pretty(&mdl)?);
        }
        Commands::CropGlb {
            asset_id,
            obj_path,
            padding_m,
        } => {
            let mut conn = open_and_migrate(&db)?;
            let (mdl, tris) =
                crop_equipment_glb_from_obj(&mut conn, &assets, &asset_id, &obj_path, None, padding_m)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": true,
                    "cropped_triangles": tris,
                    "model": mdl,
                }))?
            );
        }
    }
    Ok(())
}
