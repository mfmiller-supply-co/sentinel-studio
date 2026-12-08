use std::collections::HashMap;
use std::path::Path;

use chrono::Utc;
use diesel::connection::SimpleConnection;
use diesel::prelude::*;
use diesel::sqlite::SqliteConnection;
use diesel_migrations::{embed_migrations, EmbeddedMigrations, MigrationHarness};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::glb_builder::{
    crop_obj_to_equipment_glb, generate_procedural_equipment_glb, EquipmentGlbMetadata,
};
use crate::lidar_lift::Obb3D;
use crate::models::*;
use crate::schema::*;
use crate::taxonomy::lookup_equipment;

pub const MIGRATIONS: EmbeddedMigrations = embed_migrations!("../../schemas/migrations");

pub fn open_and_migrate(db_path: &Path) -> Result<SqliteConnection, String> {
    if let Some(parent) = db_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create db dir: {e}"))?;
        }
    }
    let db_url = db_path.to_string_lossy().to_string();
    let mut conn = SqliteConnection::establish(&db_url)
        .map_err(|e| format!("failed to open sqlite db {db_url}: {e}"))?;
    conn.batch_execute("PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL;")
        .map_err(|e| format!("pragma error: {e}"))?;
    conn.run_pending_migrations(MIGRATIONS)
        .map_err(|e| format!("diesel migration error: {e}"))?;
    Ok(conn)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

pub fn now_utc() -> String {
    Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

pub fn load_twin_scene(conn: &mut SqliteConnection, assets_dir: &Path) -> Result<TwinSceneResponse, String> {
    let floors: Vec<SpatialElement> = spatial_elements::table
        .filter(spatial_elements::element_type.eq("floor"))
        .order(spatial_elements::origin_z.asc())
        .select(SpatialElement::as_select())
        .load(conn)
        .map_err(|e| format!("load floors: {e}"))?;

    let rooms: Vec<SpatialElement> = spatial_elements::table
        .filter(spatial_elements::element_type.eq("room"))
        .order((spatial_elements::origin_z.asc(), spatial_elements::name.asc()))
        .select(SpatialElement::as_select())
        .load(conn)
        .map_err(|e| format!("load rooms: {e}"))?;

    let room_name_map: HashMap<String, String> = rooms
        .iter()
        .map(|r| (r.id.clone(), r.name.clone()))
        .collect();

    let mut room_shells: Vec<RoomShellDescriptor> = Vec::new();
    for r in &rooms {
        if let Some(ref key) = r.glb_chunk_key {
            let rel = if key.ends_with(".glb") {
                key.clone()
            } else {
                format!("rooms/{key}.glb")
            };
            if assets_dir.join(&rel).is_file() {
                room_shells.push(RoomShellDescriptor {
                    room_id: r.id.clone(),
                    floor_id: r.parent_id.clone(),
                    name: r.name.clone(),
                    glb_url: format!("/assets/{rel}"),
                });
            }
        }
    }

    let models_list: Vec<Equipment3DModel> = equipment_3d_models::table
        .select(Equipment3DModel::as_select())
        .load(conn)
        .map_err(|e| format!("load equipment_3d_models: {e}"))?;

    let assets_list: Vec<PhysicalAsset> = physical_assets::table
        .select(PhysicalAsset::as_select())
        .load(conn)
        .map_err(|e| format!("load physical_assets: {e}"))?;
    let asset_map: HashMap<String, PhysicalAsset> =
        assets_list.into_iter().map(|a| (a.id.clone(), a)).collect();

    let provs: Vec<ProvenanceRecord> = provenance_records::table
        .select(ProvenanceRecord::as_select())
        .load(conn)
        .map_err(|e| format!("load provenance_records: {e}"))?;
    let prov_tier: HashMap<String, String> = provs
        .into_iter()
        .map(|p| (p.id, p.verification_tier))
        .collect();

    let bindings: Vec<DeviceSpatialBinding> = device_spatial_bindings::table
        .select(DeviceSpatialBinding::as_select())
        .load(conn)
        .map_err(|e| format!("load device_spatial_bindings: {e}"))?;
    let device_by_asset: HashMap<String, String> = bindings
        .into_iter()
        .filter_map(|b| b.physical_asset_id.map(|aid| (aid, b.sentinel_device_id)))
        .collect();

    let mut equipment: Vec<SceneEquipmentItem> = Vec::new();
    for mdl in models_list {
        if let Some(asset) = asset_map.get(&mdl.physical_asset_id) {
            let tier = prov_tier
                .get(&mdl.provenance_id)
                .cloned()
                .unwrap_or_else(|| "measured".to_string());
            let rname = asset
                .room_id
                .as_ref()
                .and_then(|rid| room_name_map.get(rid))
                .cloned();
            let dev_id = device_by_asset.get(&asset.id).cloned();
            equipment.push(SceneEquipmentItem {
                model: mdl,
                asset: asset.clone(),
                verification_tier: tier,
                room_name: rname,
                sentinel_device_id: dev_id,
            });
        }
    }

    // Build 3D system connection polylines
    let nodes: Vec<SystemNode> = system_nodes::table
        .select(SystemNode::as_select())
        .load(conn)
        .map_err(|e| format!("load system_nodes: {e}"))?;
    let node_map: HashMap<String, SystemNode> =
        nodes.into_iter().map(|n| (n.id.clone(), n)).collect();

    let edges: Vec<SystemEdge> = system_edges::table
        .select(SystemEdge::as_select())
        .load(conn)
        .map_err(|e| format!("load system_edges: {e}"))?;

    let mut connections: Vec<SceneConnectionPolyline> = Vec::new();
    for e in edges {
        let pts: Vec<[f64; 3]> = e
            .routing_polyline_json
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        if pts.len() < 2 {
            continue;
        }
        let src = node_map.get(&e.source_node_id);
        let dst = node_map.get(&e.target_node_id);
        let attrs_val: serde_json::Value = serde_json::from_str(&e.properties_json).unwrap_or_default();
        let label_txt = attrs_val
            .get("label")
            .or_else(|| attrs_val.get("notes"))
            .and_then(|v| v.as_str())
            .map(String::from);
        let lower_lbl = label_txt.as_deref().unwrap_or("").to_lowercase();
        let breaker_slot = attrs_val
            .get("breaker_slot")
            .and_then(|v| v.as_str())
            .map(String::from)
            .or_else(|| {
                // Parse e.g. "Breakers 1/3 ..." or "Breaker 34 ..." or "Sub 2/4 ..."
                for prefix in ["breakers ", "breaker ", "sub "] {
                    if let Some(idx) = lower_lbl.find(prefix) {
                        let rest = &label_txt.as_deref().unwrap_or("")[idx + prefix.len()..];
                        let tok = rest.split_whitespace().next().unwrap_or("").trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '/');
                        if !tok.is_empty() {
                            return Some(tok.to_string());
                        }
                    }
                }
                None
            });
        let cable_type = attrs_val
            .get("cable_type")
            .and_then(|v| v.as_str())
            .map(String::from)
            .or_else(|| {
                if lower_lbl.contains("6/3") || lower_lbl.contains("50a") {
                    Some("6/3_black".into())
                } else if lower_lbl.contains("10/3") {
                    Some("10/3_pink".into())
                } else if lower_lbl.contains("10/2") || lower_lbl.contains("30a") {
                    Some("10/2_orange".into())
                } else if lower_lbl.contains("12/2") || lower_lbl.contains("20a") {
                    Some("12/2_yellow".into())
                } else if lower_lbl.contains("14/2") || lower_lbl.contains("15a") {
                    Some("14/2_white".into())
                } else if lower_lbl.contains("cat6") || lower_lbl.contains("poe") || e.domain == "networking" {
                    Some("cat6a_blue".into())
                } else {
                    None
                }
            });
        let amperage = attrs_val
            .get("amperage")
            .and_then(|v| v.as_u64())
            .map(|n| n as u32)
            .or_else(|| match cable_type.as_deref() {
                Some("6/3_black") => Some(50),
                Some("10/2_orange") | Some("10/3_pink") => Some(30),
                Some("12/2_yellow") => Some(20),
                Some("14/2_white") => Some(15),
                _ => None,
            });
        connections.push(SceneConnectionPolyline {
            edge_id: e.id,
            domain: e.domain,
            edge_type: e.edge_type,
            label: label_txt,
            breaker_slot,
            cable_type,
            amperage,
            source_node_id: e.source_node_id,
            source_label: src.map(|n| n.label.clone()).unwrap_or_default(),
            source_asset_id: src.and_then(|n| n.physical_asset_id.clone()),
            target_node_id: e.target_node_id,
            target_label: dst.map(|n| n.label.clone()).unwrap_or_default(),
            target_asset_id: dst.and_then(|n| n.physical_asset_id.clone()),
            verification_tier: prov_tier
                .get(&e.provenance_id)
                .cloned()
                .unwrap_or_else(|| "documented".to_string()),
            points_bldg_z_up: pts,
        });
    }

    let pending_count: i64 = equipment_detection_queue::table
        .filter(equipment_detection_queue::review_status.eq("pending_review"))
        .count()
        .get_result(conn)
        .unwrap_or(0);

    Ok(TwinSceneResponse {
        floors,
        rooms,
        room_shells,
        equipment,
        connections,
        pending_detections_count: pending_count as usize,
    })
}

