use std::path::{Path, PathBuf};
use std::process::Command;

use diesel::prelude::*;
use diesel::sqlite::SqliteConnection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::db::{now_utc, sha256_hex};
use crate::models::{
    Equipment3DModel, PhysicalAsset, ProvenanceRecord, SceneEquipmentItem, SpatialElement,
    SystemNode,
};
use crate::schema::{
    equipment_3d_models, physical_assets, provenance_records, spatial_elements, system_nodes,
};
use crate::taxonomy::lookup_equipment;

/// Persistent reusable 3D object stored inside `<assets_dir>/asset_library/<id>/`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryAssetItem {
    pub id: String,
    pub name: String,
    pub equipment_class: String,
    pub domain: String,
    #[serde(default)]
    pub season: Option<String>,
    pub width_m: f64,
    pub depth_m: f64,
    pub height_m: f64,
    #[serde(default)]
    pub triangles: usize,
    /// `"arkit_lidar_metric"`, `"apriltag_150mm"`, `"blender_import"`, etc.
    pub scale_source: String,
    #[serde(default)]
    pub apriltag_id: Option<i32>,
    #[serde(default)]
    pub manufacturer: Option<String>,
    #[serde(default)]
    pub model_number: Option<String>,
    #[serde(default)]
    pub source_package_id: Option<String>,
    /// Relative path under `assets_dir`, e.g. `asset_library/lib_.../model.glb`
    pub glb_relative_path: String,
    /// Optional relative path to thumbnail JPEG/PNG under `assets_dir`
    #[serde(default)]
    pub thumb_relative_path: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct ObjectCaptureMetaJson {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub equipment_class: Option<String>,
    #[serde(default)]
    pub domain: Option<String>,
    #[serde(default)]
    pub season: Option<String>,
    #[serde(default)]
    pub scale_source: Option<String>,
    #[serde(default)]
    pub scale_factor: Option<f64>,
    #[serde(default)]
    pub apriltag_id: Option<i32>,
    #[serde(default)]
    pub bbox_m: Option<[f64; 3]>,
    #[serde(default)]
    pub manufacturer: Option<String>,
    #[serde(default)]
    pub model_number: Option<String>,
}

pub fn asset_library_root(assets_dir: &Path) -> PathBuf {
    assets_dir.join("asset_library")
}

/// Resolves the physical `.glb` file for a library asset from either the active house's
/// `asset_library/` or the cross-house global library (`~/.sentinel-twin/asset_library/`).
pub fn resolve_library_glb_path(assets_dir: &Path, item: &LibraryAssetItem) -> Option<PathBuf> {
    let local = assets_dir.join(&item.glb_relative_path);
    if local.is_file() {
        return Some(local);
    }
    let global = crate::houses::global_asset_library_dir()
        .join(&item.id)
        .join("model.glb");
    if global.is_file() {
        return Some(global);
    }
    None
}

/// Mirrors a newly added library item into `~/.sentinel-twin/asset_library/<id>/` so any
/// object scanned on iPhone or imported once is reusable across every house in Sentinel Studio.
fn mirror_item_to_global_library(item_dir: &Path, item: &LibraryAssetItem) {
    let g_dir = crate::houses::global_asset_library_dir().join(&item.id);
    if std::fs::create_dir_all(&g_dir).is_err() {
        return;
    }
    for fname in ["meta.json", "model.glb", "thumb.jpg"] {
        let src = item_dir.join(fname);
        if src.is_file() {
            let _ = std::fs::copy(&src, g_dir.join(fname));
        }
    }
}

/// Lists all reusable scanned 3D objects merged from both the active house's `asset_library/`
/// and the shared global library (`~/.sentinel-twin/asset_library/`), deduped newest first.
pub fn list_library_assets(assets_dir: &Path) -> Vec<LibraryAssetItem> {
    let mut by_id: std::collections::HashMap<String, LibraryAssetItem> = std::collections::HashMap::new();
    let global_root = crate::houses::global_asset_library_dir();
    let local_root = asset_library_root(assets_dir);

    for (root, is_global) in [(global_root, true), (local_root, false)] {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let meta_path = dir.join("meta.json");
            if let Ok(txt) = std::fs::read_to_string(&meta_path) {
                if let Ok(item) = serde_json::from_str::<LibraryAssetItem>(&txt) {
                    let has_glb = if is_global {
                        dir.join("model.glb").is_file()
                    } else {
                        assets_dir.join(&item.glb_relative_path).is_file()
                    };
                    if has_glb {
                        by_id.insert(item.id.clone(), item);
                    }
                }
            }
        }
    }

    let mut items: Vec<LibraryAssetItem> = by_id.into_values().collect();
    items.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    items
}

