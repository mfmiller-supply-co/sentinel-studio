use std::path::Path;

use diesel::prelude::*;
use diesel::sqlite::SqliteConnection;
use serde_json::{json, Value};

use crate::db::{now_utc, sha256_hex};
use crate::models::{Equipment3DModel, PhysicalAsset};
use crate::rig_plan::extract_glb_building_bounds;
use crate::schema::{equipment_3d_models, physical_assets, spatial_elements};

#[derive(Debug, Clone, Copy)]
pub struct TreeSpeciesDef {
    pub id: &'static str,
    pub display_name: &'static str,
    pub scientific_name: &'static str,
    pub foliage_type: &'static str, // "deciduous" | "evergreen"
    pub spring_hex: &'static str,
    pub summer_hex: &'static str,
    pub autumn_hex: &'static str,
    pub winter_hex: &'static str,
    pub spring_note: &'static str,
    pub autumn_note: &'static str,
    pub mature_size_m: [f32; 3],
    pub sapling_size_m: [f32; 3],
}

pub static TREE_SPECIES: &[TreeSpeciesDef] = &[
    TreeSpeciesDef {
        id: "oak",
        display_name: "Oak",
        scientific_name: "Northern Red / White Oak (Quercus rubra / alba)",
        foliage_type: "deciduous",
        spring_hex: "#77AA40",
        summer_hex: "#345E28",
        autumn_hex: "#9E3E22",
        winter_hex: "#4A3F35",
        spring_note: "Fresh oak spring foliage",
        autumn_note: "Russet-burgundy autumn oak leaves",
        mature_size_m: [6.8, 6.8, 7.8],
        sapling_size_m: [1.9, 1.9, 2.5],
    },
    TreeSpeciesDef {
        id: "norway_maple",
        display_name: "Norway Maple",
        scientific_name: "Norway Maple (Acer platanoides)",
        foliage_type: "deciduous",
        spring_hex: "#86B842",
        summer_hex: "#2B5624",
        autumn_hex: "#E8B51E",
        winter_hex: "#4A3F35",
        spring_note: "Chartreuse spring Norway maple buds",
        autumn_note: "Glowing clear gold-yellow autumn dome",
        mature_size_m: [6.6, 6.6, 7.6],
        sapling_size_m: [1.9, 1.9, 2.5],
    },
    TreeSpeciesDef {
        id: "red_maple",
        display_name: "Red Maple",
        scientific_name: "Red Maple (Acer rubrum)",
        foliage_type: "deciduous",
        spring_hex: "#7EB048",
        summer_hex: "#3B6B2E",
        autumn_hex: "#C9341B",
        winter_hex: "#4A3F35",
        spring_note: "Fresh spring maple shoots",
        autumn_note: "Blazing scarlet-crimson autumn foliage",
        mature_size_m: [6.2, 6.2, 7.2],
        sapling_size_m: [1.8, 1.8, 2.4],
    },
    TreeSpeciesDef {
        id: "pitch_pine",
        display_name: "Pitch Pine",
        scientific_name: "Pitch Pine (Pinus rigida)",
        foliage_type: "evergreen",
        spring_hex: "#2D5B30",
        summer_hex: "#234B27",
        autumn_hex: "#264B28",
        winter_hex: "#284A36",
        spring_note: "Bright new pine candles",
        autumn_note: "Year-round rugged tufted pine needles",
        mature_size_m: [5.4, 5.4, 7.4],
        sapling_size_m: [1.7, 1.7, 2.4],
    },
    TreeSpeciesDef {
        id: "white_pine",
        display_name: "White Pine",
        scientific_name: "Eastern White Pine / Spruce (Pinus strobus)",
        foliage_type: "evergreen",
        spring_hex: "#2C5932",
        summer_hex: "#224B28",
        autumn_hex: "#234A2A",
        winter_hex: "#2A4738",
        spring_note: "Soft evergreen pine needles",
        autumn_note: "Year-round whorled conifer boughs",
        mature_size_m: [4.8, 4.8, 8.2],
        sapling_size_m: [1.4, 1.4, 2.3],
    },
    TreeSpeciesDef {
        id: "redbud",
        display_name: "Redbud",
        scientific_name: "Eastern Redbud / Rosebud (Cercis canadensis)",
        foliage_type: "deciduous",
        spring_hex: "#E35B9B",
        summer_hex: "#477A3B",
        autumn_hex: "#E5C230",
        winter_hex: "#4A3F35",
        spring_note: "Rosy magenta-pink spring redbud blossoms!",
        autumn_note: "Buttery clear yellow heart-shaped leaves",
        mature_size_m: [4.6, 4.6, 4.4],
        sapling_size_m: [1.6, 1.6, 2.1],
    },
    TreeSpeciesDef {
        id: "locust",
        display_name: "Black Locust",
        scientific_name: "Black Locust (Robinia pseudoacacia)",
        foliage_type: "deciduous",
        spring_hex: "#A8D164",
        summer_hex: "#4E7D3F",
        autumn_hex: "#D9C038",
        winter_hex: "#4A3F35",
        spring_note: "Feathery lime-green foliage w/ creamy spring flowers",
        autumn_note: "Pale golden-yellow lacy leaflets",
        mature_size_m: [5.2, 5.2, 8.2],
        sapling_size_m: [1.6, 1.6, 2.7],
    },
    TreeSpeciesDef {
        id: "dogwood",
        display_name: "Dogwood",
        scientific_name: "Flowering Dogwood (Cornus florida)",
        foliage_type: "deciduous",
        spring_hex: "#F7EFF2",
        summer_hex: "#3D6F32",
        autumn_hex: "#A62436",
        winter_hex: "#4A3F35",
        spring_note: "Luminous creamy-white spring dogwood floral bracts!",
        autumn_note: "Deep wine-scarlet autumn foliage",
        mature_size_m: [4.6, 4.6, 4.2],
        sapling_size_m: [1.6, 1.6, 2.0],
    },
    TreeSpeciesDef {
        id: "privet",
        display_name: "Privet Hedge",
        scientific_name: "Border Privet Hedgerow (Ligustrum ovalifolium)",
        foliage_type: "deciduous",
        spring_hex: "#78B344",
        summer_hex: "#2E5D28",
        autumn_hex: "#7C7F34",
        winter_hex: "#4A3F35",
        spring_note: "Fresh dense spring privet foliage & small white blooms",
        autumn_note: "Late-holding olive-gold autumn privet leaves",
        mature_size_m: [2.8, 2.0, 2.6],
        sapling_size_m: [1.2, 1.1, 1.3],
    },
];

