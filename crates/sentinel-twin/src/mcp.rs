use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Value};

use crate::db::{
    add_asset_part, add_maintenance_record, approve_detection_and_mint_model,
    delete_equipment_asset, import_room_glb_file, list_detections, load_twin_scene,
    mint_manual_equipment, open_and_migrate, reject_detection, swap_equipment_glb_file,
    ApproveDetectionInput, NewMaintenanceInput, NewPartInput, UpdateAssetInput,
};
use crate::export::{export_stwin_bundle_with_options, test_sentinel_connection, StwinExportOptions};
use crate::graph::{
    create_orthogonal_system_route, simulate_power_outage, trace_shutoff_valve_blast_radius,
    CreateSystemRouteInput,
};
use crate::rig_plan::{
    apply_rig_plan, inspect_twin_workspace, rig_asset_internal, validate_twin_scene,
    RigAssetPatch, RigPlan,
};
use crate::taxonomy::PERTINENT_EQUIPMENT_TAXONOMY;

/// Returns the canonical list of all Command API & MCP tool definitions with JSON Schemas.
pub fn mcp_tools_list() -> Value {
    json!([
        {
            "name": "twin_inspect",
            "description": "Inspect complete digital twin workspace: floors, rooms, 3D equipment assets, system routes, pending AI detections, incoming iPhone .scpkg scans, and spatial validation.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "twin_validate",
            "description": "Validate 3D spatial integrity: missing .glb files, equipment OBB collisions (>5cm), floating/sunken floor assets, and out-of-room bounds.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "twin_apply_plan",
            "description": "Idempotently apply a full declarative house rigging plan (floors, Blender room .glb shells, equipment assets, poses, GLB swaps, parts, maintenance, and 3D routes).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "plan": { "type": "object", "description": "Inline RigPlan JSON object (floors, rooms, assets, routes)" },
                    "plan_path": { "type": "string", "description": "Optional path to a house_plan.json file on disk" }
                }
            }
        },
        {
            "name": "twin_rig_asset",
            "description": "Update an equipment asset's 3D pose (x,y,z), dimensions (sx,sy,sz), rotation (yaw), room assignment, UPS backup flag, or identity metadata.",
            "inputSchema": {
                "type": "object",
                "required": ["asset_id"],
                "properties": {
                    "asset_id": { "type": "string" },
                    "x": { "type": "number" }, "y": { "type": "number" }, "z": { "type": "number" },
                    "sx": { "type": "number" }, "sy": { "type": "number" }, "sz": { "type": "number" },
                    "yaw_deg": { "type": "number" },
                    "room_id": { "type": "string" },
                    "name": { "type": "string" },
                    "manufacturer": { "type": "string" },
                    "model_number": { "type": "string" },
                    "serial_number": { "type": "string" },
                    "install_date": { "type": "string" },
                    "warranty_expires": { "type": "string" },
                    "backup_power_protected": { "type": "boolean" },
                    "specs": { "type": "object" }
                }
            }
        },
        {
            "name": "twin_add_asset",
            "description": "Mint a new clickable 3D equipment asset (electrical_panel, water_heater, shutoff_valve, hvac_air_handler, network_rack, sump_pump, ev_charger, etc.).",
            "inputSchema": {
                "type": "object",
                "required": ["equipment_class", "x", "y", "z"],
                "properties": {
                    "equipment_class": { "type": "string" },
                    "name": { "type": "string" },
                    "room_id": { "type": "string" },
                    "x": { "type": "number" }, "y": { "type": "number" }, "z": { "type": "number" },
                    "glb_path": { "type": "string" }
                }
            }
        },
        {
            "name": "twin_delete_asset",
            "description": "Cleanly remove an equipment asset and its associated 3D model and graph edges.",
            "inputSchema": {
                "type": "object",
                "required": ["asset_id"],
                "properties": { "asset_id": { "type": "string" } }
            }
        },
        {
            "name": "twin_import_room",
            "description": "Import a Blender-authored room shell .glb file directly into the canonical scene.",
            "inputSchema": {
                "type": "object",
                "required": ["glb_path"],
                "properties": {
                    "glb_path": { "type": "string" },
                    "name": { "type": "string" },
                    "floor_id": { "type": "string" }
                }
            }
        },
        {
            "name": "twin_swap_glb",
            "description": "Tier-3 CAD/Blender swap: replace an equipment asset's mesh with a custom .glb file.",
            "inputSchema": {
                "type": "object",
                "required": ["asset_id", "glb_path"],
                "properties": {
                    "asset_id": { "type": "string" },
                    "glb_path": { "type": "string" }
                }
            }
        },
        {
            "name": "twin_add_route",
            "description": "Wire a physical 3D orthogonal electrical, plumbing, HVAC, network, or security route between two assets.",
            "inputSchema": {
                "type": "object",
                "required": ["from_asset_id", "to_asset_id", "domain", "edge_type"],
                "properties": {
                    "from_asset_id": { "type": "string" },
                    "to_asset_id": { "type": "string" },
                    "domain": { "type": "string", "enum": ["electrical", "plumbing", "hvac", "network", "security"] },
                    "edge_type": { "type": "string", "enum": ["powers", "feeds_water", "serves_hvac", "network_uplink", "monitors"] },
                    "label": { "type": "string" }
                }
            }
        },
        {
            "name": "twin_add_part",
            "description": "Add a replacement part or consumable (filter, anode rod, breaker, battery) to an asset's Service Page.",
            "inputSchema": {
                "type": "object",
                "required": ["asset_id", "part_role", "part_name"],
                "properties": {
                    "asset_id": { "type": "string" },
                    "part_role": { "type": "string" },
                    "part_name": { "type": "string" },
                    "part_number": { "type": "string" },
                    "manufacturer": { "type": "string" },
                    "replacement_interval_days": { "type": "integer" }
                }
            }
        },
        {
            "name": "twin_add_maintenance",
            "description": "Log a service or inspection event on an asset's Service Page.",
            "inputSchema": {
                "type": "object",
                "required": ["asset_id", "performed_at", "summary"],
                "properties": {
                    "asset_id": { "type": "string" },
                    "performed_at": { "type": "string" },
                    "maintenance_type": { "type": "string" },
                    "summary": { "type": "string" },
                    "cost_usd": { "type": "number" }
                }
            }
        },
        {
            "name": "twin_approve_detections",
            "description": "Approve pending Vision AI detections (single detection_id or all above min_confidence) and mint clickable 3D models.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "detection_id": { "type": "string" },
                    "all": { "type": "boolean" },
                    "min_confidence": { "type": "number" }
                }
            }
        },
        {
            "name": "twin_simulate_outage",
            "description": "Simulate a grid power outage across the home electrical graph with or without UPS/battery backup.",
            "inputSchema": {
                "type": "object",
                "properties": { "backup_active": { "type": "boolean" } }
            }
        },
        {
            "name": "twin_trace_valve",
            "description": "Trace downstream plumbing equipment isolated when a shutoff valve is closed.",
            "inputSchema": {
                "type": "object",
                "required": ["valve_id"],
                "properties": { "valve_id": { "type": "string" } }
            }
        },
        {
            "name": "twin_export_stwin",
            "description": "Export a self-contained, checksum-verified .stwin runtime bundle for Sentinel Core.",
            "inputSchema": {
                "type": "object",
                "properties": { "out_dir": { "type": "string" } }
            }
        },
        {
            "name": "twin_render_snapshot",
            "description": "Render an offscreen Metal PBR PNG snapshot of the current 3D twin via sentinel-studio --snapshot (zero GUI windows).",
            "inputSchema": {
                "type": "object",
                "required": ["out_png"],
                "properties": {
                    "out_png": { "type": "string" },
                    "yaw": { "type": "number" },
                    "pitch": { "type": "number" },
                    "zoom": { "type": "number" },
                    "solid_walls": { "type": "boolean" }
                }
            }
        },
        {
            "name": "twin_build_blender",
            "description": "Run headless Blender 4.1 (tools/blender_twin_builder.py) to generate .glb rooms, multi-part equipment .glb models, house_master.blend, and house_plan.json from a house_spec.json.",
            "inputSchema": {
                "type": "object",
                "required": ["spec_path", "out_dir"],
                "properties": {
                    "spec_path": { "type": "string" },
                    "out_dir": { "type": "string" },
                    "auto_apply": { "type": "boolean", "description": "If true, immediately apply the generated house_plan.json" }
                }
            }
        },
        {
            "name": "twin_test_connection",
            "description": "Test connectivity and latency to a Sentinel Core server (/api/v1/health + /api/v1/twin/health).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "sentinel_url": { "type": "string" },
                    "token": { "type": "string" }
                }
            }
        }
    ])
}

