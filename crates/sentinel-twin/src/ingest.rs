use std::path::Path;

use diesel::prelude::*;
use diesel::sqlite::SqliteConnection;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::asset_library::{list_library_assets, LibraryAssetItem};
use crate::db::{approve_detection_and_mint_model, now_utc, sha256_hex, swap_equipment_glb_file, ApproveDetectionInput};
use crate::glb_builder::{convert_obj_to_glb, generate_room_shell_glb};
use crate::lidar_lift::{lift_bbox_to_3d_obb, FrameMeta, Obb3D};
use crate::models::{Equipment3DModel, EquipmentDetection, PhysicalAsset, ProvenanceRecord, SpatialElement};
use crate::schema::{
    equipment_3d_models, equipment_detection_queue, physical_assets, provenance_records,
    spatial_elements,
};
use crate::shell_builder::{build_house_shell_from_spec, parse_roomplan_structure_to_spec};
use crate::taxonomy::lookup_equipment;
use crate::vision::{detect_equipment_in_image, VisionConfig, VisionProviderKind};

#[derive(Debug, Deserialize)]
struct ScpkgManifest {
    package_id: String,
    capture_session_id: String,
    #[serde(default)]
    capture_mode: Option<String>,
    zone_hint: String,
    space_hint: Option<String>,
    #[serde(default)]
    frames: Vec<FrameMeta>,
    #[serde(default)]
    anchors: Vec<Value>,
    #[serde(default)]
    annotations: Vec<ScpkgAnnotation>,
    #[serde(default)]
    artifacts: Vec<ScpkgArtifact>,
}