pub fn load_asset_service_page(
    conn: &mut SqliteConnection,
    asset_id: &str,
) -> Result<AssetServicePageResponse, String> {
    let asset: PhysicalAsset = physical_assets::table
        .filter(physical_assets::id.eq(asset_id))
        .select(PhysicalAsset::as_select())
        .first(conn)
        .map_err(|e| format!("asset '{asset_id}' not found: {e}"))?;

    let specs: Value = serde_json::from_str(&asset.specs_json).unwrap_or_else(|_| json!({}));

    let provenance: ProvenanceRecord = provenance_records::table
        .filter(provenance_records::id.eq(&asset.provenance_id))
        .select(ProvenanceRecord::as_select())
        .first(conn)
        .map_err(|e| format!("provenance not found: {e}"))?;

    let room: Option<SpatialElement> = match asset.room_id.as_deref() {
        Some(rid) => spatial_elements::table
            .filter(spatial_elements::id.eq(rid))
            .select(SpatialElement::as_select())
            .first(conn)
            .optional()
            .map_err(|e| format!("load room: {e}"))?,
        None => None,
    };

    let model_3d: Option<Equipment3DModel> = equipment_3d_models::table
        .filter(equipment_3d_models::physical_asset_id.eq(asset_id))
        .select(Equipment3DModel::as_select())
        .first(conn)
        .optional()
        .map_err(|e| format!("load model_3d: {e}"))?;

    let device_binding: Option<DeviceSpatialBinding> = device_spatial_bindings::table
        .filter(device_spatial_bindings::physical_asset_id.eq(asset_id))
        .select(DeviceSpatialBinding::as_select())
        .first(conn)
        .optional()
        .map_err(|e| format!("load device_binding: {e}"))?;

    // Resolve upstream & downstream infrastructure connections via system_nodes + system_edges
    let asset_nodes: Vec<SystemNode> = system_nodes::table
        .filter(system_nodes::physical_asset_id.eq(asset_id))
        .select(SystemNode::as_select())
        .load(conn)
        .map_err(|e| format!("load asset system_nodes: {e}"))?;
    let my_node_ids: Vec<String> = asset_nodes.iter().map(|n| n.id.clone()).collect();

    let all_nodes: HashMap<String, SystemNode> = system_nodes::table
        .select(SystemNode::as_select())
        .load(conn)
        .map_err(|e| format!("load all system_nodes: {e}"))?
        .into_iter()
        .map(|n| (n.id.clone(), n))
        .collect();

    let prov_tier: HashMap<String, String> = provenance_records::table
        .select((provenance_records::id, provenance_records::verification_tier))
        .load::<(String, String)>(conn)
        .unwrap_or_default()
        .into_iter()
        .collect();

    let mut connections: Vec<SystemConnectionDetail> = Vec::new();
    if !my_node_ids.is_empty() {
        let edges: Vec<SystemEdge> = system_edges::table
            .filter(
                system_edges::source_node_id
                    .eq_any(&my_node_ids)
                    .or(system_edges::target_node_id.eq_any(&my_node_ids)),
            )
            .select(SystemEdge::as_select())
            .load(conn)
            .map_err(|e| format!("load edges: {e}"))?;

        for e in edges {
            let is_outgoing = my_node_ids.contains(&e.source_node_id);
            let peer_id = if is_outgoing {
                &e.target_node_id
            } else {
                &e.source_node_id
            };
            if let Some(peer) = all_nodes.get(peer_id) {
                connections.push(SystemConnectionDetail {
                    edge_id: e.id,
                    direction: if is_outgoing {
                        "downstream".to_string()
                    } else {
                        "upstream".to_string()
                    },
                    domain: e.domain,
                    edge_type: e.edge_type,
                    peer_node_id: peer.id.clone(),
                    peer_node_type: peer.node_type.clone(),
                    peer_label: peer.label.clone(),
                    peer_asset_id: peer.physical_asset_id.clone(),
                    verification_tier: prov_tier
                        .get(&e.provenance_id)
                        .cloned()
                        .unwrap_or_else(|| "documented".to_string()),
                });
            }
        }
    }

    let parts: Vec<AssetPart> = asset_consumables_and_parts::table
        .filter(asset_consumables_and_parts::physical_asset_id.eq(asset_id))
        .order(asset_consumables_and_parts::next_due_at.asc())
        .select(AssetPart::as_select())
        .load(conn)
        .map_err(|e| format!("load parts: {e}"))?;

    let maintenance: Vec<MaintenanceRecord> = maintenance_records::table
        .filter(maintenance_records::physical_asset_id.eq(asset_id))
        .order(maintenance_records::performed_at.desc())
        .select(MaintenanceRecord::as_select())
        .load(conn)
        .map_err(|e| format!("load maintenance: {e}"))?;

    let doc_ids: Vec<String> = element_documents::table
        .filter(element_documents::physical_asset_id.eq(asset_id))
        .select(element_documents::document_id)
        .load(conn)
        .unwrap_or_default();

    let documents: Vec<MediaDocument> = if doc_ids.is_empty() {
        Vec::new()
    } else {
        media_documents::table
            .filter(media_documents::id.eq_any(&doc_ids))
            .select(MediaDocument::as_select())
            .load(conn)
            .unwrap_or_default()
    };

    Ok(AssetServicePageResponse {
        asset,
        specs,
        provenance,
        room,
        model_3d,
        device_binding,
        connections,
        parts,
        maintenance,
        documents,
    })
}