/// Unified Command Dispatcher shared by HTTP `POST /api/v1/twin/command` and stdio MCP `tools/call`.
pub async fn execute_twin_command(
    db_path: &Path,
    assets_dir: &Path,
    command: &str,
    params: &Value,
) -> Result<Value, String> {
    let norm = command.strip_prefix("twin_").unwrap_or(command);

    match norm {
        "inspect" => {
            let mut conn = open_and_migrate(db_path)?;
            let rep = inspect_twin_workspace(&mut conn, assets_dir)?;
            serde_json::to_value(rep).map_err(|e| e.to_string())
        }
        "validate" => {
            let mut conn = open_and_migrate(db_path)?;
            let rep = validate_twin_scene(&mut conn, assets_dir)?;
            serde_json::to_value(rep).map_err(|e| e.to_string())
        }
        "apply_plan" => {
            let mut conn = open_and_migrate(db_path)?;
            let (plan, base_dir): (RigPlan, Option<PathBuf>) =
                if let Some(p) = params.get("plan_path").and_then(|v| v.as_str()) {
                    let path = PathBuf::from(p);
                    let txt = std::fs::read_to_string(&path)
                        .map_err(|e| format!("read plan_path {p}: {e}"))?;
                    let parsed: RigPlan =
                        serde_json::from_str(&txt).map_err(|e| format!("parse plan json: {e}"))?;
                    (parsed, path.parent().map(|d| d.to_path_buf()))
                } else if let Some(inline) = params.get("plan") {
                    let parsed: RigPlan = serde_json::from_value(inline.clone())
                        .map_err(|e| format!("parse inline plan: {e}"))?;
                    (parsed, Some(assets_dir.to_path_buf()))
                } else {
                    let parsed: RigPlan = serde_json::from_value(params.clone())
                        .map_err(|e| format!("expected 'plan' object or 'plan_path': {e}"))?;
                    (parsed, Some(assets_dir.to_path_buf()))
                };
            let rep = apply_rig_plan(&mut conn, assets_dir, &plan, base_dir.as_deref())?;
            serde_json::to_value(rep).map_err(|e| e.to_string())
        }
        "rig_asset" => {
            let asset_id = params
                .get("asset_id")
                .and_then(|v| v.as_str())
                .ok_or("missing required 'asset_id'")?;
            let mut conn = open_and_migrate(db_path)?;
            let patch = RigAssetPatch {
                center_x: params.get("x").and_then(|v| v.as_f64()),
                center_y: params.get("y").and_then(|v| v.as_f64()),
                center_z: params.get("z").and_then(|v| v.as_f64()),
                size_x: params.get("sx").and_then(|v| v.as_f64()),
                size_y: params.get("sy").and_then(|v| v.as_f64()),
                size_z: params.get("sz").and_then(|v| v.as_f64()),
                yaw_deg: params.get("yaw_deg").or_else(|| params.get("yaw")).and_then(|v| v.as_f64()),
                pitch_deg: params.get("pitch_deg").and_then(|v| v.as_f64()),
                roll_deg: params.get("roll_deg").and_then(|v| v.as_f64()),
                room_id: params.get("room_id").and_then(|v| v.as_str()).map(String::from),
                backup_power_protected: params.get("backup_power_protected").and_then(|v| v.as_bool()),
                meta: UpdateAssetInput {
                    name: params.get("name").and_then(|v| v.as_str()).map(String::from),
                    manufacturer: params.get("manufacturer").and_then(|v| v.as_str()).map(String::from),
                    model_number: params.get("model_number").and_then(|v| v.as_str()).map(String::from),
                    serial_number: params.get("serial_number").and_then(|v| v.as_str()).map(String::from),
                    install_date: params.get("install_date").and_then(|v| v.as_str()).map(String::from),
                    warranty_expires: params.get("warranty_expires").and_then(|v| v.as_str()).map(String::from),
                    specs: params.get("specs").cloned(),
                },
            };
            let mdl = rig_asset_internal(&mut conn, asset_id, patch)?;
            serde_json::to_value(mdl).map_err(|e| e.to_string())
        }
        "add_asset" => {
            let eq_class = params
                .get("equipment_class")
                .and_then(|v| v.as_str())
                .ok_or("missing required 'equipment_class'")?;
            let x = params.get("x").and_then(|v| v.as_f64()).unwrap_or(1.0);
            let y = params.get("y").and_then(|v| v.as_f64()).unwrap_or(1.0);
            let z = params.get("z").and_then(|v| v.as_f64()).unwrap_or(0.5);
            let name = params.get("name").and_then(|v| v.as_str());
            let room_id = params.get("room_id").and_then(|v| v.as_str()).map(String::from);
            let mut conn = open_and_migrate(db_path)?;
            let mut item = mint_manual_equipment(&mut conn, assets_dir, eq_class, name, [x, y, z], room_id)?;
            if let Some(glb) = params.get("glb_path").and_then(|v| v.as_str()) {
                item.model = swap_equipment_glb_file(&mut conn, assets_dir, &item.asset.id, Path::new(glb))?;
            }
            serde_json::to_value(item).map_err(|e| e.to_string())
        }
        "delete_asset" => {
            let asset_id = params
                .get("asset_id")
                .and_then(|v| v.as_str())
                .ok_or("missing required 'asset_id'")?;
            let mut conn = open_and_migrate(db_path)?;
            delete_equipment_asset(&mut conn, asset_id)?;
            Ok(json!({ "ok": true, "deleted": asset_id }))
        }
        "import_room" => {
            let glb_path = params
                .get("glb_path")
                .and_then(|v| v.as_str())
                .ok_or("missing required 'glb_path'")?;
            let name = params.get("name").and_then(|v| v.as_str());
            let floor_id = params.get("floor_id").and_then(|v| v.as_str());
            let mut conn = open_and_migrate(db_path)?;
            let elem = import_room_glb_file(&mut conn, assets_dir, Path::new(glb_path), name, floor_id)?;
            serde_json::to_value(elem).map_err(|e| e.to_string())
        }
        "swap_glb" => {
            let asset_id = params
                .get("asset_id")
                .and_then(|v| v.as_str())
                .ok_or("missing required 'asset_id'")?;
            let glb_path = params
                .get("glb_path")
                .and_then(|v| v.as_str())
                .ok_or("missing required 'glb_path'")?;
            let mut conn = open_and_migrate(db_path)?;
            let mdl = swap_equipment_glb_file(&mut conn, assets_dir, asset_id, Path::new(glb_path))?;
            serde_json::to_value(mdl).map_err(|e| e.to_string())
        }
        "add_route" => {
            let from = params
                .get("from_asset_id")
                .or_else(|| params.get("source_asset_id"))
                .and_then(|v| v.as_str())
                .ok_or("missing required 'from_asset_id'")?;
            let to = params
                .get("to_asset_id")
                .or_else(|| params.get("target_asset_id"))
                .and_then(|v| v.as_str())
                .ok_or("missing required 'to_asset_id'")?;
            let domain = params
                .get("domain")
                .and_then(|v| v.as_str())
                .ok_or("missing required 'domain'")?;
            let edge_type = params
                .get("edge_type")
                .and_then(|v| v.as_str())
                .ok_or("missing required 'edge_type'")?;
            let label = params.get("label").and_then(|v| v.as_str()).map(String::from);
            let mut conn = open_and_migrate(db_path)?;
            let edge = create_orthogonal_system_route(
                &mut conn,
                CreateSystemRouteInput {
                    source_asset_id: from.into(),
                    target_asset_id: to.into(),
                    domain: domain.into(),
                    edge_type: edge_type.into(),
                    label_notes: label,
                    route_ceiling_z: None,
                    waypoints: params
                        .get("waypoints")
                        .and_then(|v| serde_json::from_value::<Vec<[f64; 3]>>(v.clone()).ok()),
                },
            )?;
            serde_json::to_value(edge).map_err(|e| e.to_string())
        }
        "add_part" => {
            let asset_id = params
                .get("asset_id")
                .and_then(|v| v.as_str())
                .ok_or("missing required 'asset_id'")?;
            let part_role = params
                .get("part_role")
                .and_then(|v| v.as_str())
                .ok_or("missing required 'part_role'")?;
            let part_name = params
                .get("part_name")
                .and_then(|v| v.as_str())
                .ok_or("missing required 'part_name'")?;
            let mut conn = open_and_migrate(db_path)?;
            let part = add_asset_part(
                &mut conn,
                asset_id,
                NewPartInput {
                    part_role: part_role.into(),
                    part_name: part_name.into(),
                    part_number: params.get("part_number").and_then(|v| v.as_str()).map(String::from),
                    manufacturer: params.get("manufacturer").and_then(|v| v.as_str()).map(String::from),
                    quantity_required: params.get("quantity_required").and_then(|v| v.as_i64()).map(|n| n as i32),
                    replacement_interval_days: params
                        .get("replacement_interval_days")
                        .and_then(|v| v.as_i64())
                        .map(|n| n as i32),
                    next_due_at: None,
                    estimated_cost_usd: params.get("estimated_cost_usd").and_then(|v| v.as_f64()),
                    notes: params.get("notes").and_then(|v| v.as_str()).map(String::from),
                },
            )?;
            serde_json::to_value(part).map_err(|e| e.to_string())
        }
        "add_maintenance" => {
            let asset_id = params
                .get("asset_id")
                .and_then(|v| v.as_str())
                .ok_or("missing required 'asset_id'")?;
            let performed_at = params
                .get("performed_at")
                .and_then(|v| v.as_str())
                .ok_or("missing required 'performed_at'")?;
            let summary = params
                .get("summary")
                .and_then(|v| v.as_str())
                .ok_or("missing required 'summary'")?;
            let maintenance_type = params
                .get("maintenance_type")
                .and_then(|v| v.as_str())
                .unwrap_or("inspection");
            let mut conn = open_and_migrate(db_path)?;
            let rec = add_maintenance_record(
                &mut conn,
                asset_id,
                NewMaintenanceInput {
                    performed_at: performed_at.into(),
                    maintenance_type: maintenance_type.into(),
                    summary: summary.into(),
                    performed_by: params.get("performed_by").and_then(|v| v.as_str()).map(String::from),
                    cost_usd: params.get("cost_usd").and_then(|v| v.as_f64()),
                    next_due_date: params.get("next_due_date").and_then(|v| v.as_str()).map(String::from),
                    notes: params.get("notes").and_then(|v| v.as_str()).map(String::from),
                },
            )?;
            serde_json::to_value(rec).map_err(|e| e.to_string())
        }
        "approve_detections" | "approve_detection" => {
            let mut conn = open_and_migrate(db_path)?;
            let mut approved = Vec::new();
            if let Some(det_id) = params.get("detection_id").and_then(|v| v.as_str()) {
                let item = approve_detection_and_mint_model(
                    &mut conn,
                    assets_dir,
                    det_id,
                    ApproveDetectionInput::default(),
                )?;
                approved.push(item);
            } else if params.get("all").and_then(|v| v.as_bool()).unwrap_or(false) {
                let min_conf = params
                    .get("min_confidence")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.70);
                let pending = list_detections(&mut conn)?;
                for d in pending
                    .into_iter()
                    .filter(|d| d.review_status == "pending_review" && d.confidence >= min_conf)
                {
                    let item = approve_detection_and_mint_model(
                        &mut conn,
                        assets_dir,
                        &d.id,
                        ApproveDetectionInput::default(),
                    )?;
                    approved.push(item);
                }
            } else {
                return Err("provide 'detection_id' or 'all': true".into());
            }
            Ok(json!({ "approved_count": approved.len(), "assets": approved }))
        }
        "reject_detection" => {
            let det_id = params
                .get("detection_id")
                .and_then(|v| v.as_str())
                .ok_or("missing required 'detection_id'")?;
            let mut conn = open_and_migrate(db_path)?;
            reject_detection(&mut conn, det_id)?;
            Ok(json!({ "ok": true, "rejected": det_id }))
        }
        "simulate_outage" => {
            let backup = params
                .get("backup_active")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let mut conn = open_and_migrate(db_path)?;
            let rep = simulate_power_outage(&mut conn, backup)?;
            serde_json::to_value(rep).map_err(|e| e.to_string())
        }
        "trace_valve" => {
            let valve_id = params
                .get("valve_id")
                .and_then(|v| v.as_str())
                .ok_or("missing required 'valve_id'")?;
            let mut conn = open_and_migrate(db_path)?;
            let rep = trace_shutoff_valve_blast_radius(&mut conn, valve_id)?;
            serde_json::to_value(rep).map_err(|e| e.to_string())
        }
        "export_stwin" => {
            let out_dir = params
                .get("out_dir")
                .and_then(|v| v.as_str())
                .map(PathBuf::from)
                .unwrap_or_else(|| assets_dir.join("sentinel_release.stwin"));
            let compress_glbs = params
                .get("compress")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let mut conn = open_and_migrate(db_path)?;
            let manifest = export_stwin_bundle_with_options(
                &mut conn,
                assets_dir,
                &out_dir,
                &StwinExportOptions { compress_glbs },
            )?;
            serde_json::to_value(manifest).map_err(|e| e.to_string())
        }
        "test_connection" => {
            let url = params
                .get("sentinel_url")
                .and_then(|v| v.as_str())
                .unwrap_or("https://sentinel.local");
            let token = params.get("token").and_then(|v| v.as_str());
            let res = test_sentinel_connection(url, token).await;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "render_snapshot" => {
            let out_png = params
                .get("out_png")
                .and_then(|v| v.as_str())
                .ok_or("missing required 'out_png'")?;
            let yaw = params.get("yaw").and_then(|v| v.as_f64()).unwrap_or(-28.0);
            let pitch = params.get("pitch").and_then(|v| v.as_f64()).unwrap_or(36.0);
            let zoom = params.get("zoom").and_then(|v| v.as_f64()).unwrap_or(1.05);
            let solid = params.get("solid_walls").and_then(|v| v.as_bool()).unwrap_or(false);

            let studio_bin = resolve_studio_binary();
            let mut cmd = Command::new(&studio_bin);
            cmd.args([
                "--db",
                &db_path.to_string_lossy(),
                "--assets",
                &assets_dir.to_string_lossy(),
                "--snapshot",
                out_png,
                "--yaw",
                &format!("{yaw}"),
                "--pitch",
                &format!("{pitch}"),
                "--zoom",
                &format!("{zoom}"),
            ]);
            if solid {
                cmd.arg("--solid-walls");
            }
            let out = cmd
                .output()
                .map_err(|e| format!("failed to launch {}: {e}", studio_bin.display()))?;
            if !out.status.success() {
                return Err(format!(
                    "snapshot failed: {}",
                    String::from_utf8_lossy(&out.stderr)
                ));
            }
            let stdout = String::from_utf8_lossy(&out.stdout);
            serde_json::from_str(stdout.trim()).or_else(|_| Ok(json!({ "ok": true, "snapshot": out_png })))
        }
        "build_blender" => {
            let spec_path = params
                .get("spec_path")
                .and_then(|v| v.as_str())
                .ok_or("missing required 'spec_path'")?;
            let out_dir = params
                .get("out_dir")
                .and_then(|v| v.as_str())
                .ok_or("missing required 'out_dir'")?;
            let auto_apply = params.get("auto_apply").and_then(|v| v.as_bool()).unwrap_or(false);
            let blender_bin = Path::new("/Applications/Blender.app/Contents/MacOS/Blender");
            if !blender_bin.is_file() {
                return Err("Blender not found at /Applications/Blender.app/Contents/MacOS/Blender".into());
            }
            let script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../tools/blender_twin_builder.py");
            let out = Command::new(blender_bin)
                .args([
                    "--background",
                    "--python",
                    &script.to_string_lossy(),
                    "--",
                    "house-from-spec",
                    "--spec",
                    spec_path,
                    "--out-dir",
                    out_dir,
                ])
                .output()
                .map_err(|e| format!("failed to invoke Blender: {e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "Blender build failed: {}",
                    String::from_utf8_lossy(&out.stderr)
                ));
            }
            let plan_path = PathBuf::from(out_dir).join("house_plan.json");
            let mut result = json!({
                "ok": true,
                "out_dir": out_dir,
                "master_blend": PathBuf::from(out_dir).join("house_master.blend"),
                "house_plan_json": plan_path,
            });
            if auto_apply && plan_path.is_file() {
                let txt = std::fs::read_to_string(&plan_path).map_err(|e| e.to_string())?;
                let plan: RigPlan = serde_json::from_str(&txt).map_err(|e| e.to_string())?;
                let mut conn = open_and_migrate(db_path)?;
                let applied = apply_rig_plan(&mut conn, assets_dir, &plan, plan_path.parent())?;
                result["applied"] = serde_json::to_value(applied).unwrap_or(Value::Null);
            }
            Ok(result)
        }
        other => Err(format!(
            "Unknown command '{other}'. Call GET /api/v1/twin/commands or MCP tools/list for available commands."
        )),
    }
}

