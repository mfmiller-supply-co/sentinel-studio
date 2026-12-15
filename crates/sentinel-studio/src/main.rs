mod pbr_renderer;
mod state;
mod ui;

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use clap::Parser;
use gpui::*;
use sentinel_twin::server::{run_server_with_target, ServerTarget};

use crate::state::{ActiveProject, SentinelStudioView, StudioConfig, StudioWorkspace};

#[derive(Parser, Debug, Clone)]
#[command(
    name = "sentinel-studio",
    about = "Sentinel Studio — Native macOS GPUI + Metal PBR Digital Twin Authoring Suite"
)]
struct StudioArgs {
    /// Target the real production My House workspace
    #[arg(long, default_value_t = false)]
    house: bool,
    #[arg(long)]
    db: Option<PathBuf>,
    #[arg(long)]
    assets: Option<PathBuf>,
    #[arg(long)]
    export_out: Option<PathBuf>,
    #[arg(long)]
    web_dist: Option<PathBuf>,
    #[arg(long, default_value_t = 8765)]
    port: u16,
    /// Disable the embedded LAN ingest & Three.js preview server
    #[arg(long, default_value_t = false)]
    no_server: bool,
    /// Optional initial tab (viewport | systems | vision | align | capture | export | settings | blueprints)
    #[arg(long)]
    tab: Option<String>,
    /// Headless Metal PBR snapshot mode: render scene offscreen to PNG and exit without opening a window
    #[arg(long)]
    snapshot: Option<PathBuf>,
    #[arg(long, default_value_t = -28.0, allow_hyphen_values = true)]
    yaw: f32,
    #[arg(long, default_value_t = 36.0, allow_hyphen_values = true)]
    pitch: f32,
    #[arg(long, default_value_t = 1.05)]
    zoom: f32,
    #[arg(long, default_value_t = false)]
    solid_walls: bool,
    #[arg(long, default_value_t = 1440)]
    width: u32,
    #[arg(long, default_value_t = 900)]
    height: u32,
    /// Optional floor ID to isolate in headless --snapshot mode (e.g., fl_main, fl_lower, fl_site)
    #[arg(long)]
    floor: Option<String>,
    /// Optional comma-separated floor IDs to hide in headless --snapshot mode (e.g., fl_exterior,fl_site)
    #[arg(long)]
    hide_floors: Option<String>,
    /// Optional explicit Building Z-up camera target "x,y,z" in meters for focused --snapshot
    #[arg(long, allow_hyphen_values = true)]
    target: Option<String>,
    /// Optional camera orbit distance in meters for focused --snapshot
    #[arg(long)]
    dist: Option<f32>,
    /// Hide wires/pipes/conduit runs in headless --snapshot mode
    #[arg(long, default_value_t = false)]
    no_wires: bool,
    /// Render headless --snapshot in architectural Dusk / Night glow mode
    #[arg(long, default_value_t = false)]
    night: bool,
    /// Optional seasonal filter in headless --snapshot mode (all | winter | autumn | off)
    #[arg(long)]
    season: Option<String>,
    /// Optional solar hour (e.g. 9.0, 16.5) for astronomical sun/shadow simulation
    #[arg(long)]
    sun_hour: Option<f32>,
    /// Optional seasonal event ID to preview in snapshot (e.g. evt_santa_roof_landing)
    #[arg(long)]
    event_id: Option<String>,
    /// Optional timestamp in seconds along the event animation timeline (e.g. 9.5)
    #[arg(long, default_value_t = 9.0)]
    event_t: f32,
}

fn resolve_studio_roots() -> (PathBuf, PathBuf, PathBuf) {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));

    let bundle_resources = exe_dir.as_ref().and_then(|d| {
        if d.ends_with("Contents/MacOS") {
            Some(d.parent()?.join("Resources"))
        } else {
            None
        }
    });

    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(env_root) = std::env::var("SENTINEL_STUDIO_HOME") {
        candidates.push(PathBuf::from(env_root));
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd);
    }
    let manifest_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    if let Ok(canon) = std::fs::canonicalize(&manifest_root) {
        candidates.push(canon);
    }

    let workspace_root = candidates
        .into_iter()
        .find(|p| p.join("workbench-data").is_dir() || p.join("schemas/migrations").is_dir());

    let demo_root = workspace_root
        .as_ref()
        .map(|r| r.join("workbench-data"))
        .unwrap_or_else(|| PathBuf::from("workbench-data"));

    // Clean, persistent production folder for the user's REAL house scans & Blender models
    let house_root = std::env::var("HOME")
        .map(|h| PathBuf::from(h).join("Library/Application Support/Sentinel Studio/my-house"))
        .unwrap_or_else(|_| PathBuf::from("my-house-data"));

    let web_dist = bundle_resources
        .map(|r| r.join("web-dist"))
        .filter(|p| p.join("index.html").is_file())
        .or_else(|| {
            workspace_root
                .as_ref()
                .map(|r| r.join("web/twin-workbench/dist"))
                .filter(|p| p.join("index.html").is_file())
        })
        .unwrap_or_else(|| PathBuf::from("web/twin-workbench/dist"));

    (house_root, demo_root, web_dist)
}