pub fn list_detections(conn: &mut SqliteConnection) -> Result<Vec<EquipmentDetection>, String> {
    equipment_detection_queue::table
        .order(equipment_detection_queue::created_at.desc())
        .select(EquipmentDetection::as_select())
        .load(conn)
        .map_err(|e| format!("list detections: {e}"))
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ApproveDetectionInput {
    pub name: Option<String>,
    pub equipment_class: Option<String>,
    pub room_id: Option<String>,
    pub manufacturer: Option<String>,
    pub model_number: Option<String>,
    pub serial_number: Option<String>,
    pub center: Option<[f64; 3]>,
    pub size: Option<[f64; 3]>,
    pub yaw_deg: Option<f64>,
    /// Optional: if set (or auto-discovered via `ocr_specs_json.matched_asset_id`), merges
    /// newly OCR'd nameplate details into an existing asset instead of duplicating it.
    pub update_existing_asset_id: Option<String>,
    /// Optional Blender Asset Studio prompt + Gemini key for AI mesh synthesis during minting.
    pub blender_prompt: Option<String>,
    pub gemini_api_key: Option<String>,
}

/// Approves a pending AI detection:
///   1. Mints permanent `provenance_records`, `spatial_elements`, `physical_assets`, and `system_nodes`
///   2. Generates its dimensionally exact clickable procedural `.glb` file on disk
///   3. Inserts `equipment_3d_models` with `/twin/assets/<id>` service route
///   4. Marks `equipment_detection_queue.review_status = 'approved'`
pub fn approve_detection_and_mint_model(
    conn: &mut SqliteConnection,
    assets_dir: &Path,
    detection_id: &str,
    input: ApproveDetectionInput,
) -> Result<SceneEquipmentItem, String> {
    let det: EquipmentDetection = equipment_detection_queue::table
        .filter(equipment_detection_queue::id.eq(detection_id))
        .select(EquipmentDetection::as_select())
        .first(conn)
        .map_err(|e| format!("detection '{detection_id}' not found: {e}"))?;

    let det_specs_val: Value = serde_json::from_str(&det.ocr_specs_json).unwrap_or_else(|_| json!({}));
    let matched_existing_id = input.update_existing_asset_id.clone().or_else(|| {
        det_specs_val
            .get("matched_asset_id")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    });

    // Fast path: if this detection reconciles an existing asset, merge newly read OCR specs into it!
    if let Some(existing_id) = matched_existing_id {
        if let Ok(existing_asset) = physical_assets::table
            .filter(physical_assets::id.eq(&existing_id))
            .select(PhysicalAsset::as_select())
            .first::<PhysicalAsset>(conn)
        {
            let ts = now_utc();
            let merged_mfr = input
                .manufacturer
                .clone()
                .or_else(|| det.ocr_manufacturer.clone())
                .or(existing_asset.manufacturer.clone());
            let merged_mdl = input
                .model_number
                .clone()
                .or_else(|| det.ocr_model_number.clone())
                .or(existing_asset.model_number.clone());
            let merged_ser = input
                .serial_number
                .clone()
                .or_else(|| det.ocr_serial_number.clone())
                .or(existing_asset.serial_number.clone());

            let mut base_specs: serde_json::Map<String, Value> =
                serde_json::from_str(&existing_asset.specs_json).unwrap_or_default();
            if let Some(obj) = det_specs_val.as_object() {
                for (k, v) in obj {
                    if k != "matched_asset_id" && k != "matched_asset_name" && !v.is_null() {
                        base_specs.insert(k.clone(), v.clone());
                    }
                }
            }
            if let Some(ref pkg) = det.source_package_id {
                base_specs.insert("last_verified_scan".to_string(), json!(pkg));
            }
            let merged_specs_str = Value::Object(base_specs).to_string();

            diesel::update(physical_assets::table.filter(physical_assets::id.eq(&existing_id)))
                .set((
                    physical_assets::manufacturer.eq(&merged_mfr),
                    physical_assets::model_number.eq(&merged_mdl),
                    physical_assets::serial_number.eq(&merged_ser),
                    physical_assets::specs_json.eq(&merged_specs_str),
                    physical_assets::updated_at.eq(&ts),
                ))
                .execute(conn)
                .map_err(|e| format!("merge existing asset: {e}"))?;

            diesel::update(
                equipment_detection_queue::table.filter(equipment_detection_queue::id.eq(detection_id)),
            )
            .set((
                equipment_detection_queue::review_status.eq("approved"),
                equipment_detection_queue::promoted_asset_id.eq(Some(existing_id.clone())),
                equipment_detection_queue::reviewed_at.eq(Some(ts)),
            ))
            .execute(conn)
            .map_err(|e| format!("mark reconciled detection: {e}"))?;

            let updated_asset: PhysicalAsset = physical_assets::table
                .filter(physical_assets::id.eq(&existing_id))
                .select(PhysicalAsset::as_select())
                .first(conn)
                .map_err(|e| format!("reload merged asset: {e}"))?;
            let model: Equipment3DModel = equipment_3d_models::table
                .filter(equipment_3d_models::physical_asset_id.eq(&existing_id))
                .select(Equipment3DModel::as_select())
                .first(conn)
                .map_err(|e| format!("reload merged model: {e}"))?;
            let room_name = updated_asset.room_id.as_ref().and_then(|rid| {
                spatial_elements::table
                    .filter(spatial_elements::id.eq(rid))
                    .select(spatial_elements::name)
                    .first::<String>(conn)
                    .ok()
            });
            return Ok(SceneEquipmentItem {
                model,
                asset: updated_asset,
                verification_tier: "measured".to_string(),
                room_name,
                sentinel_device_id: None,
            });
        }
    }

    let eq_class = input
        .equipment_class
        .unwrap_or_else(|| det.equipment_class.clone());
    let spec = lookup_equipment(&eq_class);
    let domain = spec.map(|s| s.domain).unwrap_or(&det.domain).to_string();
    let mount_type = spec.map(|s| s.default_mount_type).unwrap_or("wall").to_string();

    let name = input
        .name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| det.suggested_name.clone());

    let parsed_obb: Option<Obb3D> = det
        .obb_3d_json
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok());

    let default_sz = spec
        .map(|s| [s.default_size_m[0] as f64, s.default_size_m[1] as f64, s.default_size_m[2] as f64])
        .unwrap_or([0.45, 0.35, 0.65]);

    let center = input
        .center
        .or_else(|| parsed_obb.as_ref().map(|o| o.center))
        .unwrap_or([1.8, 1.5, default_sz[2] * 0.5]);
    let size = input
        .size
        .or_else(|| parsed_obb.as_ref().map(|o| o.size))
        .unwrap_or(default_sz);
    let yaw_deg = input
        .yaw_deg
        .or_else(|| parsed_obb.as_ref().map(|o| o.yaw_deg))
        .unwrap_or(0.0);

    let room_id = input
        .room_id
        .or_else(|| {
            det_specs_val
                .get("matched_room_id")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        })
        .or_else(|| {
            if let Some(ref hint) = det.room_hint {
                let h = hint.to_lowercase();
                let all_rooms: Vec<(String, String)> = spatial_elements::table
                    .filter(spatial_elements::element_type.eq("room"))
                    .select((spatial_elements::id, spatial_elements::name))
                    .load(conn)
                    .unwrap_or_default();
                all_rooms
                    .into_iter()
                    .find(|(id, nm)| {
                        let nl = nm.to_lowercase();
                        nl == h || nl.contains(&h) || h.contains(&nl) || id.to_lowercase().contains(&h)
                    })
                    .map(|(id, _)| id)
            } else {
                None
            }
        })
        .or_else(|| {
            spatial_elements::table
                .filter(spatial_elements::element_type.eq("room"))
                .select(spatial_elements::id)
                .first::<String>(conn)
                .ok()
        });

    let short = &uuid::Uuid::new_v4().to_string()[..8];
    let ts = now_utc();
    let prov_id = format!("prov_det_{short}");
    let elem_id = format!("el_{}_{short}", eq_class);
    let asset_id = format!("ast_{}_{short}", eq_class);
    let model_id = format!("mdl_{}_{short}", eq_class);
    let node_id = format!("nd_{}_{short}", eq_class);
    let service_route = format!("/twin/assets/{asset_id}");

    // Map equipment domain to valid spatial_elements.layer
    let spatial_layer = match domain.as_str() {
        "appliance" | "seasonal" | "furniture" => "architectural",
        other => other,
    };

    // 1. Mint high-detail Blender PBR .glb via headless Blender 4.1 (fallback to procedural Rust GLB)
    let models_dir = assets_dir.join("models");
    std::fs::create_dir_all(&models_dir).map_err(|e| format!("create models dir: {e}"))?;
    let glb_rel = format!("models/{asset_id}.glb");
    let glb_abs = assets_dir.join(&glb_rel);
    let mint_req = crate::glb_builder::BlenderMintRequest {
        equipment_class: eq_class.clone(),
        name: name.clone(),
        size_m: size,
        prompt: input.blender_prompt.clone(),
        photo_path: None,
        gemini_api_key: input.gemini_api_key.clone(),
        color_hex: None,
    };
    let (glb_bytes, minted_tier) = match crate::glb_builder::mint_blender_asset_glb(&mint_req, &glb_abs) {
        Ok((bytes, mode)) => (bytes, mode),
        Err(_) => {
            let bytes = generate_procedural_equipment_glb(
                [size[0] as f32, size[1] as f32, size[2] as f32],
                &EquipmentGlbMetadata {
                    physical_asset_id: asset_id.clone(),
                    spatial_element_id: elem_id.clone(),
                    equipment_class: eq_class.clone(),
                    domain: domain.clone(),
                    name: name.clone(),
                    service_route: service_route.clone(),
                    verification_tier: "measured".to_string(),
                },
            );
            std::fs::write(&glb_abs, &bytes).map_err(|e| format!("write glb: {e}"))?;
            (bytes, "parametric_procedural".to_string())
        }
    };
    let glb_hash = sha256_hex(&glb_bytes);

    // 2. Insert Provenance, SpatialElement, PhysicalAsset, SystemNode, Equipment3DModel
    let prov = ProvenanceRecord {
        id: prov_id.clone(),
        verification_tier: "measured".to_string(),
        source_type: "lidar_scan".to_string(),
        source_manifest_id: det.source_package_id.clone(),
        capture_date: Some(ts[..10].to_string()),
        revision: 1,
        verification_status: "verified".to_string(),
        estimated_accuracy_mm: Some(20.0),
        confidence: det.confidence.clamp(0.0, 1.0),
        notes: Some(format!("Promoted from AI detection ({})", det.vision_backend)),
        created_at: ts.clone(),
        updated_at: ts.clone(),
    };
    diesel::insert_into(provenance_records::table)
        .values(&prov)
        .execute(conn)
        .map_err(|e| format!("insert provenance: {e}"))?;

    let elem = SpatialElement {
        id: elem_id.clone(),
        ifc_global_id: None,
        parent_id: room_id.clone(),
        element_type: if domain == "appliance" { "appliance".to_string() } else { "fixture".to_string() },
        layer: spatial_layer.to_string(),
        name: name.clone(),
        description: Some(format!("AI-detected {eq_class} promoted to physical 3D model")),
        lifecycle_status: "active".to_string(),
        valid_from: Some(ts[..10].to_string()),
        valid_to: None,
        origin_x: center[0],
        origin_y: center[1],
        origin_z: center[2],
        bbox_min_x: center[0] - size[0] * 0.5,
        bbox_max_x: center[0] + size[0] * 0.5,
        bbox_min_y: center[1] - size[1] * 0.5,
        bbox_max_y: center[1] + size[1] * 0.5,
        bbox_min_z: center[2] - size[2] * 0.5,
        bbox_max_z: center[2] + size[2] * 0.5,
        rtree_rowid: None,
        glb_chunk_key: Some(glb_rel.clone()),
        provenance_id: prov_id.clone(),
        attributes_json: json!({ "equipment_class": eq_class }).to_string(),
        created_at: ts.clone(),
        updated_at: ts.clone(),
    };
    diesel::insert_into(spatial_elements::table)
        .values(&elem)
        .execute(conn)
        .map_err(|e| format!("insert spatial_element: {e}"))?;

    let asset = PhysicalAsset {
        id: asset_id.clone(),
        spatial_element_id: Some(elem_id.clone()),
        room_id: room_id.clone(),
        asset_category: domain.clone(),
        name: name.clone(),
        manufacturer: input.manufacturer.or(det.ocr_manufacturer.clone()),
        model_number: input.model_number.or(det.ocr_model_number.clone()),
        serial_number: input.serial_number.or(det.ocr_serial_number.clone()),
        install_date: None,
        warranty_expires: None,
        expected_lifespan_years: None,
        status: "active".to_string(),
        provenance_id: prov_id.clone(),
        specs_json: det.ocr_specs_json.clone(),
        created_at: ts.clone(),
        updated_at: ts.clone(),
    };
    diesel::insert_into(physical_assets::table)
        .values(&asset)
        .execute(conn)
        .map_err(|e| format!("insert physical_asset: {e}"))?;

    let node_domain = match domain.as_str() {
        "appliance" | "seasonal" | "furniture" => "electrical",
        other => other,
    };
    let node = SystemNode {
        id: node_id,
        domain: node_domain.to_string(),
        node_type: eq_class.clone(),
        label: name.clone(),
        spatial_element_id: Some(elem_id.clone()),
        room_id: room_id.clone(),
        physical_asset_id: Some(asset_id.clone()),
        sentinel_device_id: None,
        backup_power_protected: 0,
        provenance_id: prov_id.clone(),
        properties_json: det.ocr_specs_json.clone(),
        created_at: ts.clone(),
        updated_at: ts.clone(),
    };
    diesel::insert_into(system_nodes::table)
        .values(&node)
        .execute(conn)
        .map_err(|e| format!("insert system_node: {e}"))?;

    let model = Equipment3DModel {
        id: model_id,
        physical_asset_id: asset_id.clone(),
        spatial_element_id: Some(elem_id),
        equipment_class: eq_class,
        model_tier: minted_tier,
        mount_type,
        glb_relative_path: glb_rel,
        glb_sha256: glb_hash,
        center_x: center[0],
        center_y: center[1],
        center_z: center[2],
        size_x: size[0],
        size_y: size[1],
        size_z: size[2],
        yaw_deg,
        pitch_deg: 0.0,
        roll_deg: 0.0,
        service_route,
        is_clickable: 1,
        provenance_id: prov_id,
        metadata_json: json!({ "source_detection_id": detection_id }).to_string(),
        created_at: ts.clone(),
        updated_at: ts.clone(),
    };
    diesel::insert_into(equipment_3d_models::table)
        .values(&model)
        .execute(conn)
        .map_err(|e| format!("insert equipment_3d_model: {e}"))?;

    diesel::update(equipment_detection_queue::table.filter(equipment_detection_queue::id.eq(detection_id)))
        .set((
            equipment_detection_queue::review_status.eq("approved"),
            equipment_detection_queue::promoted_asset_id.eq(Some(asset_id.clone())),
            equipment_detection_queue::reviewed_at.eq(Some(ts)),
        ))
        .execute(conn)
        .map_err(|e| format!("update detection status: {e}"))?;

    // If this approved pin/voice detection is a `landscape_tree`, swap in the exact botanical species/sapling GLB!
    if model.equipment_class == "landscape_tree" {
        let parsed_from_name = crate::tree_catalog::parse_tree_species_from_text(&name);
        let sp_id = det_specs_val
            .get("species_id")
            .and_then(|v| v.as_str())
            .or_else(|| parsed_from_name.map(|(s, _)| s.id))
            .unwrap_or("red_maple");
        let is_sap = det_specs_val
            .get("growth_stage")
            .and_then(|v| v.as_str())
            .map(|s| s == "sapling")
            .unwrap_or_else(|| parsed_from_name.map(|(_, sap)| sap).unwrap_or(false));
        let _ = crate::tree_catalog::swap_tree_species(conn, assets_dir, &asset_id, sp_id, is_sap);
    }

    let room_name = room_id.and_then(|rid| {
        spatial_elements::table
            .filter(spatial_elements::id.eq(rid))
            .select(spatial_elements::name)
            .first::<String>(conn)
            .ok()
    });

    Ok(SceneEquipmentItem {
        model,
        asset,
        verification_tier: "measured".to_string(),
        room_name,
        sentinel_device_id: None,
    })
}