#[derive(Debug, Deserialize)]
struct ScpkgAnnotation {
    label: String,
    layer: Option<String>,
    frame_id: Option<String>,
    position_session: Option<[f64; 3]>,
    notes: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ScpkgArtifact {
    relative_path: String,
    sha256: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct IngestReport {
    pub package_id: String,
    pub room_id: Option<String>,
    pub room_name: String,
    pub matched_existing_room: bool,
    pub verified_artifacts: usize,
    pub apriltag_anchors: usize,
    pub converted_mesh_glb: Option<String>,
    pub queued_detections: usize,
    pub reconciled_matches: usize,
    pub auto_approved: usize,
}

#[derive(Debug, Clone, Default)]
pub struct IngestOptions {
    pub max_frames: usize,
    /// Optional confidence threshold (e.g. `Some(0.90)`) to auto-approve & Blender-mint high-confidence hits.
    pub auto_approve_threshold: Option<f64>,
}

/// Computes the canonical Building Z-up AABB (`[min_x, max_x, min_y, max_y, min_z, max_z]`)
/// from an ARKit Y-up Wavefront `.obj` mesh (`(x, y, z)_arkit -> (x, -z, y)_bldg`).
fn compute_obj_bldg_aabb(obj_text: &str) -> [f64; 6] {
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut min_z = f64::INFINITY;
    let mut max_z = f64::NEG_INFINITY;

    for line in obj_text.lines() {
        if let Some(rest) = line.trim().strip_prefix("v ") {
            let nums: Vec<f64> = rest
                .split_whitespace()
                .filter_map(|s| s.parse::<f64>().ok())
                .collect();
            if nums.len() >= 3 {
                let bx = nums[0];
                let by = -nums[2];
                let bz = nums[1];
                min_x = min_x.min(bx);
                max_x = max_x.max(bx);
                min_y = min_y.min(by);
                max_y = max_y.max(by);
                min_z = min_z.min(bz);
                max_z = max_z.max(bz);
            }
        }
    }
    if !min_x.is_finite() {
        [0.0, 4.0, 0.0, 4.0, 0.0, 2.5]
    } else {
        [min_x, max_x, min_y, max_y, min_z, max_z]
    }
}

/// Verifies an `.scpkg` bundle's SHA-256 artifacts, converts `mesh/scene_mesh.obj` (or RoomPlan
/// `roomplan/room.json`) -> `assets/rooms/<pkg>.glb`, registers the real Room in `spatial_elements`
/// so it immediately appears in 3D Metal PBR & Three.js, lifts manual annotations & AprilTag anchors,
/// and runs the chosen Vision/OCR backend (Ollama / MLX / Gemini) with LiDAR 3D OBB lifting.
pub async fn ingest_scpkg(
    conn: &mut SqliteConnection,
    pkg_dir: &Path,
    assets_dir: &Path,
    vision_cfg: &VisionConfig,
    max_frames: usize,
) -> Result<IngestReport, String> {
    ingest_scpkg_with_progress(
        conn,
        pkg_dir,
        assets_dir,
        vision_cfg,
        IngestOptions {
            max_frames: max_frames.max(1),
            auto_approve_threshold: None,
        },
        |_, _| {},
    )
    .await
}

/// Full AI-assisted `.scpkg` ingestion with existing-room matching, pinned-frame priority,
/// existing-asset deduplication/reconciliation, optional high-confidence auto-approval,
/// and live progress callback `(fraction_0_to_1, status_detail)`.
pub async fn ingest_scpkg_with_progress<F>(
    conn: &mut SqliteConnection,
    pkg_dir: &Path,
    assets_dir: &Path,
    vision_cfg: &VisionConfig,
    opts: IngestOptions,
    mut on_progress: F,
) -> Result<IngestReport, String>
where
    F: FnMut(f32, &str),
{
    on_progress(0.05, "Reading manifest & verifying SHA-256 checksums…");
    let manifest_text = std::fs::read_to_string(pkg_dir.join("manifest.json"))
        .map_err(|e| format!("read manifest.json: {e}"))?;
    let manifest: ScpkgManifest =
        serde_json::from_str(&manifest_text).map_err(|e| format!("parse manifest.json: {e}"))?;

    // 1. Verify every artifact SHA-256
    for art in &manifest.artifacts {
        let p = pkg_dir.join(&art.relative_path);
        let bytes = std::fs::read(&p)
            .map_err(|e| format!("missing artifact {}: {e}", art.relative_path))?;
        let actual = sha256_hex(&bytes);
        if actual != art.sha256 {
            return Err(format!(
                "SHA-256 mismatch for {}: expected {}, got {}",
                art.relative_path, art.sha256, actual
            ));
        }
    }

    let ts = now_utc();
    let raw_room_name = manifest
        .space_hint
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("{} Space", manifest.zone_hint));
    let safe_slug: String = manifest
        .package_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c.to_ascii_lowercase() } else { '_' })
        .collect();
    let prov_id = format!("prov_scpkg_{safe_slug}");

    // 2. Smart Spatial Routing: try matching an existing room in the house before spawning a new room!
    on_progress(0.15, "Matching scan to existing house room…");
    let existing_rooms: Vec<SpatialElement> = spatial_elements::table
        .filter(spatial_elements::element_type.eq("room"))
        .select(SpatialElement::as_select())
        .load(conn)
        .unwrap_or_default();

    let matched_room = match_existing_room(
        &existing_rooms,
        &raw_room_name,
        &manifest.zone_hint,
        manifest.capture_mode.as_deref(),
    );
    let matched_existing_room = matched_room.is_some();

    let mut converted_mesh_glb: Option<String> = None;
    let apriltag_anchors = manifest.anchors.len();

    let (room_id, room_name, room_aabb) = if let Some(ref rm) = matched_room {
        let aabb = [
            rm.bbox_min_x,
            rm.bbox_max_x,
            rm.bbox_min_y,
            rm.bbox_max_y,
            rm.bbox_min_z,
            rm.bbox_max_z,
        ];
        (rm.id.clone(), rm.name.clone(), aabb)
    } else {
        let rid = format!("rm_{safe_slug}");
        let mut aabb = [0.0, 4.0, 0.0, 3.5, 0.0, 2.5];
        let obj_path = pkg_dir.join("mesh/scene_mesh.obj");
        let structure_json_path = pkg_dir.join("roomplan/structure.json");
        let roomplan_json_path = pkg_dir.join("roomplan/room.json");
        if structure_json_path.is_file() {
            // Multi-room RoomPlan StructureBuilder package -> auto-build full Interior + Exterior + Framing layers!
            if let Ok(mut spec) = parse_roomplan_structure_to_spec(pkg_dir, &raw_room_name) {
                spec.floor_id = map_zone_to_floor_id(&manifest.zone_hint);
                spec.generate_exterior = true;
                spec.generate_framing = true;
                if let Ok(_rep) = build_house_shell_from_spec(conn, assets_dir, &spec) {
                    let min_x = spec.walls.iter().map(|w| w.x0.min(w.x1)).fold(f64::INFINITY, f64::min);
                    let max_x = spec.walls.iter().map(|w| w.x0.max(w.x1)).fold(f64::NEG_INFINITY, f64::max);
                    let min_y = spec.walls.iter().map(|w| w.y0.min(w.y1)).fold(f64::INFINITY, f64::min);
                    let max_y = spec.walls.iter().map(|w| w.y0.max(w.y1)).fold(f64::NEG_INFINITY, f64::max);
                    if min_x.is_finite() {
                        aabb = [min_x, max_x, min_y, max_y, spec.elevation_z, spec.elevation_z + spec.ceiling_height_m];
                    }
                    let rel = format!("rooms/{}_parametric_interior.glb", spec.floor_id);
                    if assets_dir.join(&rel).is_file() {
                        converted_mesh_glb = Some(rel);
                    }
                }
            }
        } else if obj_path.is_file() {
            let obj_text = std::fs::read_to_string(&obj_path).map_err(|e| format!("read obj: {e}"))?;
            aabb = compute_obj_bldg_aabb(&obj_text);
            if let Ok(glb_bytes) = convert_obj_to_glb(&obj_text, &manifest.package_id) {
                let rooms_dir = assets_dir.join("rooms");
                std::fs::create_dir_all(&rooms_dir).map_err(|e| format!("create rooms dir: {e}"))?;
                let rel = format!("rooms/{}.glb", manifest.package_id);
                std::fs::write(assets_dir.join(&rel), &glb_bytes)
                    .map_err(|e| format!("write room glb: {e}"))?;
                converted_mesh_glb = Some(rel);
            }
        } else if roomplan_json_path.is_file() {
            // Single-room RoomPlan parametric build (with Blender architectural walls/openings when available)
            let mut built_parametric = false;
            if let Ok(mut spec) = parse_roomplan_structure_to_spec(pkg_dir, &raw_room_name) {
                spec.floor_id = map_zone_to_floor_id(&manifest.zone_hint);
                spec.generate_exterior = manifest.capture_mode.as_deref() == Some("roomplan_structure");
                spec.generate_framing = manifest.capture_mode.as_deref() == Some("roomplan_structure");
                if build_house_shell_from_spec(conn, assets_dir, &spec).is_ok() {
                    let min_x = spec.walls.iter().map(|w| w.x0.min(w.x1)).fold(f64::INFINITY, f64::min);
                    let max_x = spec.walls.iter().map(|w| w.x0.max(w.x1)).fold(f64::NEG_INFINITY, f64::max);
                    let min_y = spec.walls.iter().map(|w| w.y0.min(w.y1)).fold(f64::INFINITY, f64::min);
                    let max_y = spec.walls.iter().map(|w| w.y0.max(w.y1)).fold(f64::NEG_INFINITY, f64::max);
                    if min_x.is_finite() {
                        aabb = [min_x, max_x, min_y, max_y, spec.elevation_z, spec.elevation_z + spec.ceiling_height_m];
                    }
                    let rel = format!("rooms/{}_parametric_interior.glb", spec.floor_id);
                    if assets_dir.join(&rel).is_file() {
                        converted_mesh_glb = Some(rel);
                        built_parametric = true;
                    }
                }
            }
            if !built_parametric {
                let (w_m, d_m, h_m) = estimate_roomplan_dimensions(&roomplan_json_path);
                aabb = [0.0, w_m, 0.0, d_m, 0.0, h_m];
                let glb_bytes = generate_room_shell_glb(&rid, w_m as f32, d_m as f32, h_m as f32);
                let rooms_dir = assets_dir.join("rooms");
                std::fs::create_dir_all(&rooms_dir).map_err(|e| format!("create rooms dir: {e}"))?;
                let rel = format!("rooms/{}.glb", manifest.package_id);
                std::fs::write(assets_dir.join(&rel), &glb_bytes)
                    .map_err(|e| format!("write roomplan glb: {e}"))?;
                converted_mesh_glb = Some(rel);
            }
        }
        (rid, raw_room_name.clone(), aabb)
    };

    // 3. Register Provenance (and Room only if it's net-new)
    let prov = ProvenanceRecord {
        id: prov_id.clone(),
        verification_tier: "measured".to_string(),
        source_type: "lidar_scan".to_string(),
        source_manifest_id: Some(manifest.package_id.clone()),
        capture_date: Some(ts[..10].to_string()),
        revision: 1,
        verification_status: "verified".to_string(),
        estimated_accuracy_mm: Some(20.0),
        confidence: 0.94,
        notes: Some(format!(
            "Ingested from iPhone Sentinel Capture ({}) mode={}",
            manifest.package_id,
            manifest.capture_mode.as_deref().unwrap_or("arkit_spatial")
        )),
        created_at: ts.clone(),
        updated_at: ts.clone(),
    };
    let _ = diesel::insert_or_ignore_into(provenance_records::table)
        .values(&prov)
        .execute(conn);

    if !matched_existing_room {
        let floor_id = map_zone_to_floor_id(&manifest.zone_hint);
        let floor_exists: bool = spatial_elements::table
            .filter(spatial_elements::id.eq(&floor_id))
            .count()
            .get_result::<i64>(conn)
            .unwrap_or(0)
            > 0;
        if !floor_exists {
            let floor_elem = SpatialElement {
                id: floor_id.clone(),
                ifc_global_id: None,
                parent_id: None,
                element_type: "floor".to_string(),
                layer: "architectural".to_string(),
                name: format!("Level ({})", manifest.zone_hint),
                description: Some("Auto-created floor from .scpkg zone_hint".to_string()),
                lifecycle_status: "active".to_string(),
                valid_from: Some(ts[..10].to_string()),
                valid_to: None,
                origin_x: 0.0,
                origin_y: 0.0,
                origin_z: 0.0,
                bbox_min_x: room_aabb[0],
                bbox_max_x: room_aabb[1],
                bbox_min_y: room_aabb[2],
                bbox_max_y: room_aabb[3],
                bbox_min_z: room_aabb[4],
                bbox_max_z: room_aabb[5],
                rtree_rowid: None,
                glb_chunk_key: None,
                provenance_id: prov_id.clone(),
                attributes_json: json!({ "zone_hint": manifest.zone_hint }).to_string(),
                created_at: ts.clone(),
                updated_at: ts.clone(),
            };
            let _ = diesel::insert_or_ignore_into(spatial_elements::table)
                .values(&floor_elem)
                .execute(conn);
        }

        let room_elem = SpatialElement {
            id: room_id.clone(),
            ifc_global_id: None,
            parent_id: Some(floor_id),
            element_type: "room".to_string(),
            layer: "architectural".to_string(),
            name: room_name.clone(),
            description: Some(format!(
                "LiDAR scan '{}' ({} frames, {} AprilTag anchors)",
                manifest.package_id,
                manifest.frames.len(),
                apriltag_anchors
            )),
            lifecycle_status: "active".to_string(),
            valid_from: Some(ts[..10].to_string()),
            valid_to: None,
            origin_x: room_aabb[0],
            origin_y: room_aabb[2],
            origin_z: room_aabb[4],
            bbox_min_x: room_aabb[0],
            bbox_max_x: room_aabb[1],
            bbox_min_y: room_aabb[2],
            bbox_max_y: room_aabb[3],
            bbox_min_z: room_aabb[4],
            bbox_max_z: room_aabb[5],
            rtree_rowid: None,
            glb_chunk_key: converted_mesh_glb.clone(),
            provenance_id: prov_id,
            attributes_json: json!({
                "source_package_id": manifest.package_id,
                "capture_mode": manifest.capture_mode,
                "apriltag_anchors": apriltag_anchors,
            })
            .to_string(),
            created_at: ts.clone(),
            updated_at: ts.clone(),
        };
        let _ = diesel::insert_or_ignore_into(spatial_elements::table)
            .values(&room_elem)
            .execute(conn);
        if let Some(ref glb_key) = converted_mesh_glb {
            let _ = diesel::update(spatial_elements::table.filter(spatial_elements::id.eq(&room_id)))
                .set((
                    spatial_elements::glb_chunk_key.eq(Some(glb_key.clone())),
                    spatial_elements::updated_at.eq(&ts),
                ))
                .execute(conn);
        }
    }

    // Load existing assets + shared Global/Local Asset Library for smart reconciliation & real-GLB matching!
    let existing_assets: Vec<(PhysicalAsset, Equipment3DModel)> = physical_assets::table
        .inner_join(
            equipment_3d_models::table
                .on(equipment_3d_models::physical_asset_id.eq(physical_assets::id)),
        )
        .select((PhysicalAsset::as_select(), Equipment3DModel::as_select()))
        .load(conn)
        .unwrap_or_default();
    let library_assets: Vec<LibraryAssetItem> = list_library_assets(assets_dir);

    let mut queued = 0usize;
    let mut reconciled_matches = 0usize;
    let mut auto_approved = 0usize;
    let mut queued_det_ids: Vec<(String, f64)> = Vec::new();
    let mut placed_centers: Vec<(String, [f64; 3])> = Vec::new();

    // 4. Lift manual .scpkg annotations into the review queue
    on_progress(0.25, "Lifting iPhone manual pins & annotations…");
    for ann in &manifest.annotations {
        let inferred_class = infer_class_from_annotation(&ann.label, ann.layer.as_deref());
        let spec = lookup_equipment(inferred_class);
        let domain = spec
            .map(|s| s.domain)
            .unwrap_or_else(|| ann.layer.as_deref().unwrap_or("electrical"));
        let mut obb = ann.position_session.map(|p| {
            let sz = spec.map(|s| s.default_size_m).unwrap_or([0.4, 0.3, 0.5]);
            Obb3D {
                center: [p[0], -p[2], p[1]], // ARKit Y-up -> Building Z-up
                size: [sz[0] as f64, sz[1] as f64, sz[2] as f64],
                yaw_deg: 0.0,
                valid_depth_points: 1,
            }
        });
        if matched_existing_room {
            if let Some(ref mut o) = obb {
                clamp_center_into_room(&mut o.center, room_aabb);
            }
        }
        let mut specs_map = serde_json::Map::new();
        specs_map.insert("matched_room_id".to_string(), json!(room_id));
        if let Some(ref n) = ann.notes {
            specs_map.insert("notes".to_string(), json!(n));
        }
        let full_ann_text = format!(
            "{} {}",
            ann.label,
            ann.notes.as_deref().unwrap_or("")
        );
        let tree_match = crate::tree_catalog::parse_tree_species_from_text(&full_ann_text);
        if let Some((sp, is_sap)) = tree_match {
            if let Some(tree_obj) = crate::tree_catalog::build_tree_specs_json(sp, is_sap, None).as_object() {
                for (k, v) in tree_obj {
                    specs_map.insert(k.clone(), v.clone());
                }
            }
        }
        // Walk-and-Talk Voice Tag MEP Relationship Extraction (e.g. "Main shutoff valve, feeds water heater")
        let mut enriched_notes = ann.notes.clone();
        if ann.layer.as_deref() == Some("voice_note") {
            let full_voice = format!(
                "{} {}",
                ann.label,
                ann.notes.as_deref().unwrap_or("")
            );
            specs_map.insert("voice_transcript".to_string(), json!(full_voice.trim()));
            if let Some((verb, target_phrase)) = extract_voice_mep_relation(&full_voice) {
                specs_map.insert(
                    "voice_mep_relation".to_string(),
                    json!({ "verb": verb, "target": target_phrase }),
                );
                let rel_note = format!("Voice MEP link: {verb} → {target_phrase}");
                enriched_notes = Some(match enriched_notes {
                    Some(prev) if !prev.trim().is_empty() => format!("{prev} | {rel_note}"),
                    _ => rel_note,
                });
            }
        }
        if let Some(lib_item) = library_assets.iter().find(|li| li.equipment_class == inferred_class) {
            specs_map.insert("matched_library_asset_id".to_string(), json!(lib_item.id));
            specs_map.insert("matched_library_asset_name".to_string(), json!(lib_item.name));
        }
        if let Some((aid, aname)) =
            find_reconcile_match(&existing_assets, &room_id, inferred_class, &ann.label)
        {
            specs_map.insert("matched_asset_id".to_string(), json!(aid));
            specs_map.insert("matched_asset_name".to_string(), json!(aname));
            reconciled_matches += 1;
        }

        let det_id = format!("det_{}", &uuid::Uuid::new_v4().to_string()[..8]);
        let det = EquipmentDetection {
            id: det_id.clone(),
            capture_session_id: None,
            source_package_id: Some(manifest.package_id.clone()),
            source_frame_id: ann.frame_id.clone(),
            source_image_path: ann
                .frame_id
                .as_ref()
                .map(|fid| format!("frames/{fid}/image.heic")),
            vision_backend: if ann.layer.as_deref() == Some("voice_note") {
                "voice_tag".to_string()
            } else {
                "scpkg_annotation".to_string()
            },
            equipment_class: inferred_class.to_string(),
            domain: domain.to_string(),
            suggested_name: ann.label.clone(),
            room_hint: Some(room_name.clone()),
            confidence: 0.95,
            bbox_2d_json: None,
            obb_3d_json: obb.as_ref().and_then(|o| serde_json::to_string(o).ok()),
            ocr_manufacturer: None,
            ocr_model_number: None,
            ocr_serial_number: None,
            ocr_specs_json: Value::Object(specs_map).to_string(),
            review_status: "pending_review".to_string(),
            promoted_asset_id: None,
            review_notes: enriched_notes,
            created_at: ts.clone(),
            reviewed_at: None,
        };
        diesel::insert_into(equipment_detection_queue::table)
            .values(&det)
            .execute(conn)
            .map_err(|e| format!("insert annotation detection: {e}"))?;
        if let Some(ref o) = obb {
            placed_centers.push((inferred_class.to_string(), o.center));
        }
        queued_det_ids.push((det_id, 0.95));
        queued += 1;
    }

    // 5. Run Vision/OCR backend (Gemini / Ollama / MLX) prioritizing pinned frames first + spread keyframes
    if vision_cfg.provider != VisionProviderKind::AnnotationsOnly && !manifest.frames.is_empty() {
        let max_f = opts.max_frames.max(1);
        let pinned_ids: std::collections::HashSet<String> = manifest
            .annotations
            .iter()
            .filter_map(|a| a.frame_id.clone())
            .collect();
        let mut selected_frames: Vec<&FrameMeta> = manifest
            .frames
            .iter()
            .filter(|f| pinned_ids.contains(&f.frame_id))
            .collect();
        let step = (manifest.frames.len() / max_f).max(1);
        for frame in manifest.frames.iter().step_by(step) {
            if selected_frames.len() >= max_f {
                break;
            }
            if !selected_frames.iter().any(|sf| sf.frame_id == frame.frame_id) {
                selected_frames.push(frame);
            }
        }

        let total_f = selected_frames.len().max(1);
        for (fi, frame) in selected_frames.into_iter().enumerate() {
            let frac = 0.30 + 0.55 * ((fi as f32) / (total_f as f32));
            on_progress(
                frac,
                &format!(
                    "Vision AI ({}) · keyframe {}/{} ({})",
                    vision_cfg.backend_label(),
                    fi + 1,
                    total_f,
                    frame.frame_id
                ),
            );
            let img_path = pkg_dir.join(&frame.image_path);
            if !img_path.is_file() {
                continue;
            }
            let hits = detect_equipment_in_image(vision_cfg, &img_path).await?;
            for hit in hits {
                let mut obb = lift_bbox_to_3d_obb(pkg_dir, frame, hit.bbox_2d, &hit.equipment_class);
                if matched_existing_room {
                    if let Some(ref mut o) = obb {
                        clamp_center_into_room(&mut o.center, room_aabb);
                    }
                }

                // 3D multi-view deduplication: skip if same class already seen within 0.65m
                if let Some(ref o) = obb {
                    let is_dup = placed_centers.iter().any(|(cls, c)| {
                        cls == &hit.equipment_class && dist3(*c, o.center) < 0.65
                    });
                    if is_dup {
                        continue;
                    }
                    placed_centers.push((hit.equipment_class.clone(), o.center));
                }

                let domain = lookup_equipment(&hit.equipment_class)
                    .map(|s| s.domain)
                    .unwrap_or("electrical")
                    .to_string();

                let mut specs_map = match hit.specs {
                    Value::Object(m) => m,
                    _ => serde_json::Map::new(),
                };
                specs_map.insert("matched_room_id".to_string(), json!(room_id));
                if let Some(lib_item) = library_assets.iter().find(|li| li.equipment_class == hit.equipment_class) {
                    specs_map.insert("matched_library_asset_id".to_string(), json!(lib_item.id));
                    specs_map.insert("matched_library_asset_name".to_string(), json!(lib_item.name));
                }
                if let Some((aid, aname)) = find_reconcile_match(
                    &existing_assets,
                    &room_id,
                    &hit.equipment_class,
                    &hit.suggested_name,
                ) {
                    specs_map.insert("matched_asset_id".to_string(), json!(aid));
                    specs_map.insert("matched_asset_name".to_string(), json!(aname));
                    reconciled_matches += 1;
                }

                let conf = hit.confidence.clamp(0.0, 1.0);
                let det_id = format!("det_{}", &uuid::Uuid::new_v4().to_string()[..8]);
                let det = EquipmentDetection {
                    id: det_id.clone(),
                    capture_session_id: None,
                    source_package_id: Some(manifest.package_id.clone()),
                    source_frame_id: Some(frame.frame_id.clone()),
                    source_image_path: Some(frame.image_path.clone()),
                    vision_backend: vision_cfg.backend_label(),
                    equipment_class: hit.equipment_class,
                    domain,
                    suggested_name: hit.suggested_name,
                    room_hint: Some(room_name.clone()),
                    confidence: conf,
                    bbox_2d_json: serde_json::to_string(&hit.bbox_2d).ok(),
                    obb_3d_json: obb.as_ref().and_then(|o| serde_json::to_string(o).ok()),
                    ocr_manufacturer: hit.manufacturer,
                    ocr_model_number: hit.model_number,
                    ocr_serial_number: hit.serial_number,
                    ocr_specs_json: Value::Object(specs_map).to_string(),
                    review_status: "pending_review".to_string(),
                    promoted_asset_id: None,
                    review_notes: None,
                    created_at: ts.clone(),
                    reviewed_at: None,
                };
                diesel::insert_into(equipment_detection_queue::table)
                    .values(&det)
                    .execute(conn)
                    .map_err(|e| format!("insert vision detection: {e}"))?;
                queued_det_ids.push((det_id, conf));
                queued += 1;
            }
        }
    }

    // 6. Optional Auto-Approve >= threshold (e.g. >= 0.90) with Blender PBR template minting
    if let Some(thresh) = opts.auto_approve_threshold {
        let to_auto: Vec<String> = queued_det_ids
            .into_iter()
            .filter(|(_, conf)| *conf >= thresh)
            .map(|(id, _)| id)
            .collect();
        if !to_auto.is_empty() {
            on_progress(
                0.90,
                &format!("Auto-approving {} high-confidence assets in Blender…", to_auto.len()),
            );
            for det_id in to_auto {
                let mut inp = ApproveDetectionInput::default();
                inp.room_id = Some(room_id.clone());
                inp.gemini_api_key = vision_cfg.api_key.clone();
                if let Ok(promoted) = approve_detection_and_mint_model(conn, assets_dir, &det_id, inp) {
                    // If a real scanned GLB exists in the local or global shared Asset Library, auto-swap it in!
                    if let Some(lib_item) = library_assets.iter().find(|li| li.equipment_class == promoted.model.equipment_class) {
                        let glb_src = [
                            assets_dir.join(&lib_item.glb_relative_path),
                            crate::houses::global_asset_library_dir()
                                .join(lib_item.glb_relative_path.trim_start_matches("asset_library/")),
                        ]
                        .into_iter()
                        .find(|p| p.is_file());
                        if let Some(src) = glb_src {
                            let _ = swap_equipment_glb_file(conn, assets_dir, &promoted.asset.id, &src);
                        }
                    }
                    auto_approved += 1;
                }
            }
        }
    }

    on_progress(1.0, "Ingest complete");
    let _ = manifest.capture_session_id;
    Ok(IngestReport {
        package_id: manifest.package_id,
        room_id: Some(room_id),
        room_name,
        matched_existing_room,
        verified_artifacts: manifest.artifacts.len(),
        apriltag_anchors,
        converted_mesh_glb,
        queued_detections: queued,
        reconciled_matches,
        auto_approved,
    })
}