pub fn delete_library_asset(assets_dir: &Path, item_id: &str) -> Result<(), String> {
    let safe_id = item_id.replace("..", "").replace('/', "");
    let dir = asset_library_root(assets_dir).join(&safe_id);
    if dir.is_dir() {
        std::fs::remove_dir_all(&dir).map_err(|e| format!("remove library asset: {e}"))?;
    }
    Ok(())
}

/// Locates Blender 4.1+ binary and `tools/blender_usdz_to_glb.py`.
pub fn locate_usdz_converter() -> Option<(PathBuf, PathBuf)> {
    let blender_candidates = [
        std::env::var("SENTINEL_BLENDER_BIN").ok().map(PathBuf::from),
        Some(PathBuf::from("/Applications/Blender.app/Contents/MacOS/Blender")),
        Some(PathBuf::from("/usr/local/bin/blender")),
    ];
    let blender = blender_candidates
        .into_iter()
        .flatten()
        .find(|p| p.is_file())?;

    let mut script_candidates: Vec<PathBuf> = Vec::new();
    if let Ok(env_p) = std::env::var("SENTINEL_USDZ_CONVERTER_SCRIPT") {
        script_candidates.push(PathBuf::from(env_p));
    }
    if let Ok(cwd) = std::env::current_dir() {
        script_candidates.push(cwd.join("tools/blender_usdz_to_glb.py"));
    }
    if let Some(p) = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map(|p| p.join("tools/blender_usdz_to_glb.py"))
    {
        script_candidates.push(p);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            script_candidates.push(dir.join("../Resources/tools/blender_usdz_to_glb.py"));
            script_candidates.push(dir.join("tools/blender_usdz_to_glb.py"));
        }
    }
    let script = script_candidates.into_iter().find(|p| p.is_file())?;
    Some((blender, script))
}

#[derive(Debug, Clone)]
pub struct ConvertedModelStats {
    pub width_m: f64,
    pub depth_m: f64,
    pub height_m: f64,
    pub triangles: usize,
}

/// Converts a `.usdz`, `.obj`, or `.glb` file into an origin-centered, true-scale, optimized `.glb`
/// using headless Blender 4.1 (`tools/blender_usdz_to_glb.py`).
pub fn convert_model_to_library_glb(
    src_path: &Path,
    out_glb_path: &Path,
    scale_factor: f64,
    max_tris: usize,
) -> Result<ConvertedModelStats, String> {
    if let Some(parent) = out_glb_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir: {e}"))?;
    }

    if let Some((blender, script)) = locate_usdz_converter() {
        let output = Command::new(&blender)
            .args(["--background", "--python"])
            .arg(&script)
            .arg("--")
            .arg("--in")
            .arg(src_path)
            .arg("--out")
            .arg(out_glb_path)
            .args([
                "--scale-factor",
                &format!("{:.6}", if scale_factor > 0.0 { scale_factor } else { 1.0 }),
                "--max-tris",
                &max_tris.to_string(),
            ])
            .output()
            .map_err(|e| format!("spawn Blender converter: {e}"))?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(format!("Blender USDZ->GLB failed: {}", err.trim()));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        for line in stdout.lines().rev() {
            if let Ok(v) = serde_json::from_str::<Value>(line.trim()) {
                if v.get("ok").and_then(|b| b.as_bool()) == Some(true) {
                    return Ok(ConvertedModelStats {
                        width_m: v.get("width_m").and_then(|x| x.as_f64()).unwrap_or(0.40).max(0.03),
                        depth_m: v.get("depth_m").and_then(|x| x.as_f64()).unwrap_or(0.40).max(0.03),
                        height_m: v.get("height_m").and_then(|x| x.as_f64()).unwrap_or(0.40).max(0.03),
                        triangles: v.get("triangles").and_then(|x| x.as_u64()).unwrap_or(0) as usize,
                    });
                }
            }
        }
        return Ok(ConvertedModelStats {
            width_m: 0.40,
            depth_m: 0.40,
            height_m: 0.40,
            triangles: 0,
        });
    }

    // Fallback when Blender isn't installed: direct copy if already `.glb`
    let ext = src_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    if ext == "glb" {
        std::fs::copy(src_path, out_glb_path).map_err(|e| format!("copy glb: {e}"))?;
        return Ok(ConvertedModelStats {
            width_m: 0.45,
            depth_m: 0.45,
            height_m: 0.45,
            triangles: 0,
        });
    }
    Err("Blender 4.1 required to convert .usdz/.obj into .glb".to_string())
}