pub fn reject_detection(conn: &mut SqliteConnection, detection_id: &str) -> Result<(), String> {
    let ts = now_utc();
    diesel::update(equipment_detection_queue::table.filter(equipment_detection_queue::id.eq(detection_id)))
        .set((
            equipment_detection_queue::review_status.eq("rejected"),
            equipment_detection_queue::reviewed_at.eq(Some(ts)),
        ))
        .execute(conn)
        .map_err(|e| format!("reject detection: {e}"))?;
    Ok(())
}

#[derive(Debug, Deserialize)]
pub struct NewMaintenanceInput {
    pub performed_at: String,
    pub maintenance_type: String,
    pub summary: String,
    pub performed_by: Option<String>,
    pub cost_usd: Option<f64>,
    pub next_due_date: Option<String>,
    pub notes: Option<String>,
}

pub fn add_maintenance_record(
    conn: &mut SqliteConnection,
    asset_id: &str,
    input: NewMaintenanceInput,
) -> Result<MaintenanceRecord, String> {
    let rec = MaintenanceRecord {
        id: format!("maint_{}", &uuid::Uuid::new_v4().to_string()[..8]),
        physical_asset_id: asset_id.to_string(),
        performed_at: input.performed_at,
        maintenance_type: input.maintenance_type,
        summary: input.summary,
        performed_by: input.performed_by,
        cost_usd: input.cost_usd,
        next_due_date: input.next_due_date,
        document_id: None,
        notes: input.notes,
        created_at: now_utc(),
    };
    diesel::insert_into(maintenance_records::table)
        .values(&rec)
        .execute(conn)
        .map_err(|e| format!("insert maintenance: {e}"))?;
    Ok(rec)
}