fn load_last_project_preference() -> ActiveProject {
    let pref_path = std::env::var("HOME")
        .map(|h| PathBuf::from(h).join(".config/sentinel-twin/project.txt"))
        .ok();
    if let Some(p) = pref_path {
        if let Ok(s) = std::fs::read_to_string(p) {
            if s.trim() == "my_house" {
                return ActiveProject::MyHouse;
            }
        }
    }
    ActiveProject::CalibrationDemo
}

fn main() {
    let args = StudioArgs::parse();
    let (house_root, demo_root, def_web) = resolve_studio_roots();

    let active_project = if args.house {
        ActiveProject::MyHouse
    } else if args.db.is_some() {
        ActiveProject::CalibrationDemo
    } else {
        load_last_project_preference()
    };

    let (init_db, init_assets, init_export) = match active_project {
        ActiveProject::MyHouse => {
            let db = args.db.clone().unwrap_or_else(|| {
                sentinel_twin::db::init_real_house_workspace(&house_root)
                    .unwrap_or_else(|_| house_root.join("sentinel_house.sqlite"))
            });
            let assets = args.assets.clone().unwrap_or_else(|| house_root.clone());
            let exp = args
                .export_out
                .clone()
                .unwrap_or_else(|| assets.join("sentinel_house_release.stwin"));
            (db, assets, exp)
        }
        ActiveProject::CalibrationDemo => {
            let assets = args.assets.clone().unwrap_or_else(|| demo_root.clone());
            let db = args
                .db
                .clone()
                .unwrap_or_else(|| assets.join("sentinel_twin_demo.sqlite"));
            let exp = args
                .export_out
                .clone()
                .unwrap_or_else(|| assets.join("sentinel_release.stwin"));
            (db, assets, exp)
        }
    };

    // Headless Metal PBR visual verification snapshot (zero GUI windows!)
    if let Some(ref snap_path) = args.snapshot {
        let mut conn = match sentinel_twin::db::open_and_migrate(&init_db) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("Failed to open DB {}: {e}", init_db.display());
                std::process::exit(1);
            }
        };
        let scene = match sentinel_twin::db::load_twin_scene(&mut conn, &init_assets) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("Failed to load scene: {e}");
                std::process::exit(1);
            }
        };
        let mut renderer = match pbr_renderer::MetalPbrRenderer::new() {
            Ok(r) => r,
            Err(e) => {
                eprintln!("Metal PBR init failed: {e}");
                std::process::exit(1);
            }
        };
        let theme = &sentinel_twin::theme::THEMES[0];
        let empty = std::collections::HashSet::new();
        let mut hidden_rooms = std::collections::HashSet::new();
        if let Some(ref only_fl) = args.floor {
            let is_2d = args.pitch >= 88.0;
            for r in &scene.rooms {
                let parent = r.parent_id.as_deref();
                let keep = if is_2d {
                    match only_fl.as_str() {
                        "fl_site" => matches!(parent, Some("fl_site") | Some("fl_exterior")),
                        other => parent == Some(other),
                    }
                } else {
                    match only_fl.as_str() {
                        "fl_site" => matches!(parent, Some("fl_site") | Some("fl_exterior")),
                        "fl_exterior" => matches!(parent, Some("fl_site") | Some("fl_exterior")),
                        "fl_framing" => matches!(parent, Some("fl_site") | Some("fl_framing")),
                        "fl_main" => matches!(parent, Some("fl_site") | Some("fl_lower") | Some("fl_main")),
                        "fl_lower" => matches!(parent, Some("fl_site") | Some("fl_lower")),
                        other => parent == Some(other) || parent == Some("fl_site"),
                    }
                };
                if !keep {
                    hidden_rooms.insert(r.id.clone());
                }
            }
        }
        if let Some(ref hide_csv) = args.hide_floors {
            let hide_set: std::collections::HashSet<&str> =
                hide_csv.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
            for r in &scene.rooms {
                if r.parent_id.as_deref().map(|fid| hide_set.contains(fid)).unwrap_or(false) {
                    hidden_rooms.insert(r.id.clone());
                }
            }
        }
        let target_world_gltf = args.target.as_deref().and_then(|s| {
            let parts: Vec<f32> = s.split(',').filter_map(|p| p.trim().parse::<f32>().ok()).collect();
            if parts.len() == 3 {
                // Building Z-up (x, y, z) -> glTF Y-up (x, z, -y)
                Some([parts[0], parts[2], -parts[1]])
            } else {
                None
            }
        });
        let mut hidden_assets: std::collections::HashSet<String> = std::collections::HashSet::new();
        if let Some(ref s_mode) = args.season {
            let sm = s_mode.to_lowercase();
            if sm != "all" {
                for eq in &scene.equipment {
                    if eq.asset.asset_category == "seasonal" {
                        let season_val = serde_json::from_str::<serde_json::Value>(&eq.asset.specs_json)
                            .ok()
                            .and_then(|v| v.get("season").and_then(|s| s.as_str()).map(|s| s.to_lowercase()))
                            .unwrap_or_default();
                        let keep = match sm.as_str() {
                            "spring" => season_val.contains("spring"),
                            "summer" => season_val.contains("summer"),
                            "winter" | "winter_holiday" => season_val.contains("winter"),
                            "autumn" | "fall" => season_val.contains("autumn") || season_val.contains("fall"),
                            "off" | "none" => false,
                            _ => true,
                        };
                        if !keep {
                            hidden_assets.insert(eq.asset.id.clone());
                        }
                    }
                }
            }
        }
        let mut dyn_actors: Vec<pbr_renderer::DynamicEventActorRender> = Vec::new();
        if let Some(ev_id) = args.event_id.as_deref() {
            let events = state::load_seasonal_events(&init_assets, &scene);
            if let Some(ev) = events.iter().find(|e| e.event_id == ev_id) {
                dyn_actors = state::sample_event_actors_at(ev, args.event_t);
            }
        }
        let opts = pbr_renderer::PbrRenderOptions {
            width: args.width.clamp(320, 3840),
            height: args.height.clamp(240, 2160),
            camera: pbr_renderer::PbrCameraParams {
                yaw_deg: args.yaw,
                pitch_deg: args.pitch,
                zoom: args.zoom,
                pan_x: 0.0,
                pan_y: 0.0,
                target_world_gltf,
                dist_override: args.dist,
            },
            orthographic: args.pitch >= 88.0,
            theme,
            selected_asset_id: None,
            show_walls: args.solid_walls,
            show_connections: !args.no_wires,
            hidden_run_domains: &empty,
            show_outage_overlay: false,
            offline_assets: &empty,
            protected_assets: &empty,
            hidden_rooms: &hidden_rooms,
            hidden_assets: &hidden_assets,
            night_mode: args.night,
            frame_full_site: args.floor.is_none() || args.floor.as_deref() == Some("fl_site"),
            foliage_season: match args.season.as_deref().map(|s| s.to_lowercase()).as_deref() {
                Some("spring") => "spring",
                Some("autumn") | Some("fall") => "autumn",
                Some("winter") | Some("winter_holiday") => "winter",
                _ => "summer",
            },
            sun_hour: args.sun_hour,
            dynamic_actors: &dyn_actors,
        };
        if let Err(e) = renderer.render_scene_to_png(&scene, &init_assets, &opts, snap_path) {
            eprintln!("Snapshot render failed: {e}");
            std::process::exit(1);
        }
        println!(
            "{}",
            serde_json::json!({
                "ok": true,
                "snapshot": snap_path,
                "rooms": scene.rooms.len(),
                "equipment": scene.equipment.len(),
                "connections": scene.connections.len(),
                "camera": { "yaw": args.yaw, "pitch": args.pitch, "zoom": args.zoom, "solid_walls": args.solid_walls }
            })
        );
        return;
    }

    let web_dist = args.web_dist.unwrap_or(def_web);
    let server_target = Arc::new(Mutex::new(ServerTarget::new(
        init_db.clone(),
        init_assets.clone(),
    )));

    let embedded_server_active = !args.no_server;
    let mut _bonjour_child = None;
    if embedded_server_active {
        let srv_target = server_target.clone();
        let srv_web = if web_dist.is_dir() {
            Some(web_dist.clone())
        } else {
            None
        };
        let port = args.port;
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build();
            if let Ok(rt) = rt {
                let _ = rt.block_on(run_server_with_target(srv_target, srv_web, port));
            }
        });

        // Advertise Bonjour `_sentinel-capture._tcp` so iPhone Sentinel Capture auto-discovers this Mac!
        _bonjour_child = Command::new("/usr/bin/dns-sd")
            .args([
                "-R",
                "Sentinel Studio",
                "_sentinel-capture._tcp",
                "local",
                &args.port.to_string(),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok();
    }

    let cfg = StudioConfig {
        active_project,
        house_root,
        demo_root,
        db_path: init_db,
        assets_dir: init_assets,
        export_out: init_export,
        web_dist_dir: web_dist,
        server_port: args.port,
        embedded_server_active,
        server_target,
    };

    let initial_ws = match args.tab.as_deref() {
        Some("systems") => StudioWorkspace::SystemsGraph,
        Some("vision") => StudioWorkspace::AiVision,
        Some("align") | Some("blueprints") => StudioWorkspace::AlignMaps,
        Some("capture") => StudioWorkspace::PackagesLan,
        Some("export") | Some("settings") => StudioWorkspace::ExportPreview,
        _ => StudioWorkspace::SpatialRig,
    };

    gpui_platform::application().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1480.0), px(900.0)), cx);
        let cfg_clone = cfg.clone();
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: None,
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(14.0), px(15.0))),
                }),
                ..Default::default()
            },
            move |_window, cx| {
                cx.new(|cx| {
                    let fh = cx.focus_handle();
                    let mut v = SentinelStudioView::new(cfg_clone, fh);
                    v.workspace = initial_ws;
                    v.start_pipeline_watcher(cx);
                    v
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
