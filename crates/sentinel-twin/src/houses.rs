use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::db::{init_real_house_workspace, now_utc, open_and_migrate};
use crate::demo::seed_synthetic_calibration_workbench;
use crate::rig_plan::{apply_rig_plan, PlanFloor, RigPlan};

/// Persistent metadata for a managed residential digital twin workspace.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HouseProfile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub address: Option<String>,
    #[serde(default = "default_stories")]
    pub stories: u8,
    #[serde(default)]
    pub lat: Option<f64>,
    #[serde(default)]
    pub lon: Option<f64>,
    pub root_dir: PathBuf,
    pub db_file_name: String,
    #[serde(default)]
    pub is_demo: bool,
    pub created_at: String,
}

fn default_stories() -> u8 {
    2
}

impl HouseProfile {
    pub fn db_path(&self) -> PathBuf {
        self.root_dir.join(&self.db_file_name)
    }

    pub fn assets_dir(&self) -> PathBuf {
        self.root_dir.clone()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HouseRegistryFile {
    pub active_house_id: String,
    pub houses: Vec<HouseProfile>,
}

pub fn sentinel_home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join(".sentinel-twin"))
        .unwrap_or_else(|| PathBuf::from(".sentinel-twin"))
}

pub fn global_asset_library_dir() -> PathBuf {
    sentinel_home_dir().join("asset_library")
}

fn registry_config_path() -> PathBuf {
    std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join(".config").join("sentinel-twin").join("houses.json"))
        .unwrap_or_else(|| PathBuf::from("houses.json"))
}

/// Loads `~/.config/sentinel-twin/houses.json` and ensures the primary house (`my_house`)
/// and calibration sandbox (`demo`) are always present alongside any custom houses.
pub fn load_house_registry(default_house_root: &Path, demo_root: &Path) -> HouseRegistryFile {
    let path = registry_config_path();
    let mut reg: HouseRegistryFile = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    let primary_label = "My House".to_string();

    if !reg.houses.iter().any(|h| h.id == "my_house") {
        reg.houses.insert(
            0,
            HouseProfile {
                id: "my_house".to_string(),
                name: primary_label,
                address: Some("Primary Residence".to_string()),
                stories: 2,
                lat: None,
                lon: None,
                root_dir: default_house_root.to_path_buf(),
                db_file_name: "sentinel_twin.sqlite".to_string(),
                is_demo: false,
                created_at: now_utc(),
            },
        );
    }

    if !reg.houses.iter().any(|h| h.id == "demo") {
        reg.houses.push(HouseProfile {
            id: "demo".to_string(),
            name: "Calibration Demo".to_string(),
            address: Some("Synthetic Test Sandbox".to_string()),
            stories: 1,
            lat: None,
            lon: None,
            root_dir: demo_root.to_path_buf(),
            db_file_name: "sentinel_twin_demo.sqlite".to_string(),
            is_demo: true,
            created_at: now_utc(),
        });
    }

    if reg.active_house_id.is_empty()
        || !reg.houses.iter().any(|h| h.id == reg.active_house_id)
    {
        reg.active_house_id = "my_house".to_string();
    }

    let _ = save_house_registry(&reg);
    reg
}

pub fn save_house_registry(reg: &HouseRegistryFile) -> Result<(), String> {
    let path = registry_config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir config: {e}"))?;
    }
    let json = serde_json::to_string_pretty(reg).map_err(|e| format!("serialize houses: {e}"))?;
    std::fs::write(&path, json).map_err(|e| format!("write houses.json: {e}"))?;
    Ok(())
}

/// Ensures the target house directory and migrated SQLite database exist on disk.
pub fn ensure_house_initialized(house: &HouseProfile) -> Result<PathBuf, String> {
    if house.is_demo {
        let db = house.db_path();
        if !db.is_file() {
            seed_synthetic_calibration_workbench(&house.root_dir)?;
        }
        return Ok(db);
    }
    let db = init_real_house_workspace(&house.root_dir)?;
    Ok(db)
}