#[derive(Debug, Deserialize)]
pub struct NewPartInput {
    pub part_role: String,
    pub part_name: String,
    pub part_number: Option<String>,
    pub manufacturer: Option<String>,
    pub quantity_required: Option<i32>,
    pub replacement_interval_days: Option<i32>,
    pub next_due_at: Option<String>,
    pub estimated_cost_usd: Option<f64>,
    pub notes: Option<String>,
}

pub fn add_asset_part(
    conn: &mut SqliteConnection,
    asset_id: &str,
    input: NewPartInput,
) -> Result<AssetPart, String> {
    let ts = now_utc();
    let part = AssetPart {
        id: format!("part_{}", &uuid::Uuid::new_v4().to_string()[..8]),
        physical_asset_id: asset_id.to_string(),
        part_role: input.part_role,
        part_name: input.part_name,
        part_number: input.part_number,
        manufacturer: input.manufacturer,
        quantity_required: input.quantity_required.unwrap_or(1),
        replacement_interval_days: input.replacement_interval_days,
        last_replaced_at: None,
        next_due_at: input.next_due_at,
        estimated_cost_usd: input.estimated_cost_usd,
        notes: input.notes,
        created_at: ts.clone(),
        updated_at: ts,
    };
    diesel::insert_into(asset_consumables_and_parts::table)
        .values(&part)
        .execute(conn)
        .map_err(|e| format!("insert part: {e}"))?;
    Ok(part)
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct UpdateAssetInput {
    pub name: Option<String>,
    pub manufacturer: Option<String>,
    pub model_number: Option<String>,
    pub serial_number: Option<String>,
    pub install_date: Option<String>,
    pub warranty_expires: Option<String>,
    pub specs: Option<Value>,
}

pub fn update_asset(
    conn: &mut SqliteConnection,
    asset_id: &str,
    input: UpdateAssetInput,
) -> Result<PhysicalAsset, String> {
    let mut current: PhysicalAsset = physical_assets::table
        .filter(physical_assets::id.eq(asset_id))
        .select(PhysicalAsset::as_select())
        .first(conn)
        .map_err(|e| format!("asset not found: {e}"))?;

    if let Some(n) = input.name {
        current.name = n;
    }
    if input.manufacturer.is_some() {
        current.manufacturer = input.manufacturer;
    }
    if input.model_number.is_some() {
        current.model_number = input.model_number;
    }
    if input.serial_number.is_some() {
        current.serial_number = input.serial_number;
    }
    if input.install_date.is_some() {
        current.install_date = input.install_date;
    }
    if input.warranty_expires.is_some() {
        current.warranty_expires = input.warranty_expires;
    }
    if let Some(s) = input.specs {
        current.specs_json = s.to_string();
    }
    current.updated_at = now_utc();

    diesel::update(physical_assets::table.filter(physical_assets::id.eq(asset_id)))
        .set((
            physical_assets::name.eq(&current.name),
            physical_assets::manufacturer.eq(&current.manufacturer),
            physical_assets::model_number.eq(&current.model_number),
            physical_assets::serial_number.eq(&current.serial_number),
            physical_assets::install_date.eq(&current.install_date),
            physical_assets::warranty_expires.eq(&current.warranty_expires),
            physical_assets::specs_json.eq(&current.specs_json),
            physical_assets::updated_at.eq(&current.updated_at),
        ))
        .execute(conn)
        .map_err(|e| format!("update asset: {e}"))?;

    Ok(current)
}

/// Tier 3 OEM `.glb` Swap-In: validates a user-supplied binary glTF 2.0 (`.glb`) file,
/// copies it into `assets/models/<asset_id>_oem.glb`, hashes it, and upgrades
/// `equipment_3d_models.model_tier = "manufacturer_cad"`.
pub fn swap_equipment_glb_file(
    conn: &mut SqliteConnection,
    assets_dir: &Path,
    asset_id: &str,
    source_glb_path: &Path,
) -> Result<Equipment3DModel, String> {
    let bytes = std::fs::read(source_glb_path)
        .map_err(|e| format!("read OEM glb {}: {e}", source_glb_path.display()))?;
    if bytes.len() < 12 || &bytes[0..4] != b"glTF" {
        return Err("File is not a valid binary glTF 2.0 (.glb) asset (missing 'glTF' header)".into());
    }

    let mut mdl: Equipment3DModel = equipment_3d_models::table
        .filter(equipment_3d_models::physical_asset_id.eq(asset_id))
        .select(Equipment3DModel::as_select())
        .first(conn)
        .map_err(|e| format!("equipment_3d_model for '{asset_id}' not found: {e}"))?;

    let rel = format!("models/{asset_id}_oem.glb");
    let dest = assets_dir.join(&rel);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create models dir: {e}"))?;
    }
    std::fs::write(&dest, &bytes).map_err(|e| format!("write OEM glb: {e}"))?;

    let hash = sha256_hex(&bytes);
    let ts = now_utc();
    diesel::update(equipment_3d_models::table.filter(equipment_3d_models::id.eq(&mdl.id)))
        .set((
            equipment_3d_models::model_tier.eq("manufacturer_cad"),
            equipment_3d_models::glb_relative_path.eq(&rel),
            equipment_3d_models::glb_sha256.eq(&hash),
            equipment_3d_models::updated_at.eq(&ts),
        ))
        .execute(conn)
        .map_err(|e| format!("update equipment_3d_model tier: {e}"))?;

    mdl.model_tier = "manufacturer_cad".into();
    mdl.glb_relative_path = rel;
    mdl.glb_sha256 = hash;
    mdl.updated_at = ts;
    Ok(mdl)
}

