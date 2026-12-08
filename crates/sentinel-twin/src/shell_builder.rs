use std::path::{Path, PathBuf};
use std::process::Command;

use diesel::sqlite::SqliteConnection;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::glb_builder::generate_room_shell_glb;
use crate::rig_plan::{apply_rig_plan, PlanFloor, PlanRoom, RigPlan};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParametricOpening {
    /// `"door"`, `"window"`, or `"opening"`
    pub kind: String,
    pub offset_m: f64,
    pub width_m: f64,
    #[serde(default)]
    pub sill_z: f64,
    #[serde(default = "default_opening_height")]
    pub height_m: f64,
}

fn default_opening_height() -> f64 {
    2.10
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParametricWall {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    #[serde(default = "default_ceiling_h")]
    pub height: f64,
    #[serde(default = "default_wall_t")]
    pub thickness: f64,
    #[serde(default = "default_true")]
    pub is_exterior: bool,
    #[serde(default)]
    pub openings: Vec<ParametricOpening>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParametricRoom {
    pub id: String,
    pub name: String,
    pub polygon: Vec<[f64; 2]>,
    #[serde(default = "default_floor_style")]
    pub floor_style: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParametricHouseSpec {
    pub name: String,
    #[serde(default = "default_floor_id")]
    pub floor_id: String,
    #[serde(default)]
    pub elevation_z: f64,
    #[serde(default = "default_ceiling_h")]
    pub ceiling_height_m: f64,
    #[serde(default = "default_wall_t")]
    pub wall_thickness_m: f64,
    #[serde(default = "default_roof_pitch")]
    pub roof_pitch_deg: f64,
    #[serde(default = "default_true")]
    pub generate_exterior: bool,
    #[serde(default = "default_true")]
    pub generate_framing: bool,
    pub walls: Vec<ParametricWall>,
    #[serde(default)]
    pub rooms: Vec<ParametricRoom>,
}

fn default_ceiling_h() -> f64 {
    2.75
}
fn default_wall_t() -> f64 {
    0.14
}
fn default_roof_pitch() -> f64 {
    24.0
}
fn default_floor_id() -> String {
    "fl_main".to_string()
}
fn default_floor_style() -> String {
    "hardwood".to_string()
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShellBuildReport {
    pub walls_built: usize,
    pub rooms_registered: usize,
    pub layers_generated: Vec<String>,
    pub used_blender: bool,
}

fn find_blender_executable() -> Option<PathBuf> {
    for candidate in [
        "/Applications/Blender.app/Contents/MacOS/Blender",
        "/usr/local/bin/blender",
        "/opt/homebrew/bin/blender",
    ] {
        let p = PathBuf::from(candidate);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn find_parametric_builder_script() -> Option<PathBuf> {
    let mut candidates = vec![
        PathBuf::from("tools/blender_parametric_house.py"),
    ];
    if let Ok(root) = std::env::var("SENTINEL_STUDIO_REPO") {
        candidates.push(PathBuf::from(root).join("tools/blender_parametric_house.py"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("../Resources/tools/blender_parametric_house.py"));
            candidates.push(dir.join("tools/blender_parametric_house.py"));
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// Parses an Apple `RoomPlan` JSON (`roomplan/structure.json` from multi-room `StructureBuilder`
/// OR `roomplan/room.json` from a single room scan) into a universal `ParametricHouseSpec`
/// in canonical Building Z-up meters (`x_b = x_ar`, `y_b = -z_ar`, `z_b = y_ar`).
pub fn parse_roomplan_structure_to_spec(pkg_dir: &Path, house_name: &str) -> Result<ParametricHouseSpec, String> {
    let json_path = [
        pkg_dir.join("roomplan/structure.json"),
        pkg_dir.join("roomplan/room.json"),
    ]
    .into_iter()
    .find(|p| p.is_file())
    .ok_or_else(|| "No roomplan/structure.json or roomplan/room.json found in package".to_string())?;

    let raw = std::fs::read_to_string(&json_path).map_err(|e| format!("read roomplan json: {e}"))?;
    let val: Value = serde_json::from_str(&raw).map_err(|e| format!("parse roomplan json: {e}"))?;

    let parse_surface = |item: &Value| -> Option<(f64, f64, f64, f64, f64, f64, f64)> {
        // Apple CapturedRoom.Surface JSON: transform is 16-float column-major 4x4, dimensions is [w, h, d]
        let t = item.get("transform")?.as_array()?;
        let d = item.get("dimensions")?.as_array()?;
        if t.len() < 16 || d.len() < 2 {
            return None;
        }
        let m = |i: usize| t[i].as_f64().unwrap_or(0.0);
        // ARKit Y-up center (tx, ty, tz) -> Building Z-up (tx, -tz, ty)
        let cx = m(12);
        let cy = -m(14);
        let cz = m(13);
        // Wall local X axis in ARKit is column 0: (m0, m1, m2) -> Building XY (m0, -m2)
        let ux = m(0);
        let uy = -m(2);
        let ulen = (ux * ux + uy * uy).sqrt().max(1e-6);
        let nx = ux / ulen;
        let ny = uy / ulen;
        let width = d[0].as_f64().unwrap_or(1.0);
        let height = d[1].as_f64().unwrap_or(2.6);
        Some((cx, cy, cz, nx, ny, width, height))
    };

    // Collect openings (doors, windows, openings) to associate with nearest wall
    let mut all_openings: Vec<(String, f64, f64, f64, f64, f64)> = Vec::new();
    for (arr_key, kind) in [("doors", "door"), ("windows", "window"), ("openings", "opening")] {
        if let Some(arr) = val.get(arr_key).and_then(|v| v.as_array()) {
            for item in arr {
                if let Some((cx, cy, cz, _nx, _ny, w, h)) = parse_surface(item) {
                    all_openings.push((kind.to_string(), cx, cy, cz, w, h));
                }
            }
        }
    }

    let mut walls: Vec<ParametricWall> = Vec::new();
    let mut min_z = f64::INFINITY;
    let mut max_h = 2.65_f64;

    if let Some(arr) = val.get("walls").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some((cx, cy, cz, nx, ny, w, h)) = parse_surface(item) {
                let half = w * 0.5;
                let x0 = cx - nx * half;
                let y0 = cy - ny * half;
                let x1 = cx + nx * half;
                let y1 = cy + ny * half;
                let z_bot = cz - h * 0.5;
                if z_bot < min_z {
                    min_z = z_bot;
                }
                if h > max_h {
                    max_h = h;
                }

                // Match openings lying within 0.35m of this wall segment
                let mut wall_ops = Vec::new();
                for (kind, ox, oy, oz, ow, oh) in &all_openings {
                    let rx = ox - x0;
                    let ry = oy - y0;
                    let proj = rx * nx + ry * ny;
                    let perp = (rx * (-ny) + ry * nx).abs();
                    if perp < 0.35 && proj >= 0.0 && proj <= w {
                        let sill = ((oz - oh * 0.5) - z_bot).max(0.0);
                        wall_ops.push(ParametricOpening {
                            kind: kind.clone(),
                            offset_m: (proj - ow * 0.5).clamp(0.05, (w - ow).max(0.05)),
                            width_m: *ow,
                            sill_z: if kind == "door" { 0.0 } else { sill },
                            height_m: *oh,
                        });
                    }
                }

                walls.push(ParametricWall {
                    x0,
                    y0,
                    x1,
                    y1,
                    height: h,
                    thickness: 0.14,
                    is_exterior: true,
                    openings: wall_ops,
                });
            }
        }
    }

    if walls.is_empty() {
        return Err("RoomPlan JSON contained 0 wall surfaces".to_string());
    }

    // Shift XY origin so bounding box starts cleanly near (0, 0)
    let min_x = walls.iter().map(|w| w.x0.min(w.x1)).fold(f64::INFINITY, f64::min);
    let min_y = walls.iter().map(|w| w.y0.min(w.y1)).fold(f64::INFINITY, f64::min);
    for w in &mut walls {
        w.x0 -= min_x;
        w.x1 -= min_x;
        w.y0 -= min_y;
        w.y1 -= min_y;
    }

    Ok(ParametricHouseSpec {
        name: house_name.to_string(),
        floor_id: "fl_main".to_string(),
        elevation_z: 0.0,
        ceiling_height_m: max_h.clamp(2.3, 4.2),
        wall_thickness_m: 0.14,
        roof_pitch_deg: 24.0,
        generate_exterior: true,
        generate_framing: true,
        walls,
        rooms: vec![],
    })
}

/// Builds clean parametric 3D `.glb` layers (Interior, Exterior, Framing) from any `ParametricHouseSpec`
/// via headless Blender 4.1 (or Rust fallback) and registers them live in SQLite!
pub fn build_house_shell_from_spec(
    conn: &mut SqliteConnection,
    assets_dir: &Path,
    spec: &ParametricHouseSpec,
) -> Result<ShellBuildReport, String> {
    if spec.walls.is_empty() && spec.rooms.is_empty() {
        return Err("House spec needs at least 1 wall or room".to_string());
    }
    let specs_dir = assets_dir.join("specs");
    let out_dir = assets_dir.join("rooms");
    std::fs::create_dir_all(&specs_dir).map_err(|e| format!("mkdir specs: {e}"))?;
    std::fs::create_dir_all(&out_dir).map_err(|e| format!("mkdir rooms: {e}"))?;

    let spec_path = specs_dir.join(format!("{}_spec.json", spec.floor_id));
    let spec_json = serde_json::to_string_pretty(spec).map_err(|e| format!("serialize spec: {e}"))?;
    std::fs::write(&spec_path, spec_json).map_err(|e| format!("write spec: {e}"))?;

    let mut used_blender = false;
    let mut bmin = [0.0, 0.0, spec.elevation_z];
    let mut bmax = [8.0, 6.0, spec.elevation_z + spec.ceiling_height_m];
    let mut interior_glb_rel: Option<String> = None;
    let mut exterior_glb_rel: Option<String> = None;
    let mut framing_glb_rel: Option<String> = None;

    if let (Some(blender), Some(script)) = (find_blender_executable(), find_parametric_builder_script()) {
        let status = Command::new(&blender)
            .args([
                "--background",
                "--python",
                script.to_str().unwrap_or(""),
                "--",
                spec_path.to_str().unwrap_or(""),
                out_dir.to_str().unwrap_or(""),
            ])
            .output()
            .map_err(|e| format!("run blender parametric builder: {e}"))?;

        if status.status.success() {
            used_blender = true;
            if let Ok(rep_txt) = std::fs::read_to_string(out_dir.join("build_report.json")) {
                if let Ok(v) = serde_json::from_str::<Value>(&rep_txt) {
                    if let Some(arr) = v.get("bounds_min").and_then(|x| x.as_array()) {
                        if arr.len() == 3 {
                            bmin = [
                                arr[0].as_f64().unwrap_or(0.0),
                                arr[1].as_f64().unwrap_or(0.0),
                                arr[2].as_f64().unwrap_or(spec.elevation_z),
                            ];
                        }
                    }
                    if let Some(arr) = v.get("bounds_max").and_then(|x| x.as_array()) {
                        if arr.len() == 3 {
                            bmax = [
                                arr[0].as_f64().unwrap_or(8.0),
                                arr[1].as_f64().unwrap_or(6.0),
                                arr[2].as_f64().unwrap_or(spec.elevation_z + spec.ceiling_height_m),
                            ];
                        }
                    }
                }
            }
            let int_p = format!("rooms/{}_parametric_interior.glb", spec.floor_id);
            if assets_dir.join(&int_p).is_file() {
                interior_glb_rel = Some(int_p);
            }
            if assets_dir.join("rooms/fl_exterior_parametric.glb").is_file() {
                exterior_glb_rel = Some("rooms/fl_exterior_parametric.glb".to_string());
            }
            if assets_dir.join("rooms/fl_framing_parametric.glb").is_file() {
                framing_glb_rel = Some("rooms/fl_framing_parametric.glb".to_string());
            }
        }
    }

    // Pure-Rust fallback if Blender wasn't available
    if interior_glb_rel.is_none() {
        let xs: Vec<f64> = spec.walls.iter().flat_map(|w| [w.x0, w.x1]).collect();
        let ys: Vec<f64> = spec.walls.iter().flat_map(|w| [w.y0, w.y1]).collect();
        let x0 = xs.iter().copied().fold(0.0_f64, f64::min);
        let x1 = xs.iter().copied().fold(8.0_f64, f64::max);
        let y0 = ys.iter().copied().fold(0.0_f64, f64::min);
        let y1 = ys.iter().copied().fold(6.0_f64, f64::max);
        bmin = [x0, y0, spec.elevation_z];
        bmax = [x1, y1, spec.elevation_z + spec.ceiling_height_m];
        let glb_bytes = generate_room_shell_glb(
            &spec.name,
            (x1 - x0).max(2.0) as f32,
            (y1 - y0).max(2.0) as f32,
            spec.ceiling_height_m as f32,
        );
        let rel = format!("rooms/{}_parametric_interior.glb", spec.floor_id);
        std::fs::write(assets_dir.join(&rel), glb_bytes).map_err(|e| format!("write fallback glb: {e}"))?;
        interior_glb_rel = Some(rel);
    }

    let mut floors = vec![PlanFloor {
        id: spec.floor_id.clone(),
        name: if spec.floor_id == "fl_lower" {
            "Lower".into()
        } else if spec.floor_id == "fl_upper" {
            "2nd Floor".into()
        } else {
            "1st Floor".into()
        },
        elevation_z: spec.elevation_z,
        layer: Some("architectural".into()),
        description: Some(format!("Parametric shell for {}", spec.name)),
    }];

    let mut rooms: Vec<PlanRoom> = Vec::new();
    let mut layers_generated = Vec::new();

    if let Some(int_rel) = interior_glb_rel {
        layers_generated.push("Interior".to_string());
        rooms.push(PlanRoom {
            id: format!("rm_{}_shell", spec.floor_id),
            name: format!("{} Interior", spec.name),
            floor_id: Some(spec.floor_id.clone()),
            layer: Some("architectural".into()),
            glb_path: Some(int_rel),
            bounds_min: Some(bmin),
            bounds_max: Some(bmax),
            description: Some(format!("{} parametric walls", spec.walls.len())),
        });
    }
    if let Some(ext_rel) = exterior_glb_rel {
        layers_generated.push("Exterior".to_string());
        floors.push(PlanFloor {
            id: "fl_exterior".into(),
            name: "Exterior".into(),
            elevation_z: spec.elevation_z,
            layer: Some("exterior".into()),
            description: Some("Parametric exterior siding & roof".into()),
        });
        rooms.push(PlanRoom {
            id: "rm_exterior_shell".into(),
            name: "Exterior".into(),
            floor_id: Some("fl_exterior".into()),
            layer: Some("exterior".into()),
            glb_path: Some(ext_rel),
            bounds_min: Some(bmin),
            bounds_max: Some([bmax[0], bmax[1], bmax[2] + 2.2]),
            description: Some("Auto-generated parametric exterior & roof".into()),
        });
    }
    if let Some(fr_rel) = framing_glb_rel {
        layers_generated.push("Framing".to_string());
        floors.push(PlanFloor {
            id: "fl_framing".into(),
            name: "Frame".into(),
            elevation_z: spec.elevation_z,
            layer: Some("structural".into()),
            description: Some("16\" OC structural framing".into()),
        });
        rooms.push(PlanRoom {
            id: "rm_framing_parametric".into(),
            name: "Framing".into(),
            floor_id: Some("fl_framing".into()),
            layer: Some("structural".into()),
            glb_path: Some(fr_rel),
            bounds_min: Some(bmin),
            bounds_max: Some(bmax),
            description: Some("Auto-generated 16\" OC studs & joists".into()),
        });
    }

    // Also register named semantic rooms from the spec so the Outliner & Equipment Picker know every room
    for r in &spec.rooms {
        if r.polygon.len() < 3 {
            continue;
        }
        let rx0 = r.polygon.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
        let rx1 = r.polygon.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
        let ry0 = r.polygon.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
        let ry1 = r.polygon.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
        rooms.push(PlanRoom {
            id: r.id.clone(),
            name: r.name.clone(),
            floor_id: Some(spec.floor_id.clone()),
            layer: Some("architectural".into()),
            glb_path: None,
            bounds_min: Some([rx0, ry0, spec.elevation_z]),
            bounds_max: Some([rx1, ry1, spec.elevation_z + spec.ceiling_height_m]),
            description: Some(format!("Floor: {}", r.floor_style)),
        });
    }

    let plan = RigPlan {
        floors,
        rooms: rooms.clone(),
        assets: vec![],
        routes: vec![],
    };
    apply_rig_plan(conn, assets_dir, &plan, Some(assets_dir))?;

    Ok(ShellBuildReport {
        walls_built: spec.walls.len(),
        rooms_registered: rooms.len(),
        layers_generated,
        used_blender,
    })
}

/// A 2D opening along a traced blueprint wall, in normalized `[0..1]` fraction along the wall.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TracedBlueprintOpening {
    /// `"door"` or `"window"`
    pub kind: String,
    /// Center position along the wall segment in `[0.05..0.95]`
    pub t: f64,
    /// Physical opening width in meters (default 0.90 door, 1.20 window)
    #[serde(default = "default_traced_opening_w")]
    pub width_m: f64,
}

fn default_traced_opening_w() -> f64 {
    0.95
}

/// A wall traced over a 2D blueprint canvas in normalized `[0..1, 0..1]` image coordinates
/// (top-left `(0, 0)`, bottom-right `(1, 1)`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TracedBlueprintWall {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    #[serde(default = "default_true")]
    pub is_exterior: bool,
    #[serde(default)]
    pub openings: Vec<TracedBlueprintOpening>,
}

/// Uses Gemini Vision to automatically trace architectural walls, exterior boundaries,
/// doors, and windows from a rendered floorplan/blueprint PNG image in normalized `[0..1, 0..1]` coordinates.
pub async fn ai_trace_blueprint_image(
    image_path: &Path,
    gemini_api_key: &str,
) -> Result<Vec<TracedBlueprintWall>, String> {
    use base64::Engine as _;

    let api_key = gemini_api_key.trim();
    if api_key.is_empty() {
        return Err("Gemini API key is required for AI Auto-Trace (configure it in Settings or Vision AI)".into());
    }
    let bytes = std::fs::read(image_path).map_err(|e| format!("read blueprint image: {e}"))?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    let mime = match image_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("png")
        .to_ascii_lowercase()
        .as_str()
    {
        "jpg" | "jpeg" => "image/jpeg",
        _ => "image/png",
    };

    let prompt = r#"You are an architectural CAD draftsman analyzing a residential floor plan image.
Extract the primary exterior perimeter walls and major interior partition walls as crisp straight line segments in normalized image coordinates where (0.0, 0.0) is top-left and (1.0, 1.0) is bottom-right.
Snap nearly horizontal or vertical walls so x0==x1 or y0==y1 where appropriate, and connect corners cleanly.
Also list any visible doors or windows along each wall with normalized position `t` in [0.1, 0.9] and approximate width in meters (`width_m`, e.g. 0.9 for doors, 1.2 for windows).
Return ONLY valid JSON matching this exact schema (no markdown fences):
{
  "walls": [
    {
      "x0": 0.15, "y0": 0.20, "x1": 0.85, "y1": 0.20,
      "is_exterior": true,
      "openings": [{"kind": "window", "t": 0.5, "width_m": 1.4}]
    }
  ]
}"#;

    let body = serde_json::json!({
        "contents": [{
            "parts": [
                { "text": prompt },
                { "inline_data": { "mime_type": mime, "data": b64 } }
            ]
        }],
        "generationConfig": {
            "temperature": 0.1,
            "responseMimeType": "application/json"
        }
    });

    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent?key={api_key}"
    );
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(45))
        .build()
        .map_err(|e| format!("http client: {e}"))?;
    let resp = client
        .post(&url)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Gemini request failed: {e}"))?;
    if !resp.status().is_success() {
        let code = resp.status();
        let txt = resp.text().await.unwrap_or_default();
        return Err(format!("Gemini HTTP {code}: {}", &txt[..txt.len().min(200)]));
    }
    let val: Value = resp.json().await.map_err(|e| format!("parse Gemini response: {e}"))?;
    let text = val
        .pointer("/candidates/0/content/parts/0/text")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Gemini returned empty text".to_string())?;

    let cleaned = text
        .trim()
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim();
    let parsed: Value =
        serde_json::from_str(cleaned).map_err(|e| format!("parse traced walls JSON: {e}"))?;
    let walls_val = parsed
        .get("walls")
        .cloned()
        .unwrap_or(parsed);
    let mut walls: Vec<TracedBlueprintWall> =
        serde_json::from_value(walls_val).map_err(|e| format!("decode walls array: {e}"))?;

    walls.retain(|w| {
        let dx = w.x1 - w.x0;
        let dy = w.y1 - w.y0;
        (dx * dx + dy * dy).sqrt() > 0.015
    });
    for w in &mut walls {
        w.x0 = w.x0.clamp(0.01, 0.99);
        w.y0 = w.y0.clamp(0.01, 0.99);
        w.x1 = w.x1.clamp(0.01, 0.99);
        w.y1 = w.y1.clamp(0.01, 0.99);
    }
    if walls.is_empty() {
        return Err("AI Auto-Trace found 0 walls on this blueprint page".into());
    }
    Ok(walls)
}