fn match_existing_room(
    rooms: &[SpatialElement],
    room_name: &str,
    zone_hint: &str,
    capture_mode: Option<&str>,
) -> Option<SpatialElement> {
    if rooms.is_empty() {
        return None;
    }
    let rn = room_name.to_lowercase();
    let zh = zone_hint.to_lowercase();
    let cm = capture_mode.unwrap_or("").to_lowercase();

    // Outdoor / site scans route to Exterior Shell or Lot & Yard
    if cm.contains("outdoor") || zh.contains("ext") || zh.contains("site") || rn.contains("exterior") || rn.contains("yard") || rn.contains("porch") || rn.contains("patio") || rn.contains("deck") {
        if let Some(r) = rooms.iter().find(|r| r.id == "rm_exterior_shell") {
            return Some(r.clone());
        }
        if let Some(r) = rooms.iter().find(|r| r.id == "rm_site_terrain") {
            return Some(r.clone());
        }
    }

    // Exact or substring match against existing rooms
    if let Some(r) = rooms.iter().find(|r| {
        let nl = r.name.to_lowercase();
        let idl = r.id.to_lowercase();
        nl == rn || (!rn.is_empty() && (nl.contains(&rn) || rn.contains(&nl) || idl.contains(&rn.replace(' ', "_"))))
    }) {
        return Some(r.clone());
    }

    // Common residential room synonyms
    let aliases: [(&str, &str); 9] = [
        ("kitchen", "great"),
        ("dining", "great"),
        ("living", "great"),
        ("master", "main_suite"),
        ("primary", "main_suite"),
        ("in-law", "bsmt_suite"),
        ("inlaw", "bsmt_suite"),
        ("mech", "service"),
        ("utility", "service"),
    ];
    for (needle, target) in aliases {
        if rn.contains(needle) {
            if let Some(r) = rooms.iter().find(|r| r.id.to_lowercase().contains(target) || r.name.to_lowercase().contains(target)) {
                return Some(r.clone());
            }
        }
    }
    None
}