fn resolve_studio_binary() -> PathBuf {
    if let Ok(home) = std::env::var("HOME") {
        let cargo_bin = PathBuf::from(home).join(".cargo/bin/sentinel-studio");
        if cargo_bin.is_file() {
            return cargo_bin;
        }
    }
    let app_bin = PathBuf::from("/Applications/Sentinel Studio.app/Contents/MacOS/sentinel-studio");
    if app_bin.is_file() {
        return app_bin;
    }
    PathBuf::from("sentinel-studio")
}

// ============================================================================
// Native Model Context Protocol (MCP 2024-11-05) Stdio JSON-RPC 2.0 Server
// ============================================================================

pub async fn run_mcp_stdio_server(db_path: PathBuf, assets_dir: PathBuf) -> Result<(), String> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();

    for line_res in stdin.lock().lines() {
        let line = match line_res {
            Ok(l) => l,
            Err(e) => return Err(format!("stdin read error: {e}")),
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("Parse error: {e}") }
                });
                let _ = writeln!(out, "{err_resp}");
                let _ = out.flush();
                continue;
            }
        };

        let id = req.get("id").cloned();
        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

        // JSON-RPC notifications have no `id` and expect no reply
        if id.is_none() || method == "notifications/initialized" {
            continue;
        }
        let req_id = id.unwrap();

        let response = match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {
                        "tools": { "listChanged": false },
                        "resources": { "subscribe": false, "listChanged": false }
                    },
                    "serverInfo": {
                        "name": "sentinel-twin",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }
            }),
            "ping" => json!({ "jsonrpc": "2.0", "id": req_id, "result": {} }),
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": { "tools": mcp_tools_list() }
            }),
            "tools/call" => {
                let tool_name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                match execute_twin_command(&db_path, &assets_dir, tool_name, &args).await {
                    Ok(val) => json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "result": {
                            "content": [{
                                "type": "text",
                                "text": serde_json::to_string_pretty(&val).unwrap_or_else(|_| val.to_string())
                            }],
                            "isError": false
                        }
                    }),
                    Err(msg) => json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "result": {
                            "content": [{ "type": "text", "text": msg }],
                            "isError": true
                        }
                    }),
                }
            }
            "resources/list" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "resources": [
                        {
                            "uri": "sentinel://twin/scene",
                            "name": "Canonical 3D Scene",
                            "description": "Live floors, rooms, 3D equipment models, and routes",
                            "mimeType": "application/json"
                        },
                        {
                            "uri": "sentinel://twin/validation",
                            "name": "Spatial Validation Report",
                            "description": "Live overlap, floor-contact, bounds, and GLB checks",
                            "mimeType": "application/json"
                        },
                        {
                            "uri": "sentinel://twin/taxonomy",
                            "name": "Equipment Taxonomy",
                            "description": "Supported pertinent residential equipment classes",
                            "mimeType": "application/json"
                        }
                    ]
                }
            }),
            "resources/read" => {
                let uri = params.get("uri").and_then(|v| v.as_str()).unwrap_or("");
                let content_res: Result<Value, String> = match uri {
                    "sentinel://twin/scene" => open_and_migrate(&db_path)
                        .and_then(|mut c| load_twin_scene(&mut c, &assets_dir))
                        .and_then(|s| serde_json::to_value(s).map_err(|e| e.to_string())),
                    "sentinel://twin/validation" => open_and_migrate(&db_path)
                        .and_then(|mut c| validate_twin_scene(&mut c, &assets_dir))
                        .and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string())),
                    "sentinel://twin/taxonomy" => {
                        Ok(json!({ "equipment_classes": PERTINENT_EQUIPMENT_TAXONOMY }))
                    }
                    _ => Err(format!("Unknown resource URI: {uri}")),
                };
                match content_res {
                    Ok(val) => json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "result": {
                            "contents": [{
                                "uri": uri,
                                "mimeType": "application/json",
                                "text": serde_json::to_string_pretty(&val).unwrap_or_default()
                            }]
                        }
                    }),
                    Err(msg) => json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "error": { "code": -32602, "message": msg }
                    }),
                }
            }
            _ => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "error": { "code": -32601, "message": format!("Method not found: {method}") }
            }),
        };

        writeln!(out, "{response}").map_err(|e| format!("stdout write error: {e}"))?;
        out.flush().map_err(|e| format!("stdout flush error: {e}"))?;
    }

    Ok(())
}
