use std::path::Path;
use std::time::Duration;

use diesel::sqlite::SqliteConnection;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::glb_builder::generate_site_lot_glb;
use crate::rig_plan::{apply_rig_plan, PlanFloor, PlanRoom, RigPlan};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LotContextReport {
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub elevation_m: Option<f64>,
    pub osm_buildings_found: usize,
    pub used_osm_gis: bool,
    pub glb_relative_path: String,
    pub summary: String,
}

/// Fetches GIS site context (Nominatim address geocoding + OpenStreetMap Overpass nearby
/// building footprints, falling back cleanly to a calibrated residential lot grade if offline),
/// builds `rooms/fl_site_context.glb`, and registers the `Site` layer (`fl_site`) in SQLite.
pub async fn fetch_and_build_lot_context(
    conn: &mut SqliteConnection,
    assets_dir: &Path,
    house_name: &str,
    address: Option<&str>,
    initial_lat_lon: Option<(f64, f64)>,
    house_center_xy: [f64; 2],
    house_span_xy: [f64; 2],
) -> Result<LotContextReport, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .user_agent("SentinelStudio/1.0 (residential-digital-twin)")
        .build()
        .map_err(|e| format!("http client: {e}"))?;

    // 1. Resolve coordinates via provided lat/lon or Nominatim geocoding
    let mut coords = initial_lat_lon;
    if coords.is_none() {
        if let Some(addr) = address.map(str::trim).filter(|s| !s.is_empty()) {
            let encoded: String = addr
                .bytes()
                .map(|b| match b {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                        (b as char).to_string()
                    }
                    b' ' => "+".to_string(),
                    _ => format!("%{:02X}", b),
                })
                .collect();
            let url = format!(
                "https://nominatim.openstreetmap.org/search?format=json&limit=1&q={encoded}"
            );
            if let Ok(resp) = client.get(&url).send().await {
                if let Ok(arr) = resp.json::<Vec<Value>>().await {
                    if let Some(first) = arr.first() {
                        let lat = first.get("lat").and_then(|v| v.as_str()).and_then(|s| s.parse::<f64>().ok());
                        let lon = first.get("lon").and_then(|v| v.as_str()).and_then(|s| s.parse::<f64>().ok());
                        if let (Some(la), Some(lo)) = (lat, lon) {
                            coords = Some((la, lo));
                        }
                    }
                }
            }
        }
    }

    // 2. Query OpenStreetMap Overpass for nearby buildings within 42m (ignoring self footprint)
    let mut neighbor_boxes: Vec<([f32; 2], [f32; 2], f32)> = Vec::new();
    let mut used_osm_gis = false;
    if let Some((lat, lon)) = coords {
        let query = format!(
            "[out:json][timeout:5];(way[\"building\"](around:42,{lat:.6},{lon:.6}););out body;>;out skel qt;"
        );
        if let Ok(resp) = client
            .post("https://overpass-api.de/api/interpreter")
            .body(query)
            .send()
            .await
        {
            if let Ok(val) = resp.json::<Value>().await {
                if let Some(elements) = val.get("elements").and_then(|v| v.as_array()) {
                    used_osm_gis = true;
                    let mut nodes: std::collections::HashMap<i64, (f64, f64)> = std::collections::HashMap::new();
                    for el in elements {
                        if el.get("type").and_then(|v| v.as_str()) == Some("node") {
                            if let (Some(id), Some(la), Some(lo)) = (
                                el.get("id").and_then(|v| v.as_i64()),
                                el.get("lat").and_then(|v| v.as_f64()),
                                el.get("lon").and_then(|v| v.as_f64()),
                            ) {
                                nodes.insert(id, (la, lo));
                            }
                        }
                    }
                    let meters_per_lat = 111_132.0;
                    let meters_per_lon = 111_320.0 * lat.to_radians().cos().abs().max(0.1);
                    for el in elements {
                        if el.get("type").and_then(|v| v.as_str()) == Some("way") {
                            if let Some(nds) = el.get("nodes").and_then(|v| v.as_array()) {
                                let mut min_x = f64::INFINITY;
                                let mut max_x = f64::NEG_INFINITY;
                                let mut min_y = f64::INFINITY;
                                let mut max_y = f64::NEG_INFINITY;
                                for nid in nds.iter().filter_map(|v| v.as_i64()) {
                                    if let Some(&(nla, nlo)) = nodes.get(&nid) {
                                        let dx = (nlo - lon) * meters_per_lon + house_center_xy[0];
                                        let dy = (nla - lat) * meters_per_lat + house_center_xy[1];
                                        min_x = min_x.min(dx);
                                        max_x = max_x.max(dx);
                                        min_y = min_y.min(dy);
                                        max_y = max_y.max(dy);
                                    }
                                }
                                if min_x.is_finite() {
                                    let cx = (min_x + max_x) * 0.5;
                                    let cy = (min_y + max_y) * 0.5;
                                    let sx = (max_x - min_x).clamp(2.5, 22.0);
                                    let sy = (max_y - min_y).clamp(2.5, 22.0);
                                    // Skip the subject house itself (closest to house_center_xy)
                                    let dist = ((cx - house_center_xy[0]).powi(2) + (cy - house_center_xy[1]).powi(2)).sqrt();
                                    if dist > (house_span_xy[0].max(house_span_xy[1]) * 0.55).max(7.5) {
                                        let levels = el
                                            .get("tags")
                                            .and_then(|t| t.get("building:levels"))
                                            .and_then(|v| v.as_str())
                                            .and_then(|s| s.parse::<f32>().ok())
                                            .unwrap_or(1.5);
                                        neighbor_boxes.push(([cx as f32, cy as f32], [sx as f32, sy as f32], (levels * 3.1).clamp(3.2, 10.0)));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let lot_w = (house_span_xy[0] * 2.2).clamp(24.0, 56.0) as f32;
    let lot_d = (house_span_xy[1] * 2.5).clamp(28.0, 64.0) as f32;
    let glb = generate_site_lot_glb(
        &format!("{house_name} Lot & Site"),
        [house_center_xy[0] as f32, house_center_xy[1] as f32],
        lot_w,
        lot_d,
        -0.06,
        &neighbor_boxes,
    );

    let rooms_dir = assets_dir.join("rooms");
    std::fs::create_dir_all(&rooms_dir).map_err(|e| format!("mkdir rooms: {e}"))?;
    let rel = "rooms/fl_site_context.glb".to_string();
    std::fs::write(assets_dir.join(&rel), &glb).map_err(|e| format!("write site glb: {e}"))?;

    let half_w = lot_w as f64 * 0.5;
    let half_d = lot_d as f64 * 0.5;
    let plan = RigPlan {
        floors: vec![PlanFloor {
            id: "fl_site".into(),
            name: "Site".into(),
            elevation_z: -0.10,
            layer: Some("site".into()),
            description: Some("Auto-generated parcel grade, driveway, road & OSM neighborhood context".into()),
        }],
        rooms: vec![PlanRoom {
            id: "rm_site_lot_context".into(),
            name: "Lot & Site Context".into(),
            floor_id: Some("fl_site".into()),
            layer: Some("site".into()),
            glb_path: Some(rel.clone()),
            bounds_min: Some([house_center_xy[0] - half_w, house_center_xy[1] - half_d, -0.3]),
            bounds_max: Some([house_center_xy[0] + half_w, house_center_xy[1] + half_d, 6.0]),
            description: Some(format!(
                "Generated lot context ({} nearby OSM buildings)",
                neighbor_boxes.len()
            )),
        }],
        assets: vec![],
        routes: vec![],
    };
    apply_rig_plan(conn, assets_dir, &plan, Some(assets_dir))?;

    let summary = if let Some((la, lo)) = coords {
        if used_osm_gis {
            format!(
                "Built Site & Lot layer at ({la:.4}, {lo:.4}) with {} OSM neighbor footprints",
                neighbor_boxes.len()
            )
        } else {
            format!("Built Site & Lot layer at ({la:.4}, {lo:.4}) (standard residential grade)")
        }
    } else {
        "Built Site & Lot layer (standard residential lot, driveway & street)".to_string()
    };

    Ok(LotContextReport {
        latitude: coords.map(|c| c.0),
        longitude: coords.map(|c| c.1),
        elevation_m: None,
        osm_buildings_found: neighbor_boxes.len(),
        used_osm_gis,
        glb_relative_path: rel,
        summary,
    })
}