fn clamp_center_into_room(center: &mut [f64; 3], aabb: [f64; 6]) {
    let w = (aabb[1] - aabb[0]).max(0.4);
    let d = (aabb[3] - aabb[2]).max(0.4);
    let h = (aabb[5] - aabb[4]).max(0.4);
    if center[0] < aabb[0] - 0.5 || center[0] > aabb[1] + 0.5 {
        center[0] = aabb[0] + (center[0].rem_euclid(w));
    }
    if center[1] < aabb[2] - 0.5 || center[1] > aabb[3] + 0.5 {
        center[1] = aabb[2] + (center[1].rem_euclid(d));
    }
    center[2] = center[2].clamp(aabb[4] + 0.12, aabb[4] + h - 0.15);
}

fn find_reconcile_match(
    existing: &[(PhysicalAsset, Equipment3DModel)],
    room_id: &str,
    eq_class: &str,
    suggested_name: &str,
) -> Option<(String, String)> {
    let sn = suggested_name.to_lowercase();
    // 1. Exact class match inside the same room
    let same_room_hits: Vec<&(PhysicalAsset, Equipment3DModel)> = existing
        .iter()
        .filter(|(a, m)| a.room_id.as_deref() == Some(room_id) && m.equipment_class == eq_class)
        .collect();
    if same_room_hits.len() == 1 {
        let a = &same_room_hits[0].0;
        return Some((a.id.clone(), a.name.clone()));
    }
    if let Some((a, _)) = same_room_hits.iter().find(|(a, _)| {
        let an = a.name.to_lowercase();
        an.contains(&sn) || sn.contains(&an)
    }) {
        return Some((a.id.clone(), a.name.clone()));
    }
    // 2. Singleton whole-house infrastructure match (e.g. main breaker panel, condenser, septic)
    let singleton_classes = [
        "electrical_panel",
        "hvac_condenser",
        "hvac_air_handler",
        "septic_tank",
        "water_well",
        "water_softener",
        "well_pressure_tank",
    ];
    if singleton_classes.contains(&eq_class) {
        let global_hits: Vec<&(PhysicalAsset, Equipment3DModel)> = existing
            .iter()
            .filter(|(_, m)| m.equipment_class == eq_class)
            .collect();
        if global_hits.len() == 1 {
            let a = &global_hits[0].0;
            return Some((a.id.clone(), a.name.clone()));
        }
    }
    None
}