pub fn lookup_tree_species(species_id: &str) -> Option<&'static TreeSpeciesDef> {
    let key = species_id.trim().to_lowercase();
    TREE_SPECIES.iter().find(|s| s.id == key)
}

/// Natural-language parser for iOS dropped pins & walk-and-talk voice notes (e.g.
/// `"Norwegian maple sapling"`, `"rosebud tree"`, `"pitch pine"`, `"young black locust"`, `"flowering dogwood"`).
pub fn parse_tree_species_from_text(text: &str) -> Option<(&'static TreeSpeciesDef, bool)> {
    let l = text.to_lowercase();
    let is_sapling = l.contains("sapling")
        || l.contains("young ")
        || l.contains("seedling")
        || l.contains("baby tree")
        || l.contains("small tree")
        || l.contains("dwarf");

    let sp_id = if l.contains("pitch pine") || l.contains("pitchpine") {
        Some("pitch_pine")
    } else if l.contains("white pine") || l.contains("spruce") || l.contains("evergreen") || l.contains("conifer") || l.contains("pine") {
        Some("white_pine")
    } else if l.contains("norway") || l.contains("norwegian") {
        Some("norway_maple")
    } else if l.contains("redbud") || l.contains("red bud") || l.contains("rosebud") || l.contains("rose bud") || l.contains("cercis") {
        Some("redbud")
    } else if l.contains("locust") || l.contains("robinia") {
        Some("locust")
    } else if l.contains("dogwood") || l.contains("dog wood") || l.contains("cornus") {
        Some("dogwood")
    } else if l.contains("privet") || l.contains("hedge") {
        Some("privet")
    } else if l.contains("oak") || l.contains("quercus") {
        Some("oak")
    } else if l.contains("maple") || l.contains("acer") {
        Some("red_maple")
    } else if l.contains("tree") || l.contains("sapling") {
        Some("red_maple")
    } else {
        None
    }?;

    lookup_tree_species(sp_id).map(|sp| (sp, is_sapling))
}

