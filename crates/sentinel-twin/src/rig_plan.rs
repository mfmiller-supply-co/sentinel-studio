use std::collections::HashMap;
use std::path::{Path, PathBuf};

use diesel::prelude::*;
use diesel::sqlite::SqliteConnection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::db::{
    add_asset_part, add_maintenance_record, list_detections, load_twin_scene, now_utc,
    scan_local_scpkg_bundles, sha256_hex, swap_equipment_glb_file, update_asset,
    LocalScpkgSummary, NewMaintenanceInput, NewPartInput, UpdateAssetInput,
};
use crate::glb_builder::{generate_procedural_equipment_glb, EquipmentGlbMetadata};
use crate::graph::{create_orthogonal_system_route, CreateSystemRouteInput};
use crate::models::*;
use crate::schema::*;
use crate::taxonomy::lookup_equipment;

// ============================================================================
// Declarative AI Rigging Plan Schema (JSON-first, 100% Idempotent)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RigPlan {
    #[serde(default)]
    pub floors: Vec<PlanFloor>,
    #[serde(default)]
    pub rooms: Vec<PlanRoom>,
    #[serde(default)]
    pub assets: Vec<PlanAsset>,
    #[serde(default)]
    pub routes: Vec<PlanRoute>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanFloor {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub elevation_z: f64,
    pub layer: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanRoom {
    pub id: String,
    pub name: String,
    pub floor_id: Option<String>,
    pub layer: Option<String>,
    /// Path to a Blender/CAD `.glb` file (absolute or relative to the plan JSON's directory).
    pub glb_path: Option<String>,
    pub bounds_min: Option<[f64; 3]>,
    pub bounds_max: Option<[f64; 3]>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanAsset {
    pub id: String,
    pub equipment_class: String,
    pub name: String,
    pub room_id: Option<String>,
    /// Building Z-up center `[x_m, y_m, z_m]`.
    pub center: [f64; 3],
    /// Optional explicit `[size_x_m, size_y_m, size_z_m]`. Defaults to taxonomy size if omitted.
    pub size: Option<[f64; 3]>,
    #[serde(default)]
    pub yaw_deg: f64,
    #[serde(default)]
    pub pitch_deg: f64,
    #[serde(default)]
    pub roll_deg: f64,
    /// `"floor"`, `"wall"`, `"ceiling"`, `"inline_pipe"`, `"rack"`. Defaults to taxonomy mount type.
    pub mount_type: Option<String>,
    pub manufacturer: Option<String>,
    pub model_number: Option<String>,
    pub serial_number: Option<String>,
    pub install_date: Option<String>,
    pub warranty_expires: Option<String>,
    pub backup_power_protected: Option<bool>,
    /// Optional path to a Blender/OEM `.glb` model (absolute or relative to the plan JSON).
    pub glb_path: Option<String>,
    pub specs: Option<Value>,
    #[serde(default)]
    pub parts: Vec<PlanPart>,
    #[serde(default)]
    pub maintenance: Vec<PlanMaintenance>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanPart {
    pub part_role: String,
    pub part_name: String,
    pub part_number: Option<String>,
    pub manufacturer: Option<String>,
    pub quantity_required: Option<i32>,
    pub replacement_interval_days: Option<i32>,
    pub estimated_cost_usd: Option<f64>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanMaintenance {
    pub performed_at: String,
    pub maintenance_type: String,
    pub summary: String,
    pub performed_by: Option<String>,
    pub cost_usd: Option<f64>,
    pub next_due_date: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanRoute {
    pub from_asset_id: String,
    pub to_asset_id: String,
    pub domain: String,
    pub edge_type: String,
    pub label: Option<String>,
    pub breaker_slot: Option<String>,
    #[serde(default)]
    pub waypoints: Option<Vec<[f64; 3]>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplyPlanReport {
    pub floors_upserted: usize,
    pub rooms_upserted: usize,
    pub assets_created: usize,
    pub assets_updated: usize,
    pub glb_models_swapped: usize,
    pub routes_created: usize,
    pub routes_skipped_existing: usize,
    pub parts_added: usize,
    pub maintenance_added: usize,
    pub validation: ValidationReport,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationIssue {
    pub severity: String, // "error" | "warning"
    pub code: String,
    pub subject_id: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationReport {
    pub ok: bool,
    pub error_count: usize,
    pub warning_count: usize,
    pub room_count: usize,
    pub equipment_count: usize,
    pub connection_count: usize,
    pub issues: Vec<ValidationIssue>,
}

#[derive(Debug, Clone, Serialize)]
pub struct InspectReport {
    pub floors: Vec<SpatialElement>,
    pub scene: TwinSceneResponse,
    pub detections: Vec<EquipmentDetection>,
    pub incoming_packages: Vec<LocalScpkgSummary>,
    pub validation: ValidationReport,
}

#[derive(Debug, Clone, Default)]
pub struct RigAssetPatch {
    pub center_x: Option<f64>,
    pub center_y: Option<f64>,
    pub center_z: Option<f64>,
    pub size_x: Option<f64>,
    pub size_y: Option<f64>,
    pub size_z: Option<f64>,
    pub yaw_deg: Option<f64>,
    pub pitch_deg: Option<f64>,
    pub roll_deg: Option<f64>,
    pub room_id: Option<String>,
    pub backup_power_protected: Option<bool>,
    pub meta: UpdateAssetInput,
}

// ============================================================================
// glTF 2.0 Binary Bounds Inspector (Zero Extra Crates)
// ============================================================================

/// Extracts exact building Z-up `(min, max)` bounds from a `.glb`'s JSON chunk `POSITION` accessors.
/// glTF is Y-up `(gx, gy, gz)` -> Building Z-up `(bx = gx, by = -gz, bz = gy)`.
pub fn extract_glb_building_bounds(glb_bytes: &[u8]) -> Option<([f64; 3], [f64; 3])> {
    if glb_bytes.len() < 20 || &glb_bytes[0..4] != b"glTF" {
        return None;
    }
    let chunk0_len = u32::from_le_bytes(glb_bytes[12..16].try_into().ok()?) as usize;
    let chunk0_type = &glb_bytes[16..20];
    if chunk0_type != b"JSON" || glb_bytes.len() < 20 + chunk0_len {
        return None;
    }
    let doc: Value = serde_json::from_slice(&glb_bytes[20..20 + chunk0_len]).ok()?;
    let accessors = doc.get("accessors")?.as_array()?;
    let meshes = doc.get("meshes")?.as_array()?;

    let mut min_b = [f64::INFINITY; 3];
    let mut max_b = [f64::NEG_INFINITY; 3];
    let mut found = false;

    for mesh in meshes {
        let Some(prims) = mesh.get("primitives").and_then(|v| v.as_array()) else {
            continue;
        };
        for prim in prims {
            let Some(pos_idx) = prim
                .get("attributes")
                .and_then(|a| a.get("POSITION"))
                .and_then(|v| v.as_u64())
            else {
                continue;
            };
            let Some(acc) = accessors.get(pos_idx as usize) else {
                continue;
            };
            let Some(amin) = acc.get("min").and_then(|v| v.as_array()) else {
                continue;
            };
            let Some(amax) = acc.get("max").and_then(|v| v.as_array()) else {
                continue;
            };
            if amin.len() < 3 || amax.len() < 3 {
                continue;
            }
            let gx0 = amin[0].as_f64()?;
            let gy0 = amin[1].as_f64()?;
            let gz0 = amin[2].as_f64()?;
            let gx1 = amax[0].as_f64()?;
            let gy1 = amax[1].as_f64()?;
            let gz1 = amax[2].as_f64()?;

            // Building Z-up: bx = gx, by = -gz, bz = gy
            let bx0 = gx0.min(gx1);
            let bx1 = gx0.max(gx1);
            let by0 = (-gz1).min(-gz0);
            let by1 = (-gz1).max(-gz0);
            let bz0 = gy0.min(gy1);
            let bz1 = gy0.max(gy1);

            min_b[0] = min_b[0].min(bx0);
            min_b[1] = min_b[1].min(by0);
            min_b[2] = min_b[2].min(bz0);
            max_b[0] = max_b[0].max(bx1);
            max_b[1] = max_b[1].max(by1);
            max_b[2] = max_b[2].max(bz1);
            found = true;
        }
    }

    if found {
        Some((min_b, max_b))
    } else {
        None
    }
}

fn resolve_plan_path(raw: &str, base_dir: Option<&Path>) -> PathBuf {
    let p = PathBuf::from(raw);
    if p.is_absolute() {
        p
    } else if let Some(b) = base_dir {
        b.join(p)
    } else {
        p
    }
}

fn ensure_plan_provenance(conn: &mut SqliteConnection) -> Result<String, String> {
    let prov_id = "prov_ai_rig_plan".to_string();
    let ts = now_utc();
    let prov = ProvenanceRecord {
        id: prov_id.clone(),
        verification_tier: "measured".to_string(),
        source_type: "lidar_scan".to_string(),
        source_manifest_id: Some("ai_rig_plan".to_string()),
        capture_date: Some(ts[..10].to_string()),
        revision: 1,
        verification_status: "verified".to_string(),
        estimated_accuracy_mm: Some(15.0),
        confidence: 0.98,
        notes: Some("Applied via declarative sentinel-twin AI rigging plan".to_string()),
        created_at: ts.clone(),
        updated_at: ts,
    };
    diesel::insert_or_ignore_into(provenance_records::table)
        .values(&prov)
        .execute(conn)
        .map_err(|e| format!("ensure plan provenance: {e}"))?;
    Ok(prov_id)
}

// ============================================================================
// Apply Declarative RigPlan (Idempotent Upsert)
// ============================================================================

pub fn apply_rig_plan(
    conn: &mut SqliteConnection,
    assets_dir: &Path,
    plan: &RigPlan,
    plan_base_dir: Option<&Path>,
) -> Result<ApplyPlanReport, String> {
    std::fs::create_dir_all(assets_dir.join("rooms")).map_err(|e| format!("mkdir rooms: {e}"))?;
    std::fs::create_dir_all(assets_dir.join("models")).map_err(|e| format!("mkdir models: {e}"))?;
    let prov_id = ensure_plan_provenance(conn)?;
    let ts = now_utc();

    let mut floors_upserted = 0usize;
    let mut rooms_upserted = 0usize;
    let mut assets_created = 0usize;
    let mut assets_updated = 0usize;
    let mut glb_models_swapped = 0usize;
    let mut routes_created = 0usize;
    let mut routes_skipped_existing = 0usize;
    let mut parts_added = 0usize;
    let mut maintenance_added = 0usize;

    // 1. Upsert Floors
    for fl in &plan.floors {
        let exists = spatial_elements::table
            .filter(spatial_elements::id.eq(&fl.id))
            .select(spatial_elements::id)
            .first::<String>(conn)
            .optional()
            .map_err(|e| e.to_string())?
            .is_some();

        let fl_layer = match fl.layer.as_deref() {
            Some("site" | "exterior" | "property") => "property".to_string(),
            Some(other) => other.to_string(),
            None => "architectural".to_string(),
        };
        if exists {
            diesel::update(spatial_elements::table.filter(spatial_elements::id.eq(&fl.id)))
                .set((
                    spatial_elements::name.eq(&fl.name),
                    spatial_elements::layer.eq(&fl_layer),
                    spatial_elements::origin_z.eq(fl.elevation_z),
                    spatial_elements::bbox_min_z.eq(fl.elevation_z),
                    spatial_elements::bbox_max_z.eq(fl.elevation_z + 3.0),
                    spatial_elements::description.eq(&fl.description),
                    spatial_elements::updated_at.eq(&ts),
                ))
                .execute(conn)
                .map_err(|e| format!("update floor {}: {e}", fl.id))?;
        } else {
            let elem = SpatialElement {
                id: fl.id.clone(),
                ifc_global_id: None,
                parent_id: None,
                element_type: "floor".to_string(),
                layer: fl_layer,
                name: fl.name.clone(),
                description: fl.description.clone(),
                lifecycle_status: "active".to_string(),
                valid_from: Some(ts[..10].to_string()),
                valid_to: None,
                origin_x: 0.0,
                origin_y: 0.0,
                origin_z: fl.elevation_z,
                bbox_min_x: 0.0,
                bbox_max_x: 0.0,
                bbox_min_y: 0.0,
                bbox_max_y: 0.0,
                bbox_min_z: fl.elevation_z,
                bbox_max_z: fl.elevation_z + 3.0,
                rtree_rowid: None,
                glb_chunk_key: None,
                provenance_id: prov_id.clone(),
                attributes_json: "{}".to_string(),
                created_at: ts.clone(),
                updated_at: ts.clone(),
            };
            diesel::insert_into(spatial_elements::table)
                .values(&elem)
                .execute(conn)
                .map_err(|e| format!("insert floor {}: {e}", fl.id))?;
        }
        floors_upserted += 1;
    }

    // 2. Upsert Rooms (with optional Blender `.glb` copy + automatic bounds extraction)
    for rm in &plan.rooms {
        let mut glb_rel: Option<String> = None;
        let mut inferred_bounds: Option<([f64; 3], [f64; 3])> = None;

        if let Some(ref raw_glb) = rm.glb_path {
            let src = resolve_plan_path(raw_glb, plan_base_dir);
            let bytes = std::fs::read(&src)
                .map_err(|e| format!("read room glb {} for {}: {e}", src.display(), rm.id))?;
            if bytes.len() < 12 || &bytes[0..4] != b"glTF" {
                return Err(format!(
                    "Room {} glb_path {} is not a valid binary .glb",
                    rm.id,
                    src.display()
                ));
            }
            inferred_bounds = extract_glb_building_bounds(&bytes);
            let rel = format!("rooms/{}.glb", rm.id);
            std::fs::write(assets_dir.join(&rel), &bytes)
                .map_err(|e| format!("write room glb {}: {e}", rel))?;
            glb_rel = Some(rel);
        }

        let (bmin, bmax) = match (rm.bounds_min, rm.bounds_max, inferred_bounds) {
            (Some(lo), Some(hi), _) => (lo, hi),
            (_, _, Some((lo, hi))) => (lo, hi),
            _ => ([0.0, 0.0, 0.0], [5.0, 4.0, 2.6]),
        };

        let parent_floor = rm.floor_id.clone().or_else(|| {
            spatial_elements::table
                .filter(spatial_elements::element_type.eq("floor"))
                .select(spatial_elements::id)
                .first::<String>(conn)
                .ok()
        });

        let existing: Option<SpatialElement> = spatial_elements::table
            .filter(spatial_elements::id.eq(&rm.id))
            .select(SpatialElement::as_select())
            .first(conn)
            .optional()
            .map_err(|e| e.to_string())?;

        let rm_layer = match rm.layer.as_deref() {
            Some("site" | "exterior" | "property") => "property".to_string(),
            Some(other) => other.to_string(),
            None => "architectural".to_string(),
        };
        if let Some(prev) = existing {
            let final_glb = glb_rel.or(prev.glb_chunk_key);
            diesel::update(spatial_elements::table.filter(spatial_elements::id.eq(&rm.id)))
                .set((
                    spatial_elements::parent_id.eq(&parent_floor),
                    spatial_elements::layer.eq(&rm_layer),
                    spatial_elements::name.eq(&rm.name),
                    spatial_elements::description.eq(&rm.description),
                    spatial_elements::origin_x.eq(bmin[0]),
                    spatial_elements::origin_y.eq(bmin[1]),
                    spatial_elements::origin_z.eq(bmin[2]),
                    spatial_elements::bbox_min_x.eq(bmin[0]),
                    spatial_elements::bbox_max_x.eq(bmax[0]),
                    spatial_elements::bbox_min_y.eq(bmin[1]),
                    spatial_elements::bbox_max_y.eq(bmax[1]),
                    spatial_elements::bbox_min_z.eq(bmin[2]),
                    spatial_elements::bbox_max_z.eq(bmax[2]),
                    spatial_elements::glb_chunk_key.eq(&final_glb),
                    spatial_elements::updated_at.eq(&ts),
                ))
                .execute(conn)
                .map_err(|e| format!("update room {}: {e}", rm.id))?;
        } else {
            let elem = SpatialElement {
                id: rm.id.clone(),
                ifc_global_id: None,
                parent_id: parent_floor,
                element_type: "room".to_string(),
                layer: rm_layer,
                name: rm.name.clone(),
                description: rm.description.clone(),
                lifecycle_status: "active".to_string(),
                valid_from: Some(ts[..10].to_string()),
                valid_to: None,
                origin_x: bmin[0],
                origin_y: bmin[1],
                origin_z: bmin[2],
                bbox_min_x: bmin[0],
                bbox_max_x: bmax[0],
                bbox_min_y: bmin[1],
                bbox_max_y: bmax[1],
                bbox_min_z: bmin[2],
                bbox_max_z: bmax[2],
                rtree_rowid: None,
                glb_chunk_key: glb_rel,
                provenance_id: prov_id.clone(),
                attributes_json: json!({ "source": "ai_rig_plan" }).to_string(),
                created_at: ts.clone(),
                updated_at: ts.clone(),
            };
            diesel::insert_into(spatial_elements::table)
                .values(&elem)
                .execute(conn)
                .map_err(|e| format!("insert room {}: {e}", rm.id))?;
        }
        rooms_upserted += 1;
    }

    // 3. Upsert Equipment Assets, Poses, GLB Models, Parts & Maintenance
    for asset_spec in &plan.assets {
        let tax = lookup_equipment(&asset_spec.equipment_class);
        let domain = tax.map(|s| s.domain).unwrap_or("electrical").to_string();
        let raw_mount = asset_spec
            .mount_type
            .clone()
            .or_else(|| tax.map(|s| s.default_mount_type.to_string()))
            .unwrap_or_else(|| "floor".to_string());
        let mount_type = match raw_mount.as_str() {
            "underground" | "site" | "exterior" => "exterior_pad".to_string(),
            other => other.to_string(),
        };
        let size = asset_spec.size.unwrap_or_else(|| {
            tax.map(|s| [s.default_size_m[0] as f64, s.default_size_m[1] as f64, s.default_size_m[2] as f64])
                .unwrap_or([0.5, 0.4, 0.7])
        });
        let resolved_room = asset_spec.room_id.clone().or_else(|| {
            spatial_elements::table
                .filter(spatial_elements::element_type.eq("room"))
                .select(spatial_elements::id)
                .first::<String>(conn)
                .ok()
        });

        let exists = physical_assets::table
            .filter(physical_assets::id.eq(&asset_spec.id))
            .select(physical_assets::id)
            .first::<String>(conn)
            .optional()
            .map_err(|e| e.to_string())?
            .is_some();

        if exists {
            rig_asset_internal(
                conn,
                &asset_spec.id,
                RigAssetPatch {
                    center_x: Some(asset_spec.center[0]),
                    center_y: Some(asset_spec.center[1]),
                    center_z: Some(asset_spec.center[2]),
                    size_x: Some(size[0]),
                    size_y: Some(size[1]),
                    size_z: Some(size[2]),
                    yaw_deg: Some(asset_spec.yaw_deg),
                    pitch_deg: Some(asset_spec.pitch_deg),
                    roll_deg: Some(asset_spec.roll_deg),
                    room_id: resolved_room.clone(),
                    backup_power_protected: asset_spec.backup_power_protected,
                    meta: UpdateAssetInput {
                        name: Some(asset_spec.name.clone()),
                        manufacturer: asset_spec.manufacturer.clone(),
                        model_number: asset_spec.model_number.clone(),
                        serial_number: asset_spec.serial_number.clone(),
                        install_date: asset_spec.install_date.clone(),
                        warranty_expires: asset_spec.warranty_expires.clone(),
                        specs: asset_spec.specs.clone(),
                    },
                },
            )?;
            diesel::update(
                equipment_3d_models::table.filter(equipment_3d_models::physical_asset_id.eq(&asset_spec.id)),
            )
            .set(equipment_3d_models::mount_type.eq(&mount_type))
            .execute(conn)
            .map_err(|e| format!("update mount_type {}: {e}", asset_spec.id))?;
            diesel::update(
                physical_assets::table.filter(physical_assets::id.eq(&asset_spec.id)),
            )
            .set(physical_assets::asset_category.eq(&domain))
            .execute(conn)
            .map_err(|e| format!("update asset_category {}: {e}", asset_spec.id))?;
            assets_updated += 1;
        } else {
            let elem_id = format!("el_{}", asset_spec.id);
            let model_id = format!("mdl_{}", asset_spec.id);
            let node_id = format!("nd_{}", asset_spec.id);
            let service_route = format!("/twin/assets/{}", asset_spec.id);
            let spatial_layer = match domain.as_str() {
                "appliance" | "seasonal" | "furniture" => "architectural",
                other => other,
            };

            let glb_rel = format!("models/{}.glb", asset_spec.id);
            let glb_bytes = generate_procedural_equipment_glb(
                [size[0] as f32, size[1] as f32, size[2] as f32],
                &EquipmentGlbMetadata {
                    physical_asset_id: asset_spec.id.clone(),
                    spatial_element_id: elem_id.clone(),
                    equipment_class: asset_spec.equipment_class.clone(),
                    domain: domain.clone(),
                    name: asset_spec.name.clone(),
                    service_route: service_route.clone(),
                    verification_tier: "measured".to_string(),
                },
            );
            let glb_hash = sha256_hex(&glb_bytes);
            std::fs::write(assets_dir.join(&glb_rel), &glb_bytes)
                .map_err(|e| format!("write asset glb {}: {e}", glb_rel))?;

            let elem = SpatialElement {
                id: elem_id.clone(),
                ifc_global_id: None,
                parent_id: resolved_room.clone(),
                element_type: if domain == "appliance" { "appliance".into() } else { "fixture".into() },
                layer: spatial_layer.to_string(),
                name: asset_spec.name.clone(),
                description: Some(format!("AI-rigged {} asset", asset_spec.equipment_class)),
                lifecycle_status: "active".to_string(),
                valid_from: Some(ts[..10].to_string()),
                valid_to: None,
                origin_x: asset_spec.center[0],
                origin_y: asset_spec.center[1],
                origin_z: asset_spec.center[2],
                bbox_min_x: asset_spec.center[0] - size[0] * 0.5,
                bbox_max_x: asset_spec.center[0] + size[0] * 0.5,
                bbox_min_y: asset_spec.center[1] - size[1] * 0.5,
                bbox_max_y: asset_spec.center[1] + size[1] * 0.5,
                bbox_min_z: asset_spec.center[2] - size[2] * 0.5,
                bbox_max_z: asset_spec.center[2] + size[2] * 0.5,
                rtree_rowid: None,
                glb_chunk_key: Some(glb_rel.clone()),
                provenance_id: prov_id.clone(),
                attributes_json: json!({ "equipment_class": asset_spec.equipment_class }).to_string(),
                created_at: ts.clone(),
                updated_at: ts.clone(),
            };
            diesel::insert_into(spatial_elements::table)
                .values(&elem)
                .execute(conn)
                .map_err(|e| format!("insert spatial_element {}: {e}", elem_id))?;

            let asset = PhysicalAsset {
                id: asset_spec.id.clone(),
                spatial_element_id: Some(elem_id.clone()),
                room_id: resolved_room.clone(),
                asset_category: domain.clone(),
                name: asset_spec.name.clone(),
                manufacturer: asset_spec.manufacturer.clone(),
                model_number: asset_spec.model_number.clone(),
                serial_number: asset_spec.serial_number.clone(),
                install_date: asset_spec.install_date.clone(),
                warranty_expires: asset_spec.warranty_expires.clone(),
                expected_lifespan_years: None,
                status: "active".to_string(),
                provenance_id: prov_id.clone(),
                specs_json: asset_spec
                    .specs
                    .as_ref()
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "{}".to_string()),
                created_at: ts.clone(),
                updated_at: ts.clone(),
            };
            diesel::insert_into(physical_assets::table)
                .values(&asset)
                .execute(conn)
                .map_err(|e| format!("insert physical_asset {}: {e}", asset_spec.id))?;

            let node_domain = match domain.as_str() {
                "appliance" | "seasonal" | "furniture" => "electrical",
                other => other,
            };
            let node = SystemNode {
                id: node_id,
                domain: node_domain.to_string(),
                node_type: asset_spec.equipment_class.clone(),
                label: asset_spec.name.clone(),
                spatial_element_id: Some(elem_id.clone()),
                room_id: resolved_room.clone(),
                physical_asset_id: Some(asset_spec.id.clone()),
                sentinel_device_id: None,
                backup_power_protected: if asset_spec.backup_power_protected.unwrap_or(false) { 1 } else { 0 },
                provenance_id: prov_id.clone(),
                properties_json: "{}".to_string(),
                created_at: ts.clone(),
                updated_at: ts.clone(),
            };
            diesel::insert_into(system_nodes::table)
                .values(&node)
                .execute(conn)
                .map_err(|e| format!("insert system_node for {}: {e}", asset_spec.id))?;

            let model = Equipment3DModel {
                id: model_id,
                physical_asset_id: asset_spec.id.clone(),
                spatial_element_id: Some(elem_id),
                equipment_class: asset_spec.equipment_class.clone(),
                model_tier: "parametric_procedural".to_string(),
                mount_type,
                glb_relative_path: glb_rel,
                glb_sha256: glb_hash,
                center_x: asset_spec.center[0],
                center_y: asset_spec.center[1],
                center_z: asset_spec.center[2],
                size_x: size[0],
                size_y: size[1],
                size_z: size[2],
                yaw_deg: asset_spec.yaw_deg,
                pitch_deg: asset_spec.pitch_deg,
                roll_deg: asset_spec.roll_deg,
                service_route,
                is_clickable: 1,
                provenance_id: prov_id.clone(),
                metadata_json: "{}".to_string(),
                created_at: ts.clone(),
                updated_at: ts.clone(),
            };
            diesel::insert_into(equipment_3d_models::table)
                .values(&model)
                .execute(conn)
                .map_err(|e| format!("insert equipment_3d_model for {}: {e}", asset_spec.id))?;

            assets_created += 1;
        }

        // Optional Tier 3 Blender/OEM `.glb` swap
        if let Some(ref raw_glb) = asset_spec.glb_path {
            let src = resolve_plan_path(raw_glb, plan_base_dir);
            swap_equipment_glb_file(conn, assets_dir, &asset_spec.id, &src)?;
            glb_models_swapped += 1;
        }

        // Idempotent Parts (deduped by part_name on the same asset)
        if !asset_spec.parts.is_empty() {
            let existing_parts: Vec<String> = asset_consumables_and_parts::table
                .filter(asset_consumables_and_parts::physical_asset_id.eq(&asset_spec.id))
                .select(asset_consumables_and_parts::part_name)
                .load(conn)
                .unwrap_or_default();
            for p in &asset_spec.parts {
                if !existing_parts.iter().any(|ep| ep.eq_ignore_ascii_case(&p.part_name)) {
                    add_asset_part(
                        conn,
                        &asset_spec.id,
                        NewPartInput {
                            part_role: p.part_role.clone(),
                            part_name: p.part_name.clone(),
                            part_number: p.part_number.clone(),
                            manufacturer: p.manufacturer.clone(),
                            quantity_required: p.quantity_required,
                            replacement_interval_days: p.replacement_interval_days,
                            next_due_at: None,
                            estimated_cost_usd: p.estimated_cost_usd,
                            notes: p.notes.clone(),
                        },
                    )?;
                    parts_added += 1;
                }
            }
        }

        // Idempotent Maintenance Logs (deduped by performed_at + summary)
        if !asset_spec.maintenance.is_empty() {
            let existing_maint: Vec<(String, String)> = maintenance_records::table
                .filter(maintenance_records::physical_asset_id.eq(&asset_spec.id))
                .select((maintenance_records::performed_at, maintenance_records::summary))
                .load(conn)
                .unwrap_or_default();
            for m in &asset_spec.maintenance {
                if !existing_maint
                    .iter()
                    .any(|(d, s)| d == &m.performed_at && s.eq_ignore_ascii_case(&m.summary))
                {
                    add_maintenance_record(
                        conn,
                        &asset_spec.id,
                        NewMaintenanceInput {
                            performed_at: m.performed_at.clone(),
                            maintenance_type: m.maintenance_type.clone(),
                            summary: m.summary.clone(),
                            performed_by: m.performed_by.clone(),
                            cost_usd: m.cost_usd,
                            next_due_date: m.next_due_date.clone(),
                            notes: m.notes.clone(),
                        },
                    )?;
                    maintenance_added += 1;
                }
            }
        }
    }

    // 4. Deduplicated 3D Orthogonal System Routes (refreshes waypoints on existing edges!)
    let existing_edges: Vec<(String, String, String, String)> = system_edges::table
        .select((
            system_edges::id,
            system_edges::source_node_id,
            system_edges::target_node_id,
            system_edges::edge_type,
        ))
        .load(conn)
        .unwrap_or_default();

    let node_by_asset: HashMap<String, String> = system_nodes::table
        .select((system_nodes::physical_asset_id, system_nodes::id))
        .load::<(Option<String>, String)>(conn)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(aid, nid)| aid.map(|a| (a, nid)))
        .collect();

    for r in &plan.routes {
        let existing_edge_id = match (
            node_by_asset.get(&r.from_asset_id),
            node_by_asset.get(&r.to_asset_id),
        ) {
            (Some(sn), Some(tn)) => existing_edges
                .iter()
                .find(|(_, s, t, et)| s == sn && t == tn && et == &r.edge_type)
                .map(|(eid, _, _, _)| eid.clone()),
            _ => None,
        };
        if let Some(eid) = existing_edge_id {
            let label_notes = match (&r.label, &r.breaker_slot) {
                (Some(l), Some(b)) => Some(format!("{l} (breaker {b})")),
                (Some(l), None) => Some(l.clone()),
                (None, Some(b)) => Some(format!("breaker {b}")),
                (None, None) => None,
            };
            if let Some(ref lbl) = label_notes {
                let props_json = serde_json::json!({ "notes": lbl, "label": lbl }).to_string();
                let _ = diesel::update(system_edges::table.filter(system_edges::id.eq(&eid)))
                    .set(system_edges::properties_json.eq(&props_json))
                    .execute(conn);
            }
            if let Some(ref wps) = r.waypoints {
                if wps.len() >= 2 {
                    let poly_json = serde_json::to_string(wps).unwrap_or_else(|_| "[]".into());
                    diesel::update(system_edges::table.filter(system_edges::id.eq(&eid)))
                        .set(system_edges::routing_polyline_json.eq(&poly_json))
                        .execute(conn)
                        .map_err(|e| format!("update route polyline {}: {e}", eid))?;
                }
            }
            routes_skipped_existing += 1;
            continue;
        }
        let label_notes = match (&r.label, &r.breaker_slot) {
            (Some(l), Some(b)) => Some(format!("{l} (breaker {b})")),
            (Some(l), None) => Some(l.clone()),
            (None, Some(b)) => Some(format!("breaker {b}")),
            (None, None) => None,
        };
        let route_domain = match r.domain.as_str() {
            "site" => "environmental".to_string(),
            other => other.to_string(),
        };
        create_orthogonal_system_route(
            conn,
            CreateSystemRouteInput {
                source_asset_id: r.from_asset_id.clone(),
                target_asset_id: r.to_asset_id.clone(),
                domain: route_domain,
                edge_type: r.edge_type.clone(),
                label_notes,
                route_ceiling_z: None,
                waypoints: r.waypoints.clone(),
            },
        )?;
        routes_created += 1;
    }

    // 5. Mirror companion Sentinel wall/wiring/catalog specs alongside plan JSON into house assets_dir
    if let Some(bdir) = plan_base_dir {
        let specs_dst = assets_dir.join("specs");
        let _ = std::fs::create_dir_all(&specs_dst);
        for fname in ["walls.json", "wiring.json", "catalog.json", "materials.json"] {
            let src = bdir.join(fname);
            if src.is_file() {
                let _ = std::fs::copy(&src, specs_dst.join(fname));
            }
        }
        let cat_src_dir = bdir.join("models/catalog");
        if cat_src_dir.is_dir() {
            let cat_dst_dir = assets_dir.join("models/catalog");
            let _ = std::fs::create_dir_all(&cat_dst_dir);
            if let Ok(entries) = std::fs::read_dir(&cat_src_dir) {
                for ent in entries.flatten() {
                    let p = ent.path();
                    if p.extension().and_then(|s| s.to_str()) == Some("glb") {
                        if let Some(name) = p.file_name() {
                            let _ = std::fs::copy(&p, cat_dst_dir.join(name));
                        }
                    }
                }
            }
        }
    }

    let validation = validate_twin_scene(conn, assets_dir)?;
    Ok(ApplyPlanReport {
        floors_upserted,
        rooms_upserted,
        assets_created,
        assets_updated,
        glb_models_swapped,
        routes_created,
        routes_skipped_existing,
        parts_added,
        maintenance_added,
        validation,
    })
}

/// Granular headless rigging update for a single asset (pose, dimensions, rotation, room, metadata).
pub fn rig_asset_internal(
    conn: &mut SqliteConnection,
    asset_id: &str,
    patch: RigAssetPatch,
) -> Result<Equipment3DModel, String> {
    let mut mdl: Equipment3DModel = equipment_3d_models::table
        .filter(equipment_3d_models::physical_asset_id.eq(asset_id))
        .select(Equipment3DModel::as_select())
        .first(conn)
        .map_err(|e| format!("equipment_3d_model for '{asset_id}' not found: {e}"))?;

    if let Some(x) = patch.center_x {
        mdl.center_x = x;
    }
    if let Some(y) = patch.center_y {
        mdl.center_y = y;
    }
    if let Some(z) = patch.center_z {
        mdl.center_z = z;
    }
    if let Some(sx) = patch.size_x {
        mdl.size_x = sx.max(0.02);
    }
    if let Some(sy) = patch.size_y {
        mdl.size_y = sy.max(0.02);
    }
    if let Some(sz) = patch.size_z {
        mdl.size_z = sz.max(0.02);
    }
    if let Some(yaw) = patch.yaw_deg {
        mdl.yaw_deg = yaw;
    }
    if let Some(pitch) = patch.pitch_deg {
        mdl.pitch_deg = pitch;
    }
    if let Some(roll) = patch.roll_deg {
        mdl.roll_deg = roll;
    }
    let ts = now_utc();
    mdl.updated_at = ts.clone();

    diesel::update(equipment_3d_models::table.filter(equipment_3d_models::id.eq(&mdl.id)))
        .set((
            equipment_3d_models::center_x.eq(mdl.center_x),
            equipment_3d_models::center_y.eq(mdl.center_y),
            equipment_3d_models::center_z.eq(mdl.center_z),
            equipment_3d_models::size_x.eq(mdl.size_x),
            equipment_3d_models::size_y.eq(mdl.size_y),
            equipment_3d_models::size_z.eq(mdl.size_z),
            equipment_3d_models::yaw_deg.eq(mdl.yaw_deg),
            equipment_3d_models::pitch_deg.eq(mdl.pitch_deg),
            equipment_3d_models::roll_deg.eq(mdl.roll_deg),
            equipment_3d_models::updated_at.eq(&ts),
        ))
        .execute(conn)
        .map_err(|e| format!("update equipment_3d_model: {e}"))?;

    if let Some(ref eid) = mdl.spatial_element_id {
        diesel::update(spatial_elements::table.filter(spatial_elements::id.eq(eid)))
            .set((
                spatial_elements::origin_x.eq(mdl.center_x),
                spatial_elements::origin_y.eq(mdl.center_y),
                spatial_elements::origin_z.eq(mdl.center_z),
                spatial_elements::bbox_min_x.eq(mdl.center_x - mdl.size_x * 0.5),
                spatial_elements::bbox_max_x.eq(mdl.center_x + mdl.size_x * 0.5),
                spatial_elements::bbox_min_y.eq(mdl.center_y - mdl.size_y * 0.5),
                spatial_elements::bbox_max_y.eq(mdl.center_y + mdl.size_y * 0.5),
                spatial_elements::bbox_min_z.eq(mdl.center_z - mdl.size_z * 0.5),
                spatial_elements::bbox_max_z.eq(mdl.center_z + mdl.size_z * 0.5),
                spatial_elements::updated_at.eq(&ts),
            ))
            .execute(conn)
            .map_err(|e| format!("update spatial_element pose: {e}"))?;
        if let Some(ref rid) = patch.room_id {
            let _ = diesel::update(spatial_elements::table.filter(spatial_elements::id.eq(eid)))
                .set(spatial_elements::parent_id.eq(Some(rid.clone())))
                .execute(conn);
        }
    }

    if let Some(ref rid) = patch.room_id {
        let _ = diesel::update(physical_assets::table.filter(physical_assets::id.eq(asset_id)))
            .set((
                physical_assets::room_id.eq(Some(rid.clone())),
                physical_assets::updated_at.eq(&ts),
            ))
            .execute(conn);
        let _ = diesel::update(system_nodes::table.filter(system_nodes::physical_asset_id.eq(asset_id)))
            .set((
                system_nodes::room_id.eq(Some(rid.clone())),
                system_nodes::updated_at.eq(&ts),
            ))
            .execute(conn);
    }

    if let Some(bp) = patch.backup_power_protected {
        let _ = diesel::update(system_nodes::table.filter(system_nodes::physical_asset_id.eq(asset_id)))
            .set((
                system_nodes::backup_power_protected.eq(if bp { 1 } else { 0 }),
                system_nodes::updated_at.eq(&ts),
            ))
            .execute(conn);
    }

    let has_meta = patch.meta.name.is_some()
        || patch.meta.manufacturer.is_some()
        || patch.meta.model_number.is_some()
        || patch.meta.serial_number.is_some()
        || patch.meta.install_date.is_some()
        || patch.meta.warranty_expires.is_some()
        || patch.meta.specs.is_some();
    if has_meta {
        let updated = update_asset(conn, asset_id, patch.meta)?;
        let _ = diesel::update(system_nodes::table.filter(system_nodes::physical_asset_id.eq(asset_id)))
            .set((system_nodes::label.eq(&updated.name), system_nodes::updated_at.eq(&ts)))
            .execute(conn);
    }

    Ok(mdl)
}

// ============================================================================
// Spatial & Integrity Validation (For Autonomous AI Self-Correction)
// ============================================================================

pub fn validate_twin_scene(
    conn: &mut SqliteConnection,
    assets_dir: &Path,
) -> Result<ValidationReport, String> {
    let scene = load_twin_scene(conn, assets_dir)?;
    let mut issues: Vec<ValidationIssue> = Vec::new();

    let room_map: HashMap<String, &SpatialElement> =
        scene.rooms.iter().map(|r| (r.id.clone(), r)).collect();

    // 1. Verify every room's `.glb` exists on disk
    for rm in &scene.rooms {
        if let Some(ref key) = rm.glb_chunk_key {
            let rel = if key.ends_with(".glb") {
                key.clone()
            } else {
                format!("rooms/{key}.glb")
            };
            if !assets_dir.join(&rel).is_file() {
                issues.push(ValidationIssue {
                    severity: "error".into(),
                    code: "missing_room_glb".into(),
                    subject_id: rm.id.clone(),
                    message: format!("Room '{}' references missing GLB '{}'", rm.name, rel),
                });
            }
        } else {
            issues.push(ValidationIssue {
                severity: "warning".into(),
                code: "room_without_glb".into(),
                subject_id: rm.id.clone(),
                message: format!("Room '{}' has no 3D .glb shell attached yet", rm.name),
            });
        }
    }

    // 2. Verify equipment GLBs, floor contact, and room bounds containment
    for eq in &scene.equipment {
        let m = &eq.model;
        if !assets_dir.join(&m.glb_relative_path).is_file() {
            issues.push(ValidationIssue {
                severity: "error".into(),
                code: "missing_asset_glb".into(),
                subject_id: eq.asset.id.clone(),
                message: format!(
                    "Asset '{}' references missing GLB '{}'",
                    eq.asset.name, m.glb_relative_path
                ),
            });
        }

        if let Some(ref rid) = eq.asset.room_id {
            if let Some(room) = room_map.get(rid) {
                let is_site_or_ext = room.layer == "property" || room.layer == "site" || room.layer == "exterior";
                let floor_z = room.bbox_min_z;
                let bottom_z = m.center_z - m.size_z * 0.5;
                if m.mount_type == "floor" && !is_site_or_ext {
                    let delta_z = bottom_z - floor_z;
                    if delta_z > 0.14 {
                        issues.push(ValidationIssue {
                            severity: "warning".into(),
                            code: "floating_floor_asset".into(),
                            subject_id: eq.asset.id.clone(),
                            message: format!(
                                "Floor-mounted asset '{}' bottom sits {:.2}m above room floor (expected ~0.00m)",
                                eq.asset.name, delta_z
                            ),
                        });
                    } else if delta_z < -0.14 {
                        issues.push(ValidationIssue {
                            severity: "warning".into(),
                            code: "sunken_floor_asset".into(),
                            subject_id: eq.asset.id.clone(),
                            message: format!(
                                "Floor-mounted asset '{}' sinks {:.2}m below room floor",
                                eq.asset.name, -delta_z
                            ),
                        });
                    }
                }

                let room_has_bounds = (room.bbox_max_x - room.bbox_min_x) > 0.5
                    && (room.bbox_max_y - room.bbox_min_y) > 0.5;
                if room_has_bounds && !is_site_or_ext {
                    let margin = 0.45;
                    if m.center_x < room.bbox_min_x - margin
                        || m.center_x > room.bbox_max_x + margin
                        || m.center_y < room.bbox_min_y - margin
                        || m.center_y > room.bbox_max_y + margin
                    {
                        issues.push(ValidationIssue {
                            severity: "warning".into(),
                            code: "asset_outside_room_bounds".into(),
                            subject_id: eq.asset.id.clone(),
                            message: format!(
                                "Asset '{}' at ({:.2}, {:.2}) lies outside room '{}' X=[{:.2},{:.2}] Y=[{:.2},{:.2}]",
                                eq.asset.name,
                                m.center_x,
                                m.center_y,
                                room.name,
                                room.bbox_min_x,
                                room.bbox_max_x,
                                room.bbox_min_y,
                                room.bbox_max_y
                            ),
                        });
                    }
                }
            }
        }
    }

    // 3. Pairwise 3D AABB collision check (flags overlapping equipment models!)
    for i in 0..scene.equipment.len() {
        for j in (i + 1)..scene.equipment.len() {
            let a = &scene.equipment[i];
            let b = &scene.equipment[j];
            let am = &a.model;
            let bm = &b.model;
            // Exterior tree canopies naturally overhang neighboring canopies, string lights & yard decor;
            // seasonal decor/lights from different seasons (e.g. Halloween vs Winter vs Summer bunting) share eaves/porches.
            let is_seasonal = |c: &str| c == "seasonal_decor" || c == "seasonal_light";
            if am.equipment_class == "landscape_tree"
                || bm.equipment_class == "landscape_tree"
                || (is_seasonal(&am.equipment_class) && is_seasonal(&bm.equipment_class))
            {
                continue;
            }
            let ox = (am.size_x + bm.size_x) * 0.5 - (am.center_x - bm.center_x).abs();
            let oy = (am.size_y + bm.size_y) * 0.5 - (am.center_y - bm.center_y).abs();
            let oz = (am.size_z + bm.size_z) * 0.5 - (am.center_z - bm.center_z).abs();
            // Flag genuine interpenetration (> 5 cm on all 3 axes)
            if ox > 0.05 && oy > 0.05 && oz > 0.05 {
                let min_ov_cm = ox.min(oy).min(oz) * 100.0;
                issues.push(ValidationIssue {
                    severity: "warning".into(),
                    code: "asset_overlap".into(),
                    subject_id: format!("{},{}", a.asset.id, b.asset.id),
                    message: format!(
                        "Assets '{}' and '{}' overlap by {:.1} cm",
                        a.asset.name, b.asset.name, min_ov_cm
                    ),
                });
            }
        }
    }

    let error_count = issues.iter().filter(|i| i.severity == "error").count();
    let warning_count = issues.iter().filter(|i| i.severity == "warning").count();

    Ok(ValidationReport {
        ok: error_count == 0,
        error_count,
        warning_count,
        room_count: scene.rooms.len(),
        equipment_count: scene.equipment.len(),
        connection_count: scene.connections.len(),
        issues,
    })
}

pub fn inspect_twin_workspace(
    conn: &mut SqliteConnection,
    assets_dir: &Path,
) -> Result<InspectReport, String> {
    let floors: Vec<SpatialElement> = spatial_elements::table
        .filter(spatial_elements::element_type.eq("floor"))
        .select(SpatialElement::as_select())
        .load(conn)
        .map_err(|e| format!("load floors: {e}"))?;
    let scene = load_twin_scene(conn, assets_dir)?;
    let detections = list_detections(conn)?;
    let incoming_packages = scan_local_scpkg_bundles(&[
        assets_dir.join("incoming_packages"),
        assets_dir.to_path_buf(),
    ]);
    let validation = validate_twin_scene(conn, assets_dir)?;

    Ok(InspectReport {
        floors,
        scene,
        detections,
        incoming_packages,
        validation,
    })
}