fn map_zone_to_floor_id(zone_hint: &str) -> String {
    let z = zone_hint.to_lowercase();
    if z.contains("fl00") || z.contains("base") || z.contains("lower") || z.contains("mech") {
        "fl_basement".to_string()
    } else if z.contains("fl02") || z.contains("upper") || z.contains("second") {
        "fl_upper".to_string()
    } else if z.contains("ext") || z.contains("out") || z.contains("yard") || z.contains("site") {
        "fl_exterior".to_string()
    } else {
        "fl_main".to_string()
    }
}

fn estimate_roomplan_dimensions(room_json_path: &Path) -> (f64, f64, f64) {
    let Ok(text) = std::fs::read_to_string(room_json_path) else {
        return (4.5, 3.8, 2.5);
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return (4.5, 3.8, 2.5);
    };
    let mut max_w = 3.5_f64;
    let mut max_h = 2.4_f64;
    if let Some(walls) = v["walls"].as_array() {
        for w in walls {
            if let Some(dims) = w["dimensions"].as_array() {
                if let Some(ww) = dims.first().and_then(|x| x.as_f64()) {
                    max_w = max_w.max(ww);
                }
                if let Some(wh) = dims.get(1).and_then(|x| x.as_f64()) {
                    max_h = max_h.max(wh);
                }
            }
        }
    }
    (max_w.clamp(2.2, 14.0), (max_w * 0.82).clamp(2.2, 12.0), max_h.clamp(2.2, 4.2))
}

fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn infer_class_from_annotation(label: &str, layer: Option<&str>) -> &'static str {
    let l = label.to_lowercase();
    if l.contains("panel") && l.contains("sub") {
        "subpanel"
    } else if l.contains("panel") || l.contains("breaker") {
        "electrical_panel"
    } else if l.contains("transfer") {
        "transfer_switch"
    } else if l.contains("meter") {
        "electric_meter"
    } else if l.contains("water heater") || l.contains("hot water") {
        "water_heater"
    } else if l.contains("shutoff") || l.contains("valve") {
        "shutoff_valve"
    } else if l.contains("manifold") {
        "plumbing_manifold"
    } else if l.contains("sump") {
        "sump_pump"
    } else if l.contains("pressure tank") {
        "pressure_tank"
    } else if l.contains("air handler") || l.contains("furnace") {
        "hvac_air_handler"
    } else if l.contains("condenser") || l.contains("heat pump") {
        "hvac_condenser"
    } else if l.contains("thermostat") {
        "thermostat"
    } else if l.contains("rack") || l.contains("patch") {
        "network_rack"
    } else if l.contains("switch") {
        "network_switch"
    } else if l.contains("doorbell") {
        "doorbell_camera"
    } else if l.contains("camera") {
        "security_camera"
    } else if l.contains("string light") || l.contains("holiday") || l.contains("christmas") {
        "seasonal_light"
    } else if l.contains("pumpkin") || l.contains("wreath") || l.contains("seasonal") {
        "seasonal_decor"
    } else if l.contains("light") || l.contains("sconce") || l.contains("hue") {
        "light_fixture"
    } else if l.contains("septic") {
        "septic_tank"
    } else if l.contains("well") {
        "water_well"
    } else if l.contains("weather") {
        "weather_station"
    } else if crate::tree_catalog::parse_tree_species_from_text(label).is_some() {
        "landscape_tree"
    } else {
        match layer {
            Some("plumbing") => "shutoff_valve",
            Some("hvac") => "hvac_air_handler",
            Some("networking") => "network_rack",
            Some("security") => "security_camera",
            Some("seasonal") => "seasonal_decor",
            _ => "electrical_panel",
        }
    }
}

/// Extracts a causal MEP relationship from a walk-and-talk voice transcript, e.g.:
/// `"Main water shutoff valve feeds water heater and kitchen"` -> `Some(("feeds", "water heater and kitchen"))`.
fn extract_voice_mep_relation(transcript: &str) -> Option<(&'static str, String)> {
    let lower = transcript.to_lowercase();
    for verb in ["connects to", "shutoff for", "shuts off", "supplies", "controls", "powers", "feeds", "serves"] {
        if let Some(pos) = lower.find(verb) {
            let after = transcript[pos + verb.len()..]
                .trim_matches(|c: char| c.is_whitespace() || c == ',' || c == ':' || c == '-');
            if !after.is_empty() {
                return Some((verb, after.to_string()));
            }
        }
    }
    None
}