pub fn build_tree_seasonal_states(sp: &TreeSpeciesDef) -> Value {
    if sp.foliage_type == "evergreen" {
        json!({
            "spring": { "visible": true, "color_hex": sp.spring_hex, "opacity": 1.0, "scale": 1.0, "note": sp.spring_note },
            "summer": { "visible": true, "color_hex": sp.summer_hex, "opacity": 1.0, "scale": 1.0, "note": "Full year-round evergreen canopy" },
            "autumn": { "visible": true, "color_hex": sp.autumn_hex, "opacity": 1.0, "scale": 1.0, "note": sp.autumn_note },
            "winter": { "visible": true, "color_hex": sp.winter_hex, "opacity": 1.0, "scale": 1.0, "note": "Evergreen winter needles w/ crisp cool tint" },
        })
    } else {
        json!({
            "spring": { "visible": true,  "color_hex": sp.spring_hex, "opacity": 0.96, "scale": 0.94, "note": sp.spring_note },
            "summer": { "visible": true,  "color_hex": sp.summer_hex, "opacity": 1.0,  "scale": 1.00, "note": "Full dense summer canopy" },
            "autumn": { "visible": true,  "color_hex": sp.autumn_hex, "opacity": 0.96, "scale": 0.96, "note": sp.autumn_note },
            "winter": { "visible": false, "color_hex": sp.winter_hex, "opacity": 0.0,  "scale": 0.0,  "note": "Dormant bare branches" },
        })
    }
}

pub fn build_tree_specs_json(
    sp: &TreeSpeciesDef,
    is_sapling: bool,
    existing: Option<&Value>,
) -> Value {
    let mut map = existing
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let cat_id = if is_sapling {
        format!("tree_{}_sapling", sp.id)
    } else {
        format!("tree_{}", sp.id)
    };
    map.insert("species_id".into(), json!(sp.id));
    map.insert("species".into(), json!(sp.scientific_name));
    map.insert(
        "growth_stage".into(),
        json!(if is_sapling { "sapling" } else { "mature" }),
    );
    map.insert("catalog_id".into(), json!(cat_id));
    map.insert("foliage_type".into(), json!(sp.foliage_type));
    map.insert("removable".into(), json!(true));
    map.insert("rig_target".into(), json!("seasonal_foliage"));
    map.insert("trunk_mesh".into(), json!("TreeTrunk"));
    map.insert(
        "foliage_mesh_prefix".into(),
        json!(if sp.foliage_type == "evergreen" {
            "TreeNeedles"
        } else {
            "TreeFoliage"
        }),
    );
    map.insert("seasonal_states".into(), build_tree_seasonal_states(sp));
    Value::Object(map)
}

/// Resolves the sculpted catalog `.glb` bytes for `(species_id, is_sapling)` if present on disk.
pub fn find_tree_catalog_glb_bytes(
    assets_dir: &Path,
    species_id: &str,
    is_sapling: bool,
) -> Option<Vec<u8>> {
    let fname = if is_sapling {
        format!("tree_{species_id}_sapling.glb")
    } else {
        format!("tree_{species_id}.glb")
    };
    for cand in [
        assets_dir.join("models/catalog").join(&fname),
        assets_dir.join("blender_build/models/catalog").join(&fname),
    ] {
        if let Ok(bytes) = std::fs::read(&cand) {
            if bytes.len() >= 12 && &bytes[0..4] == b"glTF" {
                return Some(bytes);
            }
        }
    }
    None
}