/// Tier 2 Scan-Cropped Mesh upgrade: crops an `.obj` scan mesh to an equipment's 3D OBB
/// and updates `equipment_3d_models.model_tier = "scan_cropped"`.
pub fn crop_equipment_glb_from_obj(
    conn: &mut SqliteConnection,
    assets_dir: &Path,
    asset_id: &str,
    obj_path: &Path,
    t_bldg_from_arkit: Option<&[f64; 16]>,
    padding_m: f64,
) -> Result<(Equipment3DModel, usize), String> {
    let obj_text = std::fs::read_to_string(obj_path)
        .map_err(|e| format!("read OBJ {}: {e}", obj_path.display()))?;

    let asset: PhysicalAsset = physical_assets::table
        .filter(physical_assets::id.eq(asset_id))
        .select(PhysicalAsset::as_select())
        .first(conn)
        .map_err(|e| format!("asset '{asset_id}' not found: {e}"))?;

    let mut mdl: Equipment3DModel = equipment_3d_models::table
        .filter(equipment_3d_models::physical_asset_id.eq(asset_id))
        .select(Equipment3DModel::as_select())
        .first(conn)
        .map_err(|e| format!("equipment_3d_model for '{asset_id}' not found: {e}"))?;

    let meta = EquipmentGlbMetadata {
        physical_asset_id: asset.id.clone(),
        spatial_element_id: mdl.spatial_element_id.clone().unwrap_or_default(),
        equipment_class: mdl.equipment_class.clone(),
        domain: asset.asset_category.clone(),
        name: asset.name.clone(),
        service_route: mdl.service_route.clone(),
        verification_tier: "measured".into(),
    };

    let (glb_bytes, tri_count) = crop_obj_to_equipment_glb(
        &obj_text,
        t_bldg_from_arkit,
        [mdl.center_x, mdl.center_y, mdl.center_z],
        [mdl.size_x, mdl.size_y, mdl.size_z],
        mdl.yaw_deg,
        padding_m,
        &meta,
    )?;

    let rel = format!("models/{asset_id}_scan.glb");
    let dest = assets_dir.join(&rel);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create models dir: {e}"))?;
    }
    std::fs::write(&dest, &glb_bytes).map_err(|e| format!("write cropped glb: {e}"))?;

    let hash = sha256_hex(&glb_bytes);
    let ts = now_utc();
    diesel::update(equipment_3d_models::table.filter(equipment_3d_models::id.eq(&mdl.id)))
        .set((
            equipment_3d_models::model_tier.eq("scan_cropped"),
            equipment_3d_models::glb_relative_path.eq(&rel),
            equipment_3d_models::glb_sha256.eq(&hash),
            equipment_3d_models::updated_at.eq(&ts),
        ))
        .execute(conn)
        .map_err(|e| format!("update equipment_3d_model tier: {e}"))?;

    mdl.model_tier = "scan_cropped".into();
    mdl.glb_relative_path = rel;
    mdl.glb_sha256 = hash;
    mdl.updated_at = ts;
    Ok((mdl, tri_count))
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct LocalScpkgSummary {
    pub package_id: String,
    pub path: std::path::PathBuf,
    pub capture_mode: String,
    pub room_name: String,
    pub frame_count: usize,
    pub has_mesh: bool,
    pub has_checksums: bool,
}

/// Scans one or more directories for `.scpkg` spatial capture bundles.
pub fn scan_local_scpkg_bundles(search_roots: &[std::path::PathBuf]) -> Vec<LocalScpkgSummary> {
    let mut results = Vec::new();
    for root in search_roots {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let is_scpkg = path.is_dir()
                && (path.extension().and_then(|s| s.to_str()) == Some("scpkg")
                    || path.join("manifest.json").is_file());
            if !is_scpkg {
                continue;
            }
            let manifest: Value = std::fs::read_to_string(path.join("manifest.json"))
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_else(|| json!({}));
            let session: Value = std::fs::read_to_string(path.join("session.json"))
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_else(|| json!({}));

            let package_id = manifest["package_id"]
                .as_str()
                .map(|s| s.to_string())
                .unwrap_or_else(|| {
                    path.file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("unknown")
                        .to_string()
                });
            let capture_mode = manifest["capture_mode"]
                .as_str()
                .or_else(|| session["capture_mode"].as_str())
                .unwrap_or("arkit_spatial")
                .to_string();
            let room_name = session["space_hint"]
                .as_str()
                .or_else(|| manifest["space_hint"].as_str())
                .or_else(|| session["room_name"].as_str())
                .or_else(|| manifest["zone_hint"].as_str())
                .or_else(|| session["zone_hint"].as_str())
                .unwrap_or("Unnamed Space")
                .to_string();
            let frame_count = manifest["frames"]
                .as_array()
                .map(|a| a.len())
                .filter(|&n| n > 0)
                .unwrap_or_else(|| {
                    std::fs::read_dir(path.join("frames"))
                        .map(|rd| rd.flatten().filter(|e| e.path().is_dir()).count())
                        .unwrap_or(0)
                });
            let has_mesh = path.join("mesh/scene_mesh.obj").is_file()
                || path.join("roomplan/room.json").is_file();
            let has_checksums = path.join("checksums.sha256").is_file();

            results.push(LocalScpkgSummary {
                package_id,
                path,
                capture_mode,
                room_name,
                frame_count,
                has_mesh,
                has_checksums,
            });
        }
    }
    results.sort_by(|a, b| a.package_id.cmp(&b.package_id));
    results
}

/// Verifies every file listed in `<pkg>/checksums.sha256` against its actual SHA-256 on disk.
pub fn verify_scpkg_checksums(pkg_dir: &Path) -> Result<(usize, usize), String> {
    let csum_path = pkg_dir.join("checksums.sha256");
    let text = std::fs::read_to_string(&csum_path)
        .map_err(|e| format!("missing checksums.sha256: {e}"))?;
    let mut verified = 0usize;
    let mut failed = 0usize;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let Some(expected) = parts.next() else { continue };
        let Some(rel_raw) = parts.next() else { continue };
        let rel = rel_raw.trim().trim_start_matches('*');
        let target = pkg_dir.join(rel);
        match std::fs::read(&target) {
            Ok(bytes) if sha256_hex(&bytes).eq_ignore_ascii_case(expected) => verified += 1,
            _ => failed += 1,
        }
    }
    Ok((verified, failed))
}

/// Detects the primary local LAN IPv4 address via a non-routed UDP socket probe (no packets sent).
pub fn detect_local_lan_ip() -> String {
    if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("192.168.1.1:80").is_ok() || sock.connect("10.0.0.1:80").is_ok() {
            if let Ok(addr) = sock.local_addr() {
                let ip = addr.ip().to_string();
                if ip != "0.0.0.0" && ip != "127.0.0.1" {
                    return ip;
                }
            }
        }
    }
    "127.0.0.1".to_string()
}

/// Initializes a clean, empty REAL HOUSE production workspace (zero synthetic calibration rooms)
/// with canonical multi-floor containers ready for real iPhone `.scpkg` scans & Blender `.glb` imports.
pub fn init_real_house_workspace(house_dir: &Path) -> Result<std::path::PathBuf, String> {
    std::fs::create_dir_all(house_dir.join("rooms")).map_err(|e| format!("mkdir rooms: {e}"))?;
    std::fs::create_dir_all(house_dir.join("models")).map_err(|e| format!("mkdir models: {e}"))?;
    std::fs::create_dir_all(house_dir.join("incoming_packages"))
        .map_err(|e| format!("mkdir incoming: {e}"))?;
    std::fs::create_dir_all(house_dir.join("blueprints"))
        .map_err(|e| format!("mkdir blueprints: {e}"))?;

    let db_path = house_dir.join("sentinel_house.sqlite");
    let mut conn = open_and_migrate(&db_path)?;

    let ts = now_utc();
    let prov = ProvenanceRecord {
        id: "prov_house_root".to_string(),
        verification_tier: "documented".to_string(),
        source_type: "manual_entry".to_string(),
        source_manifest_id: None,
        capture_date: Some(ts[..10].to_string()),
        revision: 1,
        verification_status: "verified".to_string(),
        estimated_accuracy_mm: None,
        confidence: 1.0,
        notes: Some("Canonical house floor hierarchy container".to_string()),
        created_at: ts.clone(),
        updated_at: ts.clone(),
    };
    let _ = diesel::insert_or_ignore_into(provenance_records::table)
        .values(&prov)
        .execute(&mut conn);

    let existing_floors: i64 = spatial_elements::table
        .filter(spatial_elements::element_type.eq("floor"))
        .count()
        .get_result(&mut conn)
        .unwrap_or(0);
    if existing_floors == 0 {
        let floors = [
            ("fl_basement", "Basement / Lower Level", -2.7_f64),
            ("fl_main", "Main Floor (Level 1)", 0.0_f64),
            ("fl_upper", "Upper Floor (Level 2)", 2.8_f64),
            ("fl_exterior", "Exterior & Property", 0.0_f64),
        ];
        for (fid, fname, z0) in floors {
            let elem = SpatialElement {
                id: fid.to_string(),
                ifc_global_id: None,
                parent_id: None,
                element_type: "floor".to_string(),
                layer: "architectural".to_string(),
                name: fname.to_string(),
                description: Some("Real house canonical floor container".to_string()),
                lifecycle_status: "active".to_string(),
                valid_from: Some(ts[..10].to_string()),
                valid_to: None,
                origin_x: 0.0,
                origin_y: 0.0,
                origin_z: z0,
                bbox_min_x: 0.0,
                bbox_max_x: 0.0,
                bbox_min_y: 0.0,
                bbox_max_y: 0.0,
                bbox_min_z: z0,
                bbox_max_z: z0 + 2.6,
                rtree_rowid: None,
                glb_chunk_key: None,
                provenance_id: "prov_house_root".to_string(),
                attributes_json: "{}".to_string(),
                created_at: ts.clone(),
                updated_at: ts.clone(),
            };
            let _ = diesel::insert_or_ignore_into(spatial_elements::table)
                .values(&elem)
                .execute(&mut conn);
        }
    }

    Ok(db_path)
}