/// Creates a brand new residential twin workspace under `~/.sentinel-twin/houses/<slug>/`
/// with clean onion-peel floor layers ready for iPhone RoomPlan scans, Blueprint tracing, or Lot GIS.
pub fn create_new_house(
    reg: &mut HouseRegistryFile,
    name: &str,
    address: Option<String>,
    stories: u8,
    lat: Option<f64>,
    lon: Option<f64>,
) -> Result<HouseProfile, String> {
    let clean_name = name.trim();
    if clean_name.is_empty() {
        return Err("House name cannot be empty".to_string());
    }
    let slug: String = clean_name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let short = &uuid::Uuid::new_v4().to_string()[..6];
    let id = format!(
        "house_{}_{}",
        if slug.is_empty() { "home" } else { &slug[..slug.len().min(20)] },
        short
    );
    let root_dir = sentinel_home_dir().join("houses").join(&id);
    let db_path = init_real_house_workspace(&root_dir)?;

    // Seed clean onion-peel floor layers so Studio's bottom layer switcher works immediately
    let mut floors = vec![
        PlanFloor {
            id: "fl_exterior".into(),
            name: "Exterior".into(),
            elevation_z: 0.0,
            layer: Some("exterior".into()),
            description: Some("Exterior shell, siding & roof".into()),
        },
        PlanFloor {
            id: "fl_framing".into(),
            name: "Frame".into(),
            elevation_z: 0.0,
            layer: Some("structural".into()),
            description: Some("Structural framing & joists".into()),
        },
        PlanFloor {
            id: "fl_main".into(),
            name: "1st Floor".into(),
            elevation_z: 0.0,
            layer: Some("architectural".into()),
            description: Some("Main living level".into()),
        },
        PlanFloor {
            id: "fl_site".into(),
            name: "Site".into(),
            elevation_z: -0.3,
            layer: Some("site".into()),
            description: Some("Lot terrain, driveway & exterior utilities".into()),
        },
    ];
    if stories >= 2 {
        floors.push(PlanFloor {
            id: "fl_upper".into(),
            name: "2nd Floor".into(),
            elevation_z: 3.0,
            layer: Some("architectural".into()),
            description: Some("Upper story".into()),
        });
    }
    if stories >= 3 {
        floors.push(PlanFloor {
            id: "fl_lower".into(),
            name: "Lower".into(),
            elevation_z: -2.8,
            layer: Some("architectural".into()),
            description: Some("Lower / Basement level".into()),
        });
    }

    if let Ok(mut conn) = open_and_migrate(&db_path) {
        let plan = RigPlan {
            floors,
            rooms: vec![],
            assets: vec![],
            routes: vec![],
        };
        let _ = apply_rig_plan(&mut conn, &root_dir, &plan, Some(&root_dir));
    }

    let profile = HouseProfile {
        id: id.clone(),
        name: clean_name.to_string(),
        address: address.filter(|a| !a.trim().is_empty()),
        stories: stories.clamp(1, 3),
        lat,
        lon,
        root_dir,
        db_file_name: "sentinel_twin.sqlite".to_string(),
        is_demo: false,
        created_at: now_utc(),
    };
    reg.houses.push(profile.clone());
    reg.active_house_id = id;
    save_house_registry(reg)?;
    Ok(profile)
}

pub fn update_house_coordinates(
    reg: &mut HouseRegistryFile,
    house_id: &str,
    lat: f64,
    lon: f64,
) -> Result<(), String> {
    if let Some(h) = reg.houses.iter_mut().find(|h| h.id == house_id) {
        h.lat = Some(lat);
        h.lon = Some(lon);
        save_house_registry(reg)?;
    }
    Ok(())
}

pub fn delete_custom_house(reg: &mut HouseRegistryFile, house_id: &str) -> Result<(), String> {
    if house_id == "my_house" || house_id == "demo" {
        return Err("Built-in primary and demo workspaces cannot be deleted".to_string());
    }
    if let Some(pos) = reg.houses.iter().position(|h| h.id == house_id) {
        let removed = reg.houses.remove(pos);
        if removed.root_dir.starts_with(sentinel_home_dir().join("houses")) {
            let _ = std::fs::remove_dir_all(&removed.root_dir);
        }
        if reg.active_house_id == house_id {
            reg.active_house_id = "my_house".to_string();
        }
        save_house_registry(reg)?;
    }
    Ok(())
}