/// 1-click live tree species & maturity (Mature ↔ Sapling) swap!
/// Swaps the asset's 3D `.glb` from `models/catalog/tree_<species>[_sapling].glb`,
/// preserves ground contact (`z_bottom` stays locked to exact lawn grade!), and updates
/// `model_number`, `size_x/y/z`, and 4-season `specs_json`.
pub fn swap_tree_species(
    conn: &mut SqliteConnection,
    assets_dir: &Path,
    asset_id: &str,
    species_id: &str,
    is_sapling: bool,
) -> Result<String, String> {
    let sp = lookup_tree_species(species_id)
        .ok_or_else(|| format!("Unknown tree species '{species_id}'"))?;
    let asset: PhysicalAsset = physical_assets::table
        .filter(physical_assets::id.eq(asset_id))
        .select(PhysicalAsset::as_select())
        .first(conn)
        .map_err(|e| format!("load asset '{asset_id}': {e}"))?;
    let mdl: Equipment3DModel = equipment_3d_models::table
        .filter(equipment_3d_models::physical_asset_id.eq(asset_id))
        .select(Equipment3DModel::as_select())
        .first(conn)
        .map_err(|e| format!("load 3D model for '{asset_id}': {e}"))?;

    let glb_bytes = find_tree_catalog_glb_bytes(assets_dir, sp.id, is_sapling).ok_or_else(|| {
        format!(
            "Catalog GLB for {}{} not found in models/catalog/",
            sp.display_name,
            if is_sapling { " Sapling" } else { "" }
        )
    })?;

    let (new_sx, new_sy, new_sz) = if let Some((lo, hi)) = extract_glb_building_bounds(&glb_bytes) {
        (
            (hi[0] - lo[0]).max(0.35),
            (hi[1] - lo[1]).max(0.35),
            (hi[2] - lo[2]).max(0.50),
        )
    } else {
        let fb = if is_sapling {
            sp.sapling_size_m
        } else {
            sp.mature_size_m
        };
        (fb[0] as f64, fb[1] as f64, fb[2] as f64)
    };

    // Preserve exact ground base Z so swapping a 9m Oak -> 2.1m Redbud Sapling never floats or buries!
    let ground_z = mdl.center_z - mdl.size_z * 0.5;
    let new_center_z = ground_z + new_sz * 0.5;

    let glb_rel = format!("models/{}_oem.glb", asset_id);
    let dest = assets_dir.join(&glb_rel);
    if let Some(parent) = dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&dest, &glb_bytes).map_err(|e| format!("write {glb_rel}: {e}"))?;
    let sha = sha256_hex(&glb_bytes);

    let existing_specs: Value =
        serde_json::from_str(&asset.specs_json).unwrap_or_else(|_| json!({}));
    let new_specs = build_tree_specs_json(sp, is_sapling, Some(&existing_specs));
    let new_model_num = format!(
        "{}{}",
        sp.scientific_name,
        if is_sapling { " (Sapling)" } else { "" }
    );
    let ts = now_utc();

    diesel::update(physical_assets::table.filter(physical_assets::id.eq(asset_id)))
        .set((
            physical_assets::model_number.eq(Some(new_model_num)),
            physical_assets::specs_json.eq(new_specs.to_string()),
            physical_assets::updated_at.eq(&ts),
        ))
        .execute(conn)
        .map_err(|e| format!("update tree asset specs: {e}"))?;

    diesel::update(equipment_3d_models::table.filter(equipment_3d_models::id.eq(&mdl.id)))
        .set((
            equipment_3d_models::glb_relative_path.eq(&glb_rel),
            equipment_3d_models::glb_sha256.eq(&sha),
            equipment_3d_models::center_z.eq(new_center_z),
            equipment_3d_models::size_x.eq(new_sx),
            equipment_3d_models::size_y.eq(new_sy),
            equipment_3d_models::size_z.eq(new_sz),
            equipment_3d_models::model_tier.eq("oem_cad_tier3"),
            equipment_3d_models::updated_at.eq(&ts),
        ))
        .execute(conn)
        .map_err(|e| format!("update tree 3D model: {e}"))?;

    if let Some(ref eid) = asset.spatial_element_id {
        let _ = diesel::update(spatial_elements::table.filter(spatial_elements::id.eq(eid)))
            .set((
                spatial_elements::origin_z.eq(new_center_z),
                spatial_elements::bbox_min_x.eq(mdl.center_x - new_sx * 0.5),
                spatial_elements::bbox_max_x.eq(mdl.center_x + new_sx * 0.5),
                spatial_elements::bbox_min_y.eq(mdl.center_y - new_sy * 0.5),
                spatial_elements::bbox_max_y.eq(mdl.center_y + new_sy * 0.5),
                spatial_elements::bbox_min_z.eq(new_center_z - new_sz * 0.5),
                spatial_elements::bbox_max_z.eq(new_center_z + new_sz * 0.5),
                spatial_elements::glb_chunk_key.eq(Some(&glb_rel)),
                spatial_elements::updated_at.eq(&ts),
            ))
            .execute(conn);
    }

    Ok(format!(
        "{} → {}{}",
        asset.name,
        sp.display_name,
        if is_sapling { " (Sapling)" } else { " (Mature)" }
    ))
}