/// Checks if a `.scpkg` bundle has `capture_mode == "object_capture"`.
pub fn is_object_capture_package(pkg_dir: &Path) -> bool {
    let Ok(txt) = std::fs::read_to_string(pkg_dir.join("manifest.json")) else {
        return false;
    };
    let Ok(v) = serde_json::from_str::<Value>(&txt) else {
        return false;
    };
    v.get("capture_mode")
        .and_then(|s| s.as_str())
        .map(|s| s == "object_capture")
        .unwrap_or(false)
}

/// Ingests an iPhone Object Scanner `.scpkg` (`capture_mode == "object_capture"`):
///   1. Reads `object/object_meta.json` (name, class, season, LiDAR / AprilTag 150mm scale)
///   2. Converts `object/model.usdz` (or `.glb`/`.obj`) -> true-scale `asset_library/<id>/model.glb`
///   3. Copies `object/preview.jpg` -> `asset_library/<id>/thumb.jpg`
///   4. Persists `meta.json` so the scanned object immediately appears in Sentinel Studio's Asset Library!
pub fn ingest_object_capture_package<F>(
    pkg_dir: &Path,
    assets_dir: &Path,
    mut on_progress: F,
) -> Result<LibraryAssetItem, String>
where
    F: FnMut(f32, &str),
{
    on_progress(0.10, "Reading object scan metadata…");
    let manifest_txt = std::fs::read_to_string(pkg_dir.join("manifest.json"))
        .map_err(|e| format!("read manifest.json: {e}"))?;
    let manifest_val: Value =
        serde_json::from_str(&manifest_txt).map_err(|e| format!("parse manifest.json: {e}"))?;

    let package_id = manifest_val
        .get("package_id")
        .and_then(|s| s.as_str())
        .unwrap_or("object_scan")
        .to_string();

    let obj_meta: ObjectCaptureMetaJson = std::fs::read_to_string(pkg_dir.join("object/object_meta.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    let name = obj_meta
        .name
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            manifest_val
                .get("space_hint")
                .and_then(|s| s.as_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_else(|| "Scanned Object".to_string());

    let eq_class = obj_meta
        .equipment_class
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "seasonal_decor".to_string());
    let domain = obj_meta
        .domain
        .filter(|s| !s.trim().is_empty())
        .or_else(|| lookup_equipment(&eq_class).map(|s| s.domain.to_string()))
        .unwrap_or_else(|| "seasonal".to_string());

    // Locate 3D mesh inside the object package (`model.usdz`, `model.glb`, or `model.obj`)
    let src_model = [
        pkg_dir.join("object/model.usdz"),
        pkg_dir.join("object/model.glb"),
        pkg_dir.join("object/model.obj"),
        pkg_dir.join("mesh/scene_mesh.obj"),
    ]
    .into_iter()
    .find(|p| p.is_file())
    .ok_or_else(|| "No object/model.usdz (or .glb/.obj) found inside object_capture package".to_string())?;

    let short = &uuid::Uuid::new_v4().to_string()[..8];
    let slug: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
        .take(24)
        .collect();
    let item_id = format!("lib_{}_{short}", slug.trim_matches('_'));
    let item_dir = asset_library_root(assets_dir).join(&item_id);
    std::fs::create_dir_all(&item_dir).map_err(|e| format!("mkdir library item: {e}"))?;

    let glb_rel = format!("asset_library/{item_id}/model.glb");
    let glb_abs = assets_dir.join(&glb_rel);

    on_progress(0.40, &format!("Converting '{}' (.usdz → true-scale .glb in Blender)…", name));
    let scale_factor = obj_meta.scale_factor.unwrap_or(1.0);
    let stats = convert_model_to_library_glb(&src_model, &glb_abs, scale_factor, 18_000)?;

    on_progress(0.85, "Saving thumbnail & Asset Library catalog entry…");
    let mut thumb_rel = None;
    let preview_candidates = [
        pkg_dir.join("object/preview.jpg"),
        pkg_dir.join("object/preview.png"),
        pkg_dir.join("frames/0001/image.heic"),
    ];
    if let Some(src_img) = preview_candidates.into_iter().find(|p| p.is_file()) {
        let dst_thumb = item_dir.join("thumb.jpg");
        let ext = src_img.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
        if ext == "jpg" || ext == "jpeg" {
            if std::fs::copy(&src_img, &dst_thumb).is_ok() {
                thumb_rel = Some(format!("asset_library/{item_id}/thumb.jpg"));
            }
        } else if Command::new("sips")
            .args(["-s", "format", "jpeg", "-Z", "320"])
            .arg(&src_img)
            .arg("--out")
            .arg(&dst_thumb)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
            thumb_rel = Some(format!("asset_library/{item_id}/thumb.jpg"));
        }
    }

    let scale_source = obj_meta.scale_source.unwrap_or_else(|| {
        if obj_meta.apriltag_id.is_some() {
            "apriltag_150mm".to_string()
        } else {
            "arkit_lidar_metric".to_string()
        }
    });

    let item = LibraryAssetItem {
        id: item_id,
        name,
        equipment_class: eq_class,
        domain,
        season: obj_meta.season.filter(|s| !s.trim().is_empty()),
        width_m: stats.width_m,
        depth_m: stats.depth_m,
        height_m: stats.height_m,
        triangles: stats.triangles,
        scale_source,
        apriltag_id: obj_meta.apriltag_id,
        manufacturer: obj_meta.manufacturer,
        model_number: obj_meta.model_number,
        source_package_id: Some(package_id),
        glb_relative_path: glb_rel,
        thumb_relative_path: thumb_rel,
        created_at: now_utc(),
    };

    let meta_txt = serde_json::to_string_pretty(&item).map_err(|e| format!("serialize meta: {e}"))?;
    std::fs::write(item_dir.join("meta.json"), meta_txt)
        .map_err(|e| format!("write library meta.json: {e}"))?;
    mirror_item_to_global_library(&item_dir, &item);

    on_progress(1.0, "Added to Global Sentinel Asset Library");
    Ok(item)
}

/// Imports a standalone `.usdz`, `.glb`, or `.obj` file directly into the reusable Asset Library.
pub fn import_model_file_into_library(
    src_path: &Path,
    assets_dir: &Path,
    custom_name: Option<String>,
    equipment_class: &str,
) -> Result<LibraryAssetItem, String> {
    let stem = src_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Imported Object")
        .replace('_', " ")
        .replace('-', " ");
    let name = custom_name.filter(|s| !s.trim().is_empty()).unwrap_or(stem);
    let short = &uuid::Uuid::new_v4().to_string()[..8];
    let slug: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
        .take(24)
        .collect();
    let item_id = format!("lib_{}_{short}", slug.trim_matches('_'));
    let item_dir = asset_library_root(assets_dir).join(&item_id);
    std::fs::create_dir_all(&item_dir).map_err(|e| format!("mkdir library item: {e}"))?;

    let glb_rel = format!("asset_library/{item_id}/model.glb");
    let glb_abs = assets_dir.join(&glb_rel);
    let stats = convert_model_to_library_glb(src_path, &glb_abs, 1.0, 18_000)?;

    let domain = lookup_equipment(equipment_class)
        .map(|s| s.domain.to_string())
        .unwrap_or_else(|| "seasonal".to_string());

    let item = LibraryAssetItem {
        id: item_id,
        name,
        equipment_class: equipment_class.to_string(),
        domain,
        season: None,
        width_m: stats.width_m,
        depth_m: stats.depth_m,
        height_m: stats.height_m,
        triangles: stats.triangles,
        scale_source: "imported_metric".to_string(),
        apriltag_id: None,
        manufacturer: None,
        model_number: None,
        source_package_id: None,
        glb_relative_path: glb_rel,
        thumb_relative_path: None,
        created_at: now_utc(),
    };
    let meta_txt = serde_json::to_string_pretty(&item).map_err(|e| format!("serialize meta: {e}"))?;
    std::fs::write(item_dir.join("meta.json"), meta_txt)
        .map_err(|e| format!("write library meta.json: {e}"))?;
    mirror_item_to_global_library(&item_dir, &item);
    Ok(item)
}

/// Instantiates a reusable Asset Library `.glb` at its TRUE real-world metric dimensions
/// inside a room of the 3D house twin (copied to `models/<asset_id>.glb` so `.stwin` exports cleanly).
pub fn place_library_asset_in_scene(
    conn: &mut SqliteConnection,
    assets_dir: &Path,
    item_id: &str,
    room_id_opt: Option<String>,
    center_override: Option<[f64; 3]>,
) -> Result<SceneEquipmentItem, String> {
    let item = list_library_assets(assets_dir)
        .into_iter()
        .find(|it| it.id == item_id)
        .ok_or_else(|| format!("Library asset '{item_id}' not found"))?;

    let resolved_room_elem: Option<SpatialElement> = if let Some(ref rid) = room_id_opt {
        spatial_elements::table
            .filter(spatial_elements::id.eq(rid))
            .select(SpatialElement::as_select())
            .first::<SpatialElement>(conn)
            .ok()
    } else {
        spatial_elements::table
            .filter(spatial_elements::id.eq("rm_exterior_shell"))
            .select(SpatialElement::as_select())
            .first::<SpatialElement>(conn)
            .ok()
            .or_else(|| {
                spatial_elements::table
                    .filter(spatial_elements::element_type.eq("room"))
                    .select(SpatialElement::as_select())
                    .first::<SpatialElement>(conn)
                    .ok()
            })
    };

    let room_id = resolved_room_elem.as_ref().map(|r| r.id.clone());
    let room_name = resolved_room_elem.as_ref().map(|r| r.name.clone());

    let center = center_override.unwrap_or_else(|| {
        if let Some(ref r) = resolved_room_elem {
            [
                (r.bbox_min_x + r.bbox_max_x) * 0.5,
                (r.bbox_min_y + r.bbox_max_y) * 0.5,
                r.bbox_min_z + item.height_m * 0.5,
            ]
        } else {
            [12.0, 2.0, 3.09 + item.height_m * 0.5]
        }
    });

    let short = &uuid::Uuid::new_v4().to_string()[..8];
    let ts = now_utc();
    let prov_id = format!("prov_lib_{short}");
    let elem_id = format!("el_{}_{short}", item.equipment_class);
    let asset_id = format!("ast_{}_{short}", item.equipment_class);
    let model_id = format!("mdl_{}_{short}", item.equipment_class);
    let node_id = format!("nd_{}_{short}", item.equipment_class);
    let service_route = format!("/twin/assets/{asset_id}");

    // Copy library GLB into `models/<asset_id>.glb` (from house-local or global shared library!)
    let models_dir = assets_dir.join("models");
    std::fs::create_dir_all(&models_dir).map_err(|e| format!("mkdir models: {e}"))?;
    let glb_rel = format!("models/{asset_id}.glb");
    let src_glb = resolve_library_glb_path(assets_dir, &item)
        .ok_or_else(|| format!("Library GLB file missing for '{}'", item.name))?;
    let bytes = std::fs::read(&src_glb).map_err(|e| format!("read library glb: {e}"))?;
    let glb_hash = sha256_hex(&bytes);
    std::fs::write(assets_dir.join(&glb_rel), &bytes).map_err(|e| format!("write model glb: {e}"))?;

    let spatial_layer = match item.domain.as_str() {
        "appliance" | "seasonal" | "furniture" => "architectural",
        other => other,
    };
    let node_domain = match item.domain.as_str() {
        "appliance" | "seasonal" | "furniture" => "electrical",
        other => other,
    };

    let prov = ProvenanceRecord {
        id: prov_id.clone(),
        verification_tier: "measured".to_string(),
        source_type: "lidar_scan".to_string(),
        source_manifest_id: item.source_package_id.clone(),
        capture_date: Some(ts[..10].to_string()),
        revision: 1,
        verification_status: "verified".to_string(),
        estimated_accuracy_mm: Some(8.0),
        confidence: 0.96,
        notes: Some(format!(
            "Placed from Sentinel Object Library ({}, scale={})",
            item.id, item.scale_source
        )),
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
        element_type: if item.domain == "appliance" {
            "appliance".to_string()
        } else {
            "fixture".to_string()
        },
        layer: spatial_layer.to_string(),
        name: item.name.clone(),
        description: Some(format!(
            "3D-scanned object ({:.2}m × {:.2}m × {:.2}m)",
            item.width_m, item.depth_m, item.height_m
        )),
        lifecycle_status: "active".to_string(),
        valid_from: Some(ts[..10].to_string()),
        valid_to: None,
        origin_x: center[0],
        origin_y: center[1],
        origin_z: center[2],
        bbox_min_x: center[0] - item.width_m * 0.5,
        bbox_max_x: center[0] + item.width_m * 0.5,
        bbox_min_y: center[1] - item.depth_m * 0.5,
        bbox_max_y: center[1] + item.depth_m * 0.5,
        bbox_min_z: center[2] - item.height_m * 0.5,
        bbox_max_z: center[2] + item.height_m * 0.5,
        rtree_rowid: None,
        glb_chunk_key: Some(glb_rel.clone()),
        provenance_id: prov_id.clone(),
        attributes_json: json!({
            "equipment_class": item.equipment_class,
            "library_asset_id": item.id,
        })
        .to_string(),
        created_at: ts.clone(),
        updated_at: ts.clone(),
    };
    diesel::insert_into(spatial_elements::table)
        .values(&elem)
        .execute(conn)
        .map_err(|e| format!("insert spatial_element: {e}"))?;

    let mut specs = serde_json::Map::new();
    specs.insert("library_asset_id".to_string(), json!(item.id));
    specs.insert("scale_source".to_string(), json!(item.scale_source));
    if let Some(ref s) = item.season {
        specs.insert("seasonal".to_string(), json!(true));
        specs.insert("season".to_string(), json!(s));
    }
    if let Some(tid) = item.apriltag_id {
        specs.insert("apriltag_id".to_string(), json!(tid));
    }
    let specs_str = Value::Object(specs).to_string();

    let asset = PhysicalAsset {
        id: asset_id.clone(),
        spatial_element_id: Some(elem_id.clone()),
        room_id: room_id.clone(),
        asset_category: item.domain.clone(),
        name: item.name.clone(),
        manufacturer: item.manufacturer.clone(),
        model_number: item.model_number.clone(),
        serial_number: None,
        install_date: None,
        warranty_expires: None,
        expected_lifespan_years: None,
        status: "active".to_string(),
        provenance_id: prov_id.clone(),
        specs_json: specs_str.clone(),
        created_at: ts.clone(),
        updated_at: ts.clone(),
    };
    diesel::insert_into(physical_assets::table)
        .values(&asset)
        .execute(conn)
        .map_err(|e| format!("insert physical_asset: {e}"))?;

    let node = SystemNode {
        id: node_id,
        domain: node_domain.to_string(),
        node_type: item.equipment_class.clone(),
        label: item.name.clone(),
        spatial_element_id: Some(elem_id.clone()),
        room_id: room_id.clone(),
        physical_asset_id: Some(asset_id.clone()),
        sentinel_device_id: None,
        backup_power_protected: 0,
        provenance_id: prov_id.clone(),
        properties_json: specs_str,
        created_at: ts.clone(),
        updated_at: ts.clone(),
    };
    diesel::insert_into(system_nodes::table)
        .values(&node)
        .execute(conn)
        .map_err(|e| format!("insert system_node: {e}"))?;

    let model = Equipment3DModel {
        id: model_id,
        physical_asset_id: asset_id,
        spatial_element_id: Some(elem_id),
        equipment_class: item.equipment_class,
        model_tier: "scanned_object_library".to_string(),
        mount_type: "floor".to_string(),
        glb_relative_path: glb_rel,
        glb_sha256: glb_hash,
        center_x: center[0],
        center_y: center[1],
        center_z: center[2],
        size_x: item.width_m,
        size_y: item.depth_m,
        size_z: item.height_m,
        yaw_deg: 0.0,
        pitch_deg: 0.0,
        roll_deg: 0.0,
        service_route,
        is_clickable: 1,
        provenance_id: prov_id,
        metadata_json: json!({ "library_asset_id": item.id }).to_string(),
        created_at: ts.clone(),
        updated_at: ts,
    };
    diesel::insert_into(equipment_3d_models::table)
        .values(&model)
        .execute(conn)
        .map_err(|e| format!("insert equipment_3d_model: {e}"))?;

    Ok(SceneEquipmentItem {
        model,
        asset,
        verification_tier: "measured".to_string(),
        room_name,
        sentinel_device_id: None,
    })
}