/// Imports a real Blender-authored room or house shell `.glb` file directly into the database
/// so it renders immediately in both Sentinel Studio (Metal PBR) and Three.js WebGL.
pub fn import_room_glb_file(
    conn: &mut SqliteConnection,
    assets_dir: &Path,
    source_glb_path: &Path,
    room_name: Option<&str>,
    floor_id: Option<&str>,
) -> Result<SpatialElement, String> {
    let bytes = std::fs::read(source_glb_path)
        .map_err(|e| format!("read room glb {}: {e}", source_glb_path.display()))?;
    if bytes.len() < 12 || &bytes[0..4] != b"glTF" {
        return Err("Selected file is not a valid binary glTF 2.0 (.glb) model".into());
    }

    let stem = source_glb_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("room_mesh");
    let slug: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
        .collect();
    let short = &uuid::Uuid::new_v4().to_string()[..6];
    let room_id = format!("rm_{slug}_{short}");
    let display_name = room_name
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| stem.replace('_', " ").replace('-', " "));

    let rel = format!("rooms/{room_id}.glb");
    let dest = assets_dir.join(&rel);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir rooms: {e}"))?;
    }
    std::fs::write(&dest, &bytes).map_err(|e| format!("write room glb: {e}"))?;

    let ts = now_utc();
    let prov_id = format!("prov_rm_{short}");
    let prov = ProvenanceRecord {
        id: prov_id.clone(),
        verification_tier: "measured".to_string(),
        source_type: "lidar_scan".to_string(),
        source_manifest_id: Some(stem.to_string()),
        capture_date: Some(ts[..10].to_string()),
        revision: 1,
        verification_status: "verified".to_string(),
        estimated_accuracy_mm: Some(10.0),
        confidence: 0.98,
        notes: Some(format!("Imported Blender/CAD .glb room shell ({})", source_glb_path.display())),
        created_at: ts.clone(),
        updated_at: ts.clone(),
    };
    diesel::insert_into(provenance_records::table)
        .values(&prov)
        .execute(conn)
        .map_err(|e| format!("insert room provenance: {e}"))?;

    let parent_floor = floor_id.map(|s| s.to_string()).or_else(|| {
        spatial_elements::table
            .filter(spatial_elements::element_type.eq("floor"))
            .select(spatial_elements::id)
            .first::<String>(conn)
            .ok()
    });

    let elem = SpatialElement {
        id: room_id,
        ifc_global_id: None,
        parent_id: parent_floor,
        element_type: "room".to_string(),
        layer: "architectural".to_string(),
        name: display_name,
        description: Some(format!("Imported 3D room shell ({})", rel)),
        lifecycle_status: "active".to_string(),
        valid_from: Some(ts[..10].to_string()),
        valid_to: None,
        origin_x: 0.0,
        origin_y: 0.0,
        origin_z: 0.0,
        bbox_min_x: 0.0,
        bbox_max_x: 6.0,
        bbox_min_y: 0.0,
        bbox_max_y: 6.0,
        bbox_min_z: 0.0,
        bbox_max_z: 2.6,
        rtree_rowid: None,
        glb_chunk_key: Some(rel),
        provenance_id: prov_id,
        attributes_json: json!({ "source": "blender_glb_import" }).to_string(),
        created_at: ts.clone(),
        updated_at: ts,
    };
    diesel::insert_into(spatial_elements::table)
        .values(&elem)
        .execute(conn)
        .map_err(|e| format!("insert room spatial_element: {e}"))?;

    Ok(elem)
}

/// Mints a new clickable 3D physical equipment asset directly (manual placement from Studio UI).
pub fn mint_manual_equipment(
    conn: &mut SqliteConnection,
    assets_dir: &Path,
    eq_class: &str,
    custom_name: Option<&str>,
    center: [f64; 3],
    room_id: Option<String>,
) -> Result<SceneEquipmentItem, String> {
    let spec = lookup_equipment(eq_class);
    let domain = spec.map(|s| s.domain).unwrap_or("electrical").to_string();
    let mount_type = spec.map(|s| s.default_mount_type).unwrap_or("wall").to_string();
    let default_sz = spec
        .map(|s| [s.default_size_m[0] as f64, s.default_size_m[1] as f64, s.default_size_m[2] as f64])
        .unwrap_or([0.45, 0.35, 0.65]);
    let name = custom_name
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
        .or_else(|| spec.map(|s| s.display_name.to_string()))
        .unwrap_or_else(|| eq_class.replace('_', " "));

    let short = &uuid::Uuid::new_v4().to_string()[..8];
    let ts = now_utc();
    let prov_id = format!("prov_man_{short}");
    let elem_id = format!("el_{eq_class}_{short}");
    let asset_id = format!("ast_{eq_class}_{short}");
    let model_id = format!("mdl_{eq_class}_{short}");
    let node_id = format!("nd_{eq_class}_{short}");
    let service_route = format!("/twin/assets/{asset_id}");

    let resolved_room = room_id.or_else(|| {
        spatial_elements::table
            .filter(spatial_elements::element_type.eq("room"))
            .select(spatial_elements::id)
            .first::<String>(conn)
            .ok()
    });

    let spatial_layer = match domain.as_str() {
        "appliance" | "seasonal" | "furniture" => "architectural",
        other => other,
    };

    let models_dir = assets_dir.join("models");
    std::fs::create_dir_all(&models_dir).map_err(|e| format!("mkdir models: {e}"))?;
    let glb_rel = format!("models/{asset_id}.glb");
    let glb_bytes = generate_procedural_equipment_glb(
        [default_sz[0] as f32, default_sz[1] as f32, default_sz[2] as f32],
        &EquipmentGlbMetadata {
            physical_asset_id: asset_id.clone(),
            spatial_element_id: elem_id.clone(),
            equipment_class: eq_class.to_string(),
            domain: domain.clone(),
            name: name.clone(),
            service_route: service_route.clone(),
            verification_tier: "measured".to_string(),
        },
    );
    let glb_hash = sha256_hex(&glb_bytes);
    std::fs::write(assets_dir.join(&glb_rel), &glb_bytes)
        .map_err(|e| format!("write glb: {e}"))?;

    let prov = ProvenanceRecord {
        id: prov_id.clone(),
        verification_tier: "measured".to_string(),
        source_type: "manual_entry".to_string(),
        source_manifest_id: None,
        capture_date: Some(ts[..10].to_string()),
        revision: 1,
        verification_status: "verified".to_string(),
        estimated_accuracy_mm: Some(25.0),
        confidence: 0.95,
        notes: Some("Placed in Sentinel Studio".to_string()),
        created_at: ts.clone(),
        updated_at: ts.clone(),
    };
    diesel::insert_into(provenance_records::table)
        .values(&prov)
        .execute(conn)
        .map_err(|e| format!("insert prov: {e}"))?;

    let elem = SpatialElement {
        id: elem_id.clone(),
        ifc_global_id: None,
        parent_id: resolved_room.clone(),
        element_type: if domain == "appliance" { "appliance".into() } else { "fixture".into() },
        layer: spatial_layer.to_string(),
        name: name.clone(),
        description: Some(format!("Manual {eq_class} asset")),
        lifecycle_status: "active".to_string(),
        valid_from: Some(ts[..10].to_string()),
        valid_to: None,
        origin_x: center[0],
        origin_y: center[1],
        origin_z: center[2],
        bbox_min_x: center[0] - default_sz[0] * 0.5,
        bbox_max_x: center[0] + default_sz[0] * 0.5,
        bbox_min_y: center[1] - default_sz[1] * 0.5,
        bbox_max_y: center[1] + default_sz[1] * 0.5,
        bbox_min_z: center[2] - default_sz[2] * 0.5,
        bbox_max_z: center[2] + default_sz[2] * 0.5,
        rtree_rowid: None,
        glb_chunk_key: Some(glb_rel.clone()),
        provenance_id: prov_id.clone(),
        attributes_json: json!({ "equipment_class": eq_class }).to_string(),
        created_at: ts.clone(),
        updated_at: ts.clone(),
    };
    diesel::insert_into(spatial_elements::table)
        .values(&elem)
        .execute(conn)
        .map_err(|e| format!("insert elem: {e}"))?;

    let asset = PhysicalAsset {
        id: asset_id.clone(),
        spatial_element_id: Some(elem_id.clone()),
        room_id: resolved_room.clone(),
        asset_category: domain.clone(),
        name: name.clone(),
        manufacturer: None,
        model_number: None,
        serial_number: None,
        install_date: None,
        warranty_expires: None,
        expected_lifespan_years: None,
        status: "active".to_string(),
        provenance_id: prov_id.clone(),
        specs_json: "{}".to_string(),
        created_at: ts.clone(),
        updated_at: ts.clone(),
    };
    diesel::insert_into(physical_assets::table)
        .values(&asset)
        .execute(conn)
        .map_err(|e| format!("insert asset: {e}"))?;

    let node_domain = match domain.as_str() {
        "appliance" | "seasonal" | "furniture" => "electrical",
        other => other,
    };
    let node = SystemNode {
        id: node_id,
        domain: node_domain.to_string(),
        node_type: eq_class.to_string(),
        label: name,
        spatial_element_id: Some(elem_id.clone()),
        room_id: resolved_room.clone(),
        physical_asset_id: Some(asset_id.clone()),
        sentinel_device_id: None,
        backup_power_protected: 0,
        provenance_id: prov_id.clone(),
        properties_json: "{}".to_string(),
        created_at: ts.clone(),
        updated_at: ts.clone(),
    };
    diesel::insert_into(system_nodes::table)
        .values(&node)
        .execute(conn)
        .map_err(|e| format!("insert node: {e}"))?;

    let model = Equipment3DModel {
        id: model_id,
        physical_asset_id: asset_id,
        spatial_element_id: Some(elem_id),
        equipment_class: eq_class.to_string(),
        model_tier: "parametric_procedural".to_string(),
        mount_type,
        glb_relative_path: glb_rel,
        glb_sha256: glb_hash,
        center_x: center[0],
        center_y: center[1],
        center_z: center[2],
        size_x: default_sz[0],
        size_y: default_sz[1],
        size_z: default_sz[2],
        yaw_deg: 0.0,
        pitch_deg: 0.0,
        roll_deg: 0.0,
        service_route,
        is_clickable: 1,
        provenance_id: prov_id,
        metadata_json: "{}".to_string(),
        created_at: ts.clone(),
        updated_at: ts,
    };
    diesel::insert_into(equipment_3d_models::table)
        .values(&model)
        .execute(conn)
        .map_err(|e| format!("insert model: {e}"))?;

    let room_name = resolved_room.and_then(|rid| {
        spatial_elements::table
            .filter(spatial_elements::id.eq(rid))
            .select(spatial_elements::name)
            .first::<String>(conn)
            .ok()
    });

    Ok(SceneEquipmentItem {
        model,
        asset,
        verification_tier: "measured".to_string(),
        room_name,
        sentinel_device_id: None,
    })
}

/// Cleanly removes an equipment asset and its associated 3D model, system nodes/edges, and service logs.
pub fn delete_equipment_asset(conn: &mut SqliteConnection, asset_id: &str) -> Result<(), String> {
    let elem_id: Option<String> = physical_assets::table
        .filter(physical_assets::id.eq(asset_id))
        .select(physical_assets::spatial_element_id)
        .first::<Option<String>>(conn)
        .optional()
        .map_err(|e| e.to_string())?
        .flatten();

    let node_ids: Vec<String> = system_nodes::table
        .filter(system_nodes::physical_asset_id.eq(asset_id))
        .select(system_nodes::id)
        .load(conn)
        .unwrap_or_default();

    if !node_ids.is_empty() {
        let _ = diesel::delete(
            system_edges::table.filter(
                system_edges::source_node_id
                    .eq_any(&node_ids)
                    .or(system_edges::target_node_id.eq_any(&node_ids)),
            ),
        )
        .execute(conn);
        let _ = diesel::delete(system_nodes::table.filter(system_nodes::id.eq_any(&node_ids)))
            .execute(conn);
    }

    let _ = diesel::delete(
        equipment_3d_models::table.filter(equipment_3d_models::physical_asset_id.eq(asset_id)),
    )
    .execute(conn);
    let _ = diesel::delete(
        asset_consumables_and_parts::table
            .filter(asset_consumables_and_parts::physical_asset_id.eq(asset_id)),
    )
    .execute(conn);
    let _ = diesel::delete(
        maintenance_records::table.filter(maintenance_records::physical_asset_id.eq(asset_id)),
    )
    .execute(conn);
    let _ = diesel::delete(
        device_spatial_bindings::table
            .filter(device_spatial_bindings::physical_asset_id.eq(asset_id)),
    )
    .execute(conn);
    let _ = diesel::delete(physical_assets::table.filter(physical_assets::id.eq(asset_id)))
        .execute(conn);
    if let Some(eid) = elem_id {
        let _ = diesel::delete(spatial_elements::table.filter(spatial_elements::id.eq(eid)))
            .execute(conn);
    }
    Ok(())
}

/// Regenerates / re-skins an existing asset's `.glb` model via headless Blender 4.1
/// using either the built-in parametric template library or a Gemini-synthesized mesh prompt.
pub fn regenerate_asset_glb_via_blender(
    conn: &mut SqliteConnection,
    assets_dir: &Path,
    asset_id: &str,
    prompt: Option<String>,
    photo_path: Option<std::path::PathBuf>,
    gemini_api_key: Option<String>,
) -> Result<(String, String), String> {
    let asset: PhysicalAsset = physical_assets::table
        .filter(physical_assets::id.eq(asset_id))
        .select(PhysicalAsset::as_select())
        .first(conn)
        .map_err(|e| format!("asset '{asset_id}' not found: {e}"))?;

    let model: Equipment3DModel = equipment_3d_models::table
        .filter(equipment_3d_models::physical_asset_id.eq(asset_id))
        .select(Equipment3DModel::as_select())
        .first(conn)
        .map_err(|e| format!("3D model for '{asset_id}' not found: {e}"))?;

    let models_dir = assets_dir.join("models");
    std::fs::create_dir_all(&models_dir).map_err(|e| format!("mkdir models: {e}"))?;
    let glb_rel = format!("models/{asset_id}.glb");
    let glb_abs = assets_dir.join(&glb_rel);

    let req = crate::glb_builder::BlenderMintRequest {
        equipment_class: model.equipment_class.clone(),
        name: asset.name.clone(),
        size_m: [model.size_x, model.size_y, model.size_z],
        prompt: prompt.clone(),
        photo_path,
        gemini_api_key,
        color_hex: None,
    };
    let (bytes, mode) = crate::glb_builder::mint_blender_asset_glb(&req, &glb_abs)?;
    let hash = sha256_hex(&bytes);
    let ts = now_utc();

    diesel::update(equipment_3d_models::table.filter(equipment_3d_models::id.eq(&model.id)))
        .set((
            equipment_3d_models::glb_relative_path.eq(&glb_rel),
            equipment_3d_models::glb_sha256.eq(&hash),
            equipment_3d_models::model_tier.eq(&mode),
            equipment_3d_models::updated_at.eq(&ts),
        ))
        .execute(conn)
        .map_err(|e| format!("update equipment_3d_models glb: {e}"))?;

    Ok((glb_rel, mode))
}
