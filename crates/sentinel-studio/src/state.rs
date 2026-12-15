use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use diesel::prelude::*;
use gpui::{Bounds, Context, FocusHandle, KeyDownEvent, KeyUpEvent, Pixels, Point, RenderImage, ScrollHandle, Window};
use image::Frame;
use serde::{Deserialize, Serialize};
use smallvec::smallvec;

use sentinel_twin::asset_library::{
    delete_library_asset, import_model_file_into_library, list_library_assets,
    place_library_asset_in_scene, LibraryAssetItem,
};
use sentinel_twin::db::{
    add_asset_part, add_maintenance_record, approve_detection_and_mint_model,
    crop_equipment_glb_from_obj, delete_equipment_asset, detect_local_lan_ip, import_room_glb_file,
    init_real_house_workspace, list_detections, load_asset_service_page, load_twin_scene,
    mint_manual_equipment, now_utc, open_and_migrate, regenerate_asset_glb_via_blender,
    reject_detection, scan_local_scpkg_bundles, sha256_hex, swap_equipment_glb_file, update_asset,
    verify_scpkg_checksums, ApproveDetectionInput, LocalScpkgSummary, NewMaintenanceInput,
    NewPartInput, UpdateAssetInput,
};
use sentinel_twin::demo::seed_synthetic_calibration_workbench;
use sentinel_twin::export::{
    export_stwin_bundle, pull_sentinel_core_edits, push_stwin_bundle_with_progress,
    test_sentinel_connection, SentinelConnectionCheck, SentinelPullReport, StwinReleaseManifest,
};
use sentinel_twin::glb_builder::{generate_procedural_equipment_glb, EquipmentGlbMetadata};
use sentinel_twin::graph::{
    create_orthogonal_system_route, simulate_power_outage, trace_shutoff_valve_blast_radius,
    CreateSystemRouteInput, OutageSimulationReport, ValveBlastRadiusReport,
};
use sentinel_twin::houses::{
    create_new_house, delete_custom_house, ensure_house_initialized, load_house_registry,
    save_house_registry, update_house_coordinates, HouseProfile, HouseRegistryFile,
};
use sentinel_twin::lot_context::fetch_and_build_lot_context;
use sentinel_twin::models::{AssetServicePageResponse, EquipmentDetection, TwinSceneResponse};
use sentinel_twin::panel_ocr::{extract_panel_directory_from_photo, mint_breaker_nodes_for_panel};
use sentinel_twin::registration::{
    fit_blueprint_sim2, fit_session_se3_kabsch, BlueprintSim2Result, SessionSe3Result,
};
use sentinel_twin::schema::equipment_3d_models;
use sentinel_twin::server::{spawn_background_ingest_job, PipelineRuntimeState, ServerTarget};
use sentinel_twin::shell_builder::{
    ai_trace_blueprint_image, build_house_shell_from_spec, ParametricHouseSpec, ParametricOpening,
    ParametricWall, TracedBlueprintOpening, TracedBlueprintWall,
};
use sentinel_twin::theme::{
    load_persisted_theme, save_persisted_theme, theme_by_id, ThemePalette, THEMES,
};
use sentinel_twin::vision::VisionConfig;

use crate::pbr_renderer::MetalPbrRenderer;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ActiveProject {
    MyHouse,
    CalibrationDemo,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BlueprintToolMode {
    Pins,
    DrawWall,
    AddDoor,
    AddWindow,
    GardenBed,
}

impl BlueprintToolMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pins => "Scale Pins",
            Self::DrawWall => "Draw Wall",
            Self::AddDoor => "+ Door",
            Self::AddWindow => "+ Window",
            Self::GardenBed => "+ Garden Bed",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TracedGardenBed {
    pub id: String,
    pub label: String,
    pub points_norm: Vec<[f64; 2]>,
    pub plant_notes: String,
}

#[derive(Clone, Debug)]
pub struct GpsTrackOverlay {
    pub package_id: String,
    pub points_bldg: Vec<[f32; 3]>,
}

#[derive(Clone, Debug)]
pub struct GpsPinOverlay {
    pub package_id: String,
    pub label: String,
    pub layer: String,
    pub notes: Option<String>,
    pub pos_bldg: [f32; 3],
    pub lat: f64,
    pub lon: f64,
    pub photo_path: Option<PathBuf>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EventKeyframeSpec {
    pub t_s: f32,
    pub pos_bldg_z_up: [f32; 3],
    #[serde(default)]
    pub yaw_deg: f32,
    #[serde(default)]
    pub pitch_deg: f32,
    #[serde(default)]
    pub roll_deg: f32,
    #[serde(default)]
    pub action: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EventActorSpec {
    pub actor_id: String,
    pub label: String,
    #[serde(default)]
    pub catalog_id: String,
    pub glb_relative_path: String,
    #[serde(default = "default_one_f32")]
    pub scale: f32,
    #[serde(default)]
    pub trail_color_hex: Option<String>,
    #[serde(default)]
    pub keyframes: Vec<EventKeyframeSpec>,
}

fn default_one_f32() -> f32 {
    1.0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EventCameraPreset {
    pub target_bldg_z_up: [f32; 3],
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub dist_m: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SeasonalEventSpec {
    pub event_id: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub season: String,
    #[serde(default)]
    pub duration_s: f32,
    #[serde(default)]
    pub night_recommended: bool,
    #[serde(default)]
    pub camera_preset: Option<EventCameraPreset>,
    #[serde(default)]
    pub actors: Vec<EventActorSpec>,
}

impl ActiveProject {
    pub fn label(self) -> &'static str {
        match self {
            Self::MyHouse => "My House",
            Self::CalibrationDemo => "Demo",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StudioWorkspace {
    SpatialRig,
    SystemsGraph,
    AiVision,
    AlignMaps,
    PackagesLan,
    ExportPreview,
}

impl StudioWorkspace {
    pub const ALL: [StudioWorkspace; 6] = [
        StudioWorkspace::SpatialRig,
        StudioWorkspace::SystemsGraph,
        StudioWorkspace::AiVision,
        StudioWorkspace::AlignMaps,
        StudioWorkspace::PackagesLan,
        StudioWorkspace::ExportPreview,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::SpatialRig => "3D",
            Self::SystemsGraph => "Systems",
            Self::AiVision => "Vision",
            Self::AlignMaps => "Plans",
            Self::PackagesLan => "Capture",
            Self::ExportPreview => "Settings",
        }
    }
}

#[derive(Clone, Debug)]
pub enum CommandAction {
    SwitchWorkspace(StudioWorkspace),
    SelectAsset(String),
    ToggleProject,
    ToggleSolidWalls,
    ToggleMoveTool,
    ToggleLeftSidebar,
    ToggleRightSidebar,
    ToggleBothSidebars,
    UndoAction,
    RedoAction,
    ToggleOutageOverlay,
    ImportRoomGlb,
    ImportBlueprintPdf,
    ImportScpkgFolder,
    ScanBreakerPanel,
    BuildStwin,
    TestSentinelConnection,
    OpenWebglPreview,
    CopyMcpConfig,
    ReloadScene,
    SetTheme(&'static str),
    ShowShortcutsModal,
    SwitchHouse(String),
    ToggleHousesPopover,
    PrintAprilTags,
}

#[derive(Clone, Debug)]
pub struct CommandPaletteItem {
    pub label: String,
    pub group: &'static str,
    pub shortcut: &'static str,
    pub action: CommandAction,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViewportProjection {
    Pbr3D,
    Iso3D,
    Plan2D,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViewportTool {
    Orbit,
    Pan,
    Move,
    DropTree,
}

#[derive(Clone, Debug)]
pub struct AssetPoseSnapshot {
    pub asset_id: String,
    pub model_id: String,
    pub name: String,
    pub manufacturer: Option<String>,
    pub model_number: Option<String>,
    pub serial_number: Option<String>,
    pub install_date: Option<String>,
    pub warranty_expires: Option<String>,
    pub center_x: f64,
    pub center_y: f64,
    pub center_z: f64,
    pub size_x: f64,
    pub size_y: f64,
    pub size_z: f64,
    pub yaw_deg: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InspectorTab {
    Overview,
    Rig3D,
    Service,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SeasonalFilterMode {
    All,
    Spring,
    Summer,
    Autumn,
    Winter,
    Off,
}

impl SeasonalFilterMode {
    pub const ALL: [SeasonalFilterMode; 6] = [
        SeasonalFilterMode::All,
        SeasonalFilterMode::Spring,
        SeasonalFilterMode::Summer,
        SeasonalFilterMode::Autumn,
        SeasonalFilterMode::Winter,
        SeasonalFilterMode::Off,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Spring => "Spring",
            Self::Summer => "Summer",
            Self::Autumn => "Autumn",
            Self::Winter => "Winter",
            Self::Off => "Off",
        }
    }

    pub fn foliage_season_key(self) -> &'static str {
        match self {
            Self::Spring => "spring",
            Self::Autumn => "autumn",
            Self::Winter => "winter",
            Self::All | Self::Summer | Self::Off => "summer",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Spring,
            Self::Spring => Self::Summer,
            Self::Summer => Self::Autumn,
            Self::Autumn => Self::Winter,
            Self::Winter => Self::Off,
            Self::Off => Self::All,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct BlenderMintJobState {
    pub active: bool,
    pub target_asset_id: Option<String>,
    pub summary: String,
    pub ok: Option<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ActiveTextField {
    AssetName,
    AssetManufacturer,
    AssetModel,
    AssetSerial,
    AssetInstallDate,
    AssetWarranty,
    NewPartName,
    NewPartNumber,
    NewMaintSummary,
    NewMaintCost,
    GeminiApiKey,
    OllamaUrl,
    SentinelCoreUrl,
    SentinelApiToken,
    BlueprintPinX(usize),
    BlueprintPinY(usize),
    OutlinerSearch,
    BlenderPrompt,
    NewHouseName,
    NewHouseAddress,
}

#[derive(Clone, Debug)]
pub struct BlueprintControlPoint {
    pub label: String,
    /// Normalized position `[0..1, 0..1]` on the blueprint canvas (mapped to `1000×750` px space)
    pub norm_x: f64,
    pub norm_y: f64,
    /// Real-world canonical building meters `(X, Y)`
    pub world_x_m: f64,
    pub world_y_m: f64,
}

#[derive(Clone, Debug, Default)]
pub struct PushProgressState {
    pub active: bool,
    pub completed: usize,
    pub total: usize,
    pub current_file: String,
    pub ok: Option<bool>,
    pub summary: String,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct PersistedUserSettings {
    #[serde(default)]
    gemini_api_key: String,
    #[serde(default)]
    ollama_url: String,
    #[serde(default)]
    sentinel_core_url: String,
    #[serde(default)]
    sentinel_api_token: String,
    #[serde(default = "default_true")]
    auto_ingest_on_upload: bool,
    #[serde(default)]
    auto_approve_high_conf: bool,
    #[serde(default)]
    auto_push_on_export: bool,
}

impl Default for PersistedUserSettings {
    fn default() -> Self {
        Self {
            gemini_api_key: String::new(),
            ollama_url: String::new(),
            sentinel_core_url: String::new(),
            sentinel_api_token: String::new(),
            auto_ingest_on_upload: true,
            auto_approve_high_conf: false,
            auto_push_on_export: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ViewportHitTarget {
    pub asset_id: String,
    pub is_pending_ai: bool,
    pub screen_bounds: Bounds<Pixels>,
    pub depth: f32,
}

#[derive(Clone, Debug)]
pub struct CameraViewpoint {
    pub id: &'static str,
    pub label: &'static str,
    /// Floor to isolate when activating this camera (`None` = All / Exterior hero view)
    pub floor_id: Option<&'static str>,
    /// Building Z-up meters `(x, y, z)` for both the 3D clickable hotspot pin and orbit pivot
    pub anchor_bldg: [f32; 3],
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub dist_m: f32,
}

#[derive(Clone, Debug)]
pub struct CameraHotspotHit {
    pub viewpoint: CameraViewpoint,
    pub screen_bounds: Bounds<Pixels>,
}

#[derive(Clone, Debug)]
pub struct StudioConfig {
    pub active_project: ActiveProject,
    pub house_root: PathBuf,
    pub demo_root: PathBuf,
    pub db_path: PathBuf,
    pub assets_dir: PathBuf,
    pub export_out: PathBuf,
    pub web_dist_dir: PathBuf,
    pub server_port: u16,
    pub embedded_server_active: bool,
    pub server_target: Arc<Mutex<ServerTarget>>,
}

pub const QUICK_ADD_EQUIPMENT: [(&str, &str); 18] = [
    ("light_fixture", "Philips Hue / Smart Light"),
    ("seasonal_light", "Seasonal String Lights"),
    ("seasonal_decor", "Seasonal Decor"),
    ("landscape_tree", "Landscape Tree"),
    ("doorbell_camera", "Smart Doorbell Camera"),
    ("security_camera", "Security Camera"),
    ("electrical_panel", "Main Electrical Panel"),
    ("subpanel", "Subpanel"),
    ("water_heater", "Water Heater"),
    ("shutoff_valve", "Main Shutoff Valve"),
    ("hvac_air_handler", "HVAC Air Handler"),
    ("hvac_condenser", "Heat Pump / AC Condenser"),
    ("network_rack", "Network / Sentinel Rack"),
    ("sump_pump", "Sump Pump"),
    ("transfer_switch", "Generator Transfer Switch"),
    ("septic_tank", "Septic / Aerobic Unit"),
    ("water_well", "Drilled Water Well"),
    ("generator", "Standby Generator"),
];

pub const ROUTE_DOMAINS: [&str; 5] = ["electrical", "plumbing", "networking", "hvac", "environmental"];
pub const ROUTE_EDGE_TYPES: [&str; 6] = [
    "powers",
    "supplies_water",
    "uplinks_to",
    "monitors",
    "drains_to",
    "septic_discharge",
];

pub struct SentinelStudioView {
    pub cfg: StudioConfig,
    pub focus_handle: FocusHandle,
    pub workspace: StudioWorkspace,
    pub show_theme_drawer: bool,
    pub show_houses_popover: bool,
    pub show_add_asset_drawer: bool,
    pub show_command_palette: bool,
    pub show_shortcuts_modal: bool,
    pub house_registry: HouseRegistryFile,
    pub new_house_name: String,
    pub new_house_address: String,
    pub new_house_stories: u8,
    pub cmd_query: String,
    pub cmd_selected_idx: usize,
    pub cmd_scroll_handle: ScrollHandle,
    pub pending_chord: Option<(char, std::time::Instant)>,
    pub chord_seq: u64,
    pub theme: &'static ThemePalette,

    // Inline native keyboard text editing state
    pub active_field: Option<ActiveTextField>,
    pub field_draft: String,

    // Inline Service Page draft forms
    pub new_part_name: String,
    pub new_part_number: String,
    pub new_maint_summary: String,
    pub new_maint_cost: String,

    // Persisted user settings (editable live in Studio!)
    pub gemini_api_key: String,
    pub ollama_url: String,
    pub sentinel_core_url: String,
    pub sentinel_api_token: String,

    // Canonical Diesel state
    pub scene: TwinSceneResponse,
    pub detections: Vec<EquipmentDetection>,
    pub selected_asset_id: Option<String>,
    pub service_page: Option<AssetServicePageResponse>,

    // Outliner Floor -> Room hierarchy state
    pub active_floor_id: Option<String>,
    pub collapsed_floors: HashSet<String>,
    pub hidden_rooms: HashSet<String>,
    pub collapsed_rooms: HashSet<String>,

    // Native Metal 3D/2D Viewport Camera, Move Tool & Layers
    pub viewport_mode: ViewportProjection,
    pub viewport_tool: ViewportTool,
    pub cam_yaw_deg: f32,
    pub cam_pitch_deg: f32,
    pub cam_zoom: f32,
    pub cam_pan_x: f32,
    pub cam_pan_y: f32,
    pub cam_target_world: Option<[f32; 3]>,
    pub cam_dist_override: Option<f32>,
    pub active_viewpoint_id: Option<String>,
    pub is_dragging_orbit: bool,
    pub is_dragging_pan: bool,
    pub is_dragging_asset: bool,
    pub is_space_held: bool,
    pub drag_moved_px: f32,
    pub last_drag_pos: Option<Point<Pixels>>,
    pub pending_drag_snapshot: Option<AssetPoseSnapshot>,
    pub undo_stack: Vec<AssetPoseSnapshot>,
    pub redo_stack: Vec<AssetPoseSnapshot>,
    pub hit_targets: Rc<RefCell<Vec<ViewportHitTarget>>>,
    pub camera_hit_targets: Rc<RefCell<Vec<CameraHotspotHit>>>,
    pub last_viewport_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    pub pbr_renderer: Rc<RefCell<Option<MetalPbrRenderer>>>,
    pub last_pbr_image: Rc<RefCell<Option<Arc<RenderImage>>>>,

    pub domain_filter: Option<String>,
    pub outliner_search: String,
    pub night_mode: bool,
    pub seasonal_mode: SeasonalFilterMode,
    pub show_connections_layer: bool,
    pub hidden_run_domains: HashSet<String>,
    pub show_ai_pending_layer: bool,
    pub show_outage_overlay: bool,
    pub show_walls_layer: bool,
    pub show_labels_layer: bool,
    pub show_cameras_layer: bool,
    pub show_left_sidebar: bool,
    pub show_right_sidebar: bool,

    // Inspector & Blender Asset Studio state
    pub inspector_tab: InspectorTab,
    pub rig_step_m: f64,
    pub blender_prompt: String,
    pub blender_mint_state: Arc<Mutex<BlenderMintJobState>>,

    // Automatic AI Pipeline & Vision Photo Thumbnail Cache
    pub auto_ingest_on_upload: bool,
    pub auto_approve_high_conf: bool,
    pub auto_push_on_export: bool,
    pub last_seen_pipeline_rev: u64,
    pub detection_thumbs: RefCell<HashMap<String, Option<Arc<RenderImage>>>>,

    // Systems & Graph workspace state
    pub outage_backup_active: bool,
    pub outage_report: Option<OutageSimulationReport>,
    pub selected_valve_id: String,
    pub valve_report: Option<ValveBlastRadiusReport>,
    pub route_src_idx: usize,
    pub route_dst_idx: usize,
    pub route_domain_idx: usize,
    pub route_edge_type_idx: usize,

    // AI & Vision workspace state
    pub vision_backend: String,

    // Interactive Blueprint PDF & Spatial Registration state
    pub sim2_result: Option<BlueprintSim2Result>,
    pub se3_result: Option<SessionSe3Result>,
    pub blueprint_pdfs: Vec<PathBuf>,
    pub active_blueprint_idx: usize,
    pub blueprint_pages: Vec<PathBuf>,
    pub active_blueprint_page: usize,
    pub blueprint_preview_image: Option<Arc<RenderImage>>,
    pub blueprint_canvas_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    pub blueprint_pins: Vec<BlueprintControlPoint>,
    pub blueprint_tool_mode: BlueprintToolMode,
    pub traced_walls: Vec<TracedBlueprintWall>,
    pub trace_wall_start: Option<[f64; 2]>,
    pub blueprint_ai_busy: bool,
    pub lot_context_busy: bool,

    // Packages & LAN + Reusable Scanned Object Asset Library state
    pub lan_ip: String,
    pub local_packages: Vec<LocalScpkgSummary>,
    pub library_assets: Vec<LibraryAssetItem>,
    pub library_thumbs: RefCell<HashMap<String, Option<Arc<RenderImage>>>>,
    pub last_pkg_verify: Option<String>,

    // Export & Preview workspace state
    pub last_export: Option<StwinReleaseManifest>,
    pub sentinel_conn_check: Option<SentinelConnectionCheck>,
    pub sentinel_push_state: Arc<Mutex<PushProgressState>>,
    pub sentinel_pull_report: Option<SentinelPullReport>,

    // Outdoor GPS Overlays, Direct Tree Planting, Wi-Fi Heatmap, Solar Shade & Santa/Seasonal Events
    pub show_gps_overlay: bool,
    pub gps_tracks: Vec<GpsTrackOverlay>,
    pub gps_pins: Vec<GpsPinOverlay>,
    pub selected_gps_pin_idx: Option<usize>,
    pub drop_tree_species: String,
    pub drop_tree_sapling: bool,
    pub show_wifi_heatmap: bool,
    pub wifi_band_ghz: f32,
    pub sun_sim_enabled: bool,
    pub sun_hour: f32,
    pub available_events: Vec<SeasonalEventSpec>,
    pub active_event_id: Option<String>,
    pub event_playing: bool,
    pub event_time_s: f32,
    pub event_clip_busy: bool,
    pub last_clip_path: Option<String>,

    // Scanned Plans Inbox & Garden Bed Tracer
    pub scanned_plan_files: Vec<PathBuf>,
    pub traced_garden_beds: Vec<TracedGardenBed>,
    pub draft_garden_bed_pts: Vec<[f64; 2]>,

    pub status_line: String,
}

impl SentinelStudioView {
    pub fn new(cfg: StudioConfig, focus_handle: FocusHandle) -> Self {
        if cfg.active_project == ActiveProject::CalibrationDemo && !cfg.db_path.is_file() {
            let _ = seed_synthetic_calibration_workbench(&cfg.assets_dir);
        } else if cfg.active_project == ActiveProject::MyHouse {
            let _ = init_real_house_workspace(&cfg.house_root);
        }

        let lan_ip = detect_local_lan_ip();
        let saved = load_user_settings();
        let gemini_api_key = if !saved.gemini_api_key.is_empty() {
            saved.gemini_api_key
        } else {
            std::env::var("GEMINI_API_KEY").unwrap_or_default()
        };
        let ollama_url = if !saved.ollama_url.is_empty() {
            saved.ollama_url
        } else {
            std::env::var("OLLAMA_URL").unwrap_or_else(|_| "http://127.0.0.1:11434".to_string())
        };
        let sentinel_core_url = if !saved.sentinel_core_url.is_empty() {
            saved.sentinel_core_url
        } else {
            std::env::var("SENTINEL_CORE_URL").unwrap_or_else(|_| "https://sentinel.local".to_string())
        };
        let sentinel_api_token = if !saved.sentinel_api_token.is_empty() {
            saved.sentinel_api_token
        } else {
            std::env::var("SENTINEL_API_TOKEN").unwrap_or_default()
        };

        let default_pins = vec![
            BlueprintControlPoint { label: "P1".into(), norm_x: 0.16, norm_y: 0.80, world_x_m: 0.00, world_y_m: 0.00 },
            BlueprintControlPoint { label: "P2".into(), norm_x: 0.84, norm_y: 0.80, world_x_m: 4.20, world_y_m: 0.00 },
            BlueprintControlPoint { label: "P3".into(), norm_x: 0.84, norm_y: 0.20, world_x_m: 4.20, world_y_m: 3.40 },
            BlueprintControlPoint { label: "P4".into(), norm_x: 0.16, norm_y: 0.20, world_x_m: 0.00, world_y_m: 3.40 },
        ];

        let has_gemini = !gemini_api_key.trim().is_empty();
        let house_registry = load_house_registry(&cfg.house_root, &cfg.demo_root);
        let mut view = Self {
            cfg,
            focus_handle,
            workspace: StudioWorkspace::SpatialRig,
            show_theme_drawer: false,
            show_houses_popover: false,
            show_add_asset_drawer: false,
            show_command_palette: false,
            show_shortcuts_modal: false,
            house_registry,
            new_house_name: String::new(),
            new_house_address: String::new(),
            new_house_stories: 2,
            cmd_query: String::new(),
            cmd_selected_idx: 0,
            cmd_scroll_handle: ScrollHandle::new(),
            pending_chord: None,
            chord_seq: 0,
            theme: load_persisted_theme(),
            active_field: None,
            field_draft: String::new(),
            new_part_name: String::new(),
            new_part_number: String::new(),
            new_maint_summary: String::new(),
            new_maint_cost: String::new(),
            gemini_api_key,
            ollama_url,
            sentinel_core_url,
            sentinel_api_token,
            scene: TwinSceneResponse {
                floors: Vec::new(),
                rooms: Vec::new(),
                room_shells: Vec::new(),
                equipment: Vec::new(),
                connections: Vec::new(),
                pending_detections_count: 0,
            },
            detections: Vec::new(),
            selected_asset_id: None,
            service_page: None,
            active_floor_id: None,
            collapsed_floors: HashSet::new(),
            hidden_rooms: HashSet::new(),
            collapsed_rooms: HashSet::new(),
            viewport_mode: ViewportProjection::Pbr3D,
            viewport_tool: ViewportTool::Orbit,
            cam_yaw_deg: -24.0,
            cam_pitch_deg: 28.0,
            cam_zoom: 1.05,
            cam_pan_x: 0.0,
            cam_pan_y: 0.0,
            cam_target_world: None,
            cam_dist_override: None,
            active_viewpoint_id: None,
            is_dragging_orbit: false,
            is_dragging_pan: false,
            is_dragging_asset: false,
            is_space_held: false,
            drag_moved_px: 0.0,
            last_drag_pos: None,
            pending_drag_snapshot: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            hit_targets: Rc::new(RefCell::new(Vec::new())),
            camera_hit_targets: Rc::new(RefCell::new(Vec::new())),
            last_viewport_bounds: Rc::new(RefCell::new(None)),
            pbr_renderer: Rc::new(RefCell::new(MetalPbrRenderer::new().ok())),
            last_pbr_image: Rc::new(RefCell::new(None)),
            domain_filter: None,
            outliner_search: String::new(),
            night_mode: false,
            seasonal_mode: SeasonalFilterMode::All,
            show_connections_layer: false,
            hidden_run_domains: HashSet::new(),
            show_ai_pending_layer: true,
            show_outage_overlay: false,
            show_walls_layer: true,
            show_labels_layer: true,
            show_cameras_layer: true,
            show_left_sidebar: true,
            show_right_sidebar: true,
            inspector_tab: InspectorTab::Overview,
            rig_step_m: 0.05,
            blender_prompt: String::new(),
            blender_mint_state: Arc::new(Mutex::new(BlenderMintJobState::default())),
            auto_ingest_on_upload: saved.auto_ingest_on_upload,
            auto_approve_high_conf: saved.auto_approve_high_conf,
            auto_push_on_export: saved.auto_push_on_export,
            last_seen_pipeline_rev: 0,
            detection_thumbs: RefCell::new(HashMap::new()),
            outage_backup_active: true,
            outage_report: None,
            selected_valve_id: "ast_pl_vlv_main".to_string(),
            valve_report: None,
            route_src_idx: 0,
            route_dst_idx: 1,
            route_domain_idx: 0,
            route_edge_type_idx: 0,
            vision_backend: if has_gemini { "gemini".into() } else { "ollama".into() },
            sim2_result: None,
            se3_result: None,
            blueprint_pdfs: Vec::new(),
            active_blueprint_idx: 0,
            blueprint_pages: Vec::new(),
            active_blueprint_page: 0,
            blueprint_preview_image: None,
            blueprint_canvas_bounds: Rc::new(RefCell::new(None)),
            blueprint_pins: default_pins,
            blueprint_tool_mode: BlueprintToolMode::DrawWall,
            traced_walls: Vec::new(),
            trace_wall_start: None,
            blueprint_ai_busy: false,
            lot_context_busy: false,
            lan_ip,
            local_packages: Vec::new(),
            library_assets: Vec::new(),
            library_thumbs: RefCell::new(HashMap::new()),
            last_pkg_verify: None,
            last_export: None,
            sentinel_conn_check: None,
            sentinel_push_state: Arc::new(Mutex::new(PushProgressState::default())),
            sentinel_pull_report: None,
            show_gps_overlay: false,
            gps_tracks: Vec::new(),
            gps_pins: Vec::new(),
            selected_gps_pin_idx: None,
            drop_tree_species: "pitch_pine".to_string(),
            drop_tree_sapling: true,
            show_wifi_heatmap: false,
            wifi_band_ghz: 5.0,
            sun_sim_enabled: false,
            sun_hour: 14.5,
            available_events: Vec::new(),
            active_event_id: None,
            event_playing: false,
            event_time_s: 8.5,
            event_clip_busy: false,
            last_clip_path: None,
            scanned_plan_files: Vec::new(),
            traced_garden_beds: Vec::new(),
            draft_garden_bed_pts: Vec::new(),
            status_line: "Ready".into(),
        };

        view.reload_all();
        view.run_registration_diagnostics();
        if let Some(first) = view.scene.equipment.first().map(|e| e.asset.id.clone()) {
            view.select_asset(first);
        }
        view
    }

    pub fn gemini_key_present(&self) -> bool {
        !self.gemini_api_key.trim().is_empty()
    }

    pub fn build_vision_config(&self, backend_override: Option<&str>) -> VisionConfig {
        let b = backend_override.unwrap_or(&self.vision_backend);
        let mut cfg = VisionConfig::from_env(b, None);
        if b == "gemini" && !self.gemini_api_key.trim().is_empty() {
            cfg.api_key = Some(self.gemini_api_key.trim().to_string());
        }
        if b == "ollama" && !self.ollama_url.trim().is_empty() {
            cfg.endpoint_url = self.ollama_url.trim().to_string();
        }
        cfg
    }

    // ==================== INLINE NATIVE TEXT EDITING ENGINE ====================

    pub fn begin_edit_field(
        &mut self,
        field: ActiveTextField,
        initial: String,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        self.active_field = Some(field);
        self.field_draft = initial;
        window.focus(&self.focus_handle, cx);
    }

    pub fn open_command_palette(&mut self, window: &mut Window, cx: &mut gpui::App) {
        self.show_command_palette = true;
        self.show_theme_drawer = false;
        self.active_field = None;
        self.cmd_query.clear();
        self.cmd_selected_idx = 0;
        window.focus(&self.focus_handle, cx);
    }

    pub fn copy_text_to_macos_clipboard(text: &str) -> bool {
        use std::io::Write;
        if let Ok(mut child) = Command::new("pbcopy")
            .stdin(std::process::Stdio::piped())
            .spawn()
        {
            if let Some(ref mut stdin) = child.stdin {
                let _ = stdin.write_all(text.as_bytes());
            }
            return child.wait().map(|s| s.success()).unwrap_or(false);
        }
        false
    }

    pub fn mcp_config_json_snippet() -> String {
        let bin = std::env::var("HOME")
            .map(|h| format!("{h}/.cargo/bin/sentinel-twin"))
            .unwrap_or_else(|_| "sentinel-twin".to_string());
        serde_json::to_string_pretty(&serde_json::json!({
            "mcpServers": {
                "sentinel-twin": {
                    "command": bin,
                    "args": ["--house", "mcp"]
                }
            }
        }))
        .unwrap_or_default()
    }

    pub fn copy_mcp_config(&mut self) {
        let snippet = Self::mcp_config_json_snippet();
        if Self::copy_text_to_macos_clipboard(&snippet) {
            self.status_line = "Copied MCP config to clipboard".into();
        } else {
            self.status_line = "Clipboard copy failed".into();
        }
    }

    pub fn filtered_command_items(&self) -> Vec<CommandPaletteItem> {
        let mut items = vec![
            CommandPaletteItem { label: "Go to 3D Viewport".into(), group: "Navigate", shortcut: "g h", action: CommandAction::SwitchWorkspace(StudioWorkspace::SpatialRig) },
            CommandPaletteItem { label: "Go to Systems".into(), group: "Navigate", shortcut: "g s", action: CommandAction::SwitchWorkspace(StudioWorkspace::SystemsGraph) },
            CommandPaletteItem { label: "Go to Vision".into(), group: "Navigate", shortcut: "g v", action: CommandAction::SwitchWorkspace(StudioWorkspace::AiVision) },
            CommandPaletteItem { label: "Go to Plans".into(), group: "Navigate", shortcut: "g p", action: CommandAction::SwitchWorkspace(StudioWorkspace::AlignMaps) },
            CommandPaletteItem { label: "Go to Capture".into(), group: "Navigate", shortcut: "g c", action: CommandAction::SwitchWorkspace(StudioWorkspace::PackagesLan) },
            CommandPaletteItem { label: "Go to Settings".into(), group: "Navigate", shortcut: "g ,", action: CommandAction::SwitchWorkspace(StudioWorkspace::ExportPreview) },
            CommandPaletteItem { label: "Show Keyboard Shortcuts".into(), group: "Help", shortcut: "?", action: CommandAction::ShowShortcutsModal },
            CommandPaletteItem { label: "Switch / Create House…".into(), group: "Houses", shortcut: "g n", action: CommandAction::ToggleHousesPopover },
            CommandPaletteItem { label: "Print AprilTags 36h11 (150mm PDF)".into(), group: "Capture", shortcut: "", action: CommandAction::PrintAprilTags },
            CommandPaletteItem { label: format!("Switch Project ({})", match self.cfg.active_project { ActiveProject::MyHouse => "to Demo", ActiveProject::CalibrationDemo => "to My House" }), group: "Actions", shortcut: "", action: CommandAction::ToggleProject },
            CommandPaletteItem { label: if self.show_walls_layer { "Hide Solid Walls (X-Ray)".into() } else { "Show Solid Walls".into() }, group: "Layers", shortcut: "l w", action: CommandAction::ToggleSolidWalls },
            CommandPaletteItem { label: if self.show_left_sidebar { "Collapse Left Sidebar (Rooms)".into() } else { "Show Left Sidebar (Rooms)".into() }, group: "Layout", shortcut: "l b", action: CommandAction::ToggleLeftSidebar },
            CommandPaletteItem { label: if self.show_right_sidebar { "Collapse Right Sidebar (Inspector)".into() } else { "Show Right Sidebar (Inspector)".into() }, group: "Layout", shortcut: "l i", action: CommandAction::ToggleRightSidebar },
            CommandPaletteItem { label: if self.show_left_sidebar || self.show_right_sidebar { "Hide Both Sidebars (Full-Screen 3D)".into() } else { "Show Both Sidebars".into() }, group: "Layout", shortcut: "l f", action: CommandAction::ToggleBothSidebars },
            CommandPaletteItem { label: if self.viewport_tool == ViewportTool::Move { "Switch to Orbit Tool".into() } else { "Switch to Move Tool".into() }, group: "Viewport", shortcut: "v m", action: CommandAction::ToggleMoveTool },
            CommandPaletteItem { label: "Undo Last Edit / Move".into(), group: "Edit", shortcut: "⌘Z", action: CommandAction::UndoAction },
            CommandPaletteItem { label: "Redo Last Edit / Move".into(), group: "Edit", shortcut: "⇧⌘Z", action: CommandAction::RedoAction },
            CommandPaletteItem { label: "Toggle Outage Overlay".into(), group: "Layers", shortcut: "l o", action: CommandAction::ToggleOutageOverlay },
            CommandPaletteItem { label: "Import Blender Room .glb…".into(), group: "Import", shortcut: "", action: CommandAction::ImportRoomGlb },
            CommandPaletteItem { label: "Import iPhone .scpkg Folder…".into(), group: "Import", shortcut: "", action: CommandAction::ImportScpkgFolder },
            CommandPaletteItem { label: "Import Blueprint PDF…".into(), group: "Import", shortcut: "", action: CommandAction::ImportBlueprintPdf },
            CommandPaletteItem { label: "Scan Breaker Panel Photo…".into(), group: "Vision", shortcut: "", action: CommandAction::ScanBreakerPanel },
            CommandPaletteItem { label: "Build .stwin Bundle".into(), group: "Publish", shortcut: "", action: CommandAction::BuildStwin },
            CommandPaletteItem { label: "Test Sentinel Core Connection".into(), group: "Publish", shortcut: "", action: CommandAction::TestSentinelConnection },
            CommandPaletteItem { label: "Open Three.js WebGL Preview".into(), group: "Publish", shortcut: "", action: CommandAction::OpenWebglPreview },
            CommandPaletteItem { label: "Copy MCP Server Config (JSON)".into(), group: "Developer", shortcut: "", action: CommandAction::CopyMcpConfig },
            CommandPaletteItem { label: "Reload Scene & Database".into(), group: "Actions", shortcut: "t s", action: CommandAction::ReloadScene },
        ];

        for eq in &self.scene.equipment {
            items.push(CommandPaletteItem {
                label: eq.asset.name.clone(),
                group: "Equipment",
                shortcut: "",
                action: CommandAction::SelectAsset(eq.asset.id.clone()),
            });
        }
        for h in &self.house_registry.houses {
            items.push(CommandPaletteItem {
                label: format!("House: {}", h.name),
                group: "Houses",
                shortcut: "",
                action: CommandAction::SwitchHouse(h.id.clone()),
            });
        }
        for pal in THEMES {
            items.push(CommandPaletteItem {
                label: format!("Theme: {}", pal.name),
                group: "Appearance",
                shortcut: "",
                action: CommandAction::SetTheme(pal.id),
            });
        }

        let q = self.cmd_query.trim().to_lowercase();
        if q.is_empty() {
            items.truncate(48);
            return items;
        }
        items
            .into_iter()
            .filter(|it| {
                it.label.to_lowercase().contains(&q)
                    || it.group.to_lowercase().contains(&q)
                    || it.shortcut.to_lowercase().contains(&q)
            })
            .take(60)
            .collect()
    }

    pub fn execute_command_action(&mut self, action: CommandAction, cx: &mut Context<Self>) {
        self.show_command_palette = false;
        self.cmd_query.clear();
        self.cmd_selected_idx = 0;
        match action {
            CommandAction::SwitchWorkspace(ws) => self.workspace = ws,
            CommandAction::SelectAsset(id) => {
                self.select_asset(id);
                self.workspace = StudioWorkspace::SpatialRig;
            }
            CommandAction::ToggleProject => {
                let next = match self.cfg.active_project {
                    ActiveProject::MyHouse => ActiveProject::CalibrationDemo,
                    ActiveProject::CalibrationDemo => ActiveProject::MyHouse,
                };
                self.switch_project(next);
            }
            CommandAction::ToggleSolidWalls => self.show_walls_layer = !self.show_walls_layer,
            CommandAction::ToggleLeftSidebar => {
                self.show_left_sidebar = !self.show_left_sidebar;
                self.status_line = if self.show_left_sidebar { "Left sidebar shown".into() } else { "Left sidebar collapsed (⌘B)".into() };
            }
            CommandAction::ToggleRightSidebar => {
                self.show_right_sidebar = !self.show_right_sidebar;
                self.status_line = if self.show_right_sidebar { "Right inspector shown".into() } else { "Right inspector collapsed (⇧⌘B)".into() };
            }
            CommandAction::ToggleBothSidebars => {
                let any_open = self.show_left_sidebar || self.show_right_sidebar;
                self.show_left_sidebar = !any_open;
                self.show_right_sidebar = !any_open;
                self.status_line = if any_open { "Full-screen 3D viewport (⌘\\ to restore sidebars)".into() } else { "Sidebars restored".into() };
            }
            CommandAction::ToggleMoveTool => {
                self.viewport_tool = match self.viewport_tool {
                    ViewportTool::Orbit | ViewportTool::Pan | ViewportTool::DropTree => ViewportTool::Move,
                    ViewportTool::Move => ViewportTool::Orbit,
                };
            }
            CommandAction::UndoAction => {
                self.undo_last_action();
            }
            CommandAction::RedoAction => {
                self.redo_last_action();
            }
            CommandAction::ToggleOutageOverlay => self.show_outage_overlay = !self.show_outage_overlay,
            CommandAction::ImportRoomGlb => self.import_room_glb_via_dialog(cx),
            CommandAction::ImportBlueprintPdf => {
                self.workspace = StudioWorkspace::AlignMaps;
                self.import_blueprint_pdf_via_dialog(cx);
            }
            CommandAction::ImportScpkgFolder => {
                self.workspace = StudioWorkspace::PackagesLan;
                self.import_scpkg_folder_via_dialog(cx);
            }
            CommandAction::ScanBreakerPanel => {
                self.workspace = StudioWorkspace::AiVision;
                self.ocr_breaker_panel_via_dialog(cx);
            }
            CommandAction::BuildStwin => self.run_stwin_export(),
            CommandAction::TestSentinelConnection => {
                self.workspace = StudioWorkspace::ExportPreview;
                self.test_sentinel_connection_now();
            }
            CommandAction::OpenWebglPreview => self.open_threejs_preview(),
            CommandAction::CopyMcpConfig => self.copy_mcp_config(),
            CommandAction::ReloadScene => {
                self.reload_all();
                self.status_line = "Synced".into();
            }
            CommandAction::SetTheme(tid) => self.set_theme(tid),
            CommandAction::ShowShortcutsModal => {
                self.show_shortcuts_modal = true;
            }
            CommandAction::SwitchHouse(hid) => {
                self.switch_to_house(&hid);
            }
            CommandAction::ToggleHousesPopover => {
                self.show_houses_popover = !self.show_houses_popover;
                self.show_theme_drawer = false;
            }
            CommandAction::PrintAprilTags => {
                self.open_printable_apriltags_pdf();
            }
        }
    }

    /// Returns the currently waiting Vim/Linear chord prefix if within the 1.2s wait window.
    pub fn active_chord(&self) -> Option<char> {
        let (ch, at) = self.pending_chord?;
        if at.elapsed() <= std::time::Duration::from_millis(1200) {
            Some(ch)
        } else {
            None
        }
    }

    fn execute_chord(&mut self, prefix: char, second: char) -> bool {
        match (prefix, second) {
            // g — Go To workspace
            ('g', 'h') | ('g', '1') => { self.workspace = StudioWorkspace::SpatialRig; self.status_line = "3D Viewport (g h)".into(); true }
            ('g', 's') | ('g', '2') => { self.workspace = StudioWorkspace::SystemsGraph; self.status_line = "Systems (g s)".into(); true }
            ('g', 'v') | ('g', '3') => { self.workspace = StudioWorkspace::AiVision; self.status_line = "Vision (g v)".into(); true }
            ('g', 'p') | ('g', '4') => { self.workspace = StudioWorkspace::AlignMaps; self.status_line = "Plans (g p)".into(); true }
            ('g', 'c') | ('g', '5') => { self.workspace = StudioWorkspace::PackagesLan; self.status_line = "Capture (g c)".into(); true }
            ('g', ',') | ('g', '6') => { self.workspace = StudioWorkspace::ExportPreview; self.status_line = "Settings (g ,)".into(); true }
            ('g', 'n') => { self.show_houses_popover = !self.show_houses_popover; self.show_theme_drawer = false; true }

            // v — Viewport projection, tools & atmosphere
            ('v', '3') => { self.set_camera_preset(ViewportProjection::Pbr3D, -36.0, 28.0); self.workspace = StudioWorkspace::SpatialRig; self.status_line = "3D PBR View (v 3)".into(); true }
            ('v', 'i') => { self.set_camera_preset(ViewportProjection::Iso3D, -36.0, 30.0); self.workspace = StudioWorkspace::SpatialRig; self.status_line = "Isometric View (v i)".into(); true }
            ('v', '2') => { self.set_camera_preset(ViewportProjection::Plan2D, 0.0, 90.0); self.workspace = StudioWorkspace::SpatialRig; self.status_line = "2D Plan View (v 2)".into(); true }
            ('v', 'o') => { self.viewport_tool = ViewportTool::Orbit; self.status_line = "Orbit Tool (v o)".into(); true }
            ('v', 'p') => { self.viewport_tool = ViewportTool::Pan; self.status_line = "Pan Tool (v p)".into(); true }
            ('v', 'm') => { self.viewport_tool = ViewportTool::Move; self.status_line = "Move Tool (v m)".into(); true }
            ('v', 'n') => { self.night_mode = !self.night_mode; self.status_line = if self.night_mode { "Night mode ON (v n)".into() } else { "Day mode ON (v n)".into() }; true }
            ('v', 'd') => { self.seasonal_mode = self.seasonal_mode.next(); self.status_line = format!("Seasonal decor → {} (v d)", self.seasonal_mode.label()); true }
            ('v', 'r') => { self.set_camera_preset(self.viewport_mode, if self.viewport_mode == ViewportProjection::Plan2D { 0.0 } else { -36.0 }, match self.viewport_mode { ViewportProjection::Pbr3D => 28.0, ViewportProjection::Iso3D => 30.0, ViewportProjection::Plan2D => 90.0 }); self.status_line = "Camera reset (v r)".into(); true }

            // l — Layers & Sidebars
            ('l', 'w') => { self.show_walls_layer = !self.show_walls_layer; self.status_line = if self.show_walls_layer { "Walls shown (l w)".into() } else { "Walls hidden — X-Ray (l w)".into() }; true }
            ('l', 'm') => { self.show_connections_layer = !self.show_connections_layer; self.status_line = if self.show_connections_layer { "MEP runs shown (l m)".into() } else { "MEP runs hidden (l m)".into() }; true }
            ('l', 'p') => { self.show_cameras_layer = !self.show_cameras_layer; self.status_line = if self.show_cameras_layer { "Camera pins shown (l p)".into() } else { "Camera pins hidden (l p)".into() }; true }
            ('l', 'l') => { self.show_labels_layer = !self.show_labels_layer; self.status_line = if self.show_labels_layer { "Labels shown (l l)".into() } else { "Labels hidden (l l)".into() }; true }
            ('l', 'o') => { self.show_outage_overlay = !self.show_outage_overlay; self.status_line = if self.show_outage_overlay { "Outage overlay ON (l o)".into() } else { "Outage overlay OFF (l o)".into() }; true }
            ('l', 'b') => { self.show_left_sidebar = !self.show_left_sidebar; self.status_line = if self.show_left_sidebar { "Rooms sidebar shown (l b)".into() } else { "Rooms sidebar hidden (l b)".into() }; true }
            ('l', 'i') => { self.show_right_sidebar = !self.show_right_sidebar; self.status_line = if self.show_right_sidebar { "Inspector shown (l i)".into() } else { "Inspector hidden (l i)".into() }; true }
            ('l', 'f') => { let any = self.show_left_sidebar || self.show_right_sidebar; self.show_left_sidebar = !any; self.show_right_sidebar = !any; self.status_line = if any { "Full-screen 3D (l f)".into() } else { "Sidebars restored (l f)".into() }; true }

            // f — Floor / Onion-Peel isolation
            ('f', 'a') => { self.isolate_floor(None); self.workspace = StudioWorkspace::SpatialRig; self.status_line = "All layers (f a)".into(); true }
            ('f', 'e') => { self.isolate_floor(Some("fl_exterior".into())); self.workspace = StudioWorkspace::SpatialRig; self.status_line = "Exterior shell (f e)".into(); true }
            ('f', 'r') => { self.isolate_floor(Some("fl_framing".into())); self.workspace = StudioWorkspace::SpatialRig; self.status_line = "Framing X-Ray (f r)".into(); true }
            ('f', '1') => { self.isolate_floor(Some("fl_main".into())); self.workspace = StudioWorkspace::SpatialRig; self.status_line = "1st Floor (f 1)".into(); true }
            ('f', '0') => { self.isolate_floor(Some("fl_lower".into())); self.workspace = StudioWorkspace::SpatialRig; self.status_line = "Lower Level (f 0)".into(); true }
            ('f', 's') => { self.isolate_floor(Some("fl_site".into())); self.workspace = StudioWorkspace::SpatialRig; self.status_line = "Site & Lot (f s)".into(); true }

            // t — Theme & Tools
            ('t', 'n') => { let next = sentinel_twin::theme::next_theme(self.theme.id); self.set_theme(next.id); true }
            ('t', 'p') => { self.show_theme_drawer = !self.show_theme_drawer; true }
            ('t', 'u') => { self.undo_last_action(); true }
            ('t', 'r') => { self.redo_last_action(); true }
            ('t', 's') => { self.reload_all(); self.status_line = "Synced (t s)".into(); true }
            _ => {
                self.status_line = format!("Unknown chord: {prefix} {second} (press ? for shortcuts)");
                true
            }
        }
    }

    pub fn handle_key_down(
        &mut self,
        ev: &KeyDownEvent,
        clipboard_text: Option<String>,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = ev.keystroke.key.as_str();
        let key_char = ev.keystroke.key_char.as_deref();
        let cmd = ev.keystroke.modifiers.platform || ev.keystroke.modifiers.control;
        let shift = ev.keystroke.modifiers.shift;

        // Global ? opens / toggles the Keyboard Shortcuts reference modal (when not typing!)
        if !cmd
            && self.active_field.is_none()
            && !self.show_command_palette
            && (key == "?" || key_char == Some("?") || (key == "/" && shift))
        {
            self.pending_chord = None;
            self.show_shortcuts_modal = !self.show_shortcuts_modal;
            self.show_theme_drawer = false;
            return true;
        }

        // Shortcuts modal active keyboard routing
        if self.show_shortcuts_modal {
            if key == "escape" || key == "?" || key_char == Some("?") {
                self.show_shortcuts_modal = false;
                return true;
            }
            if cmd && key.eq_ignore_ascii_case("k") {
                self.show_shortcuts_modal = false;
                self.show_command_palette = true;
                self.cmd_query.clear();
                self.cmd_selected_idx = 0;
                self.cmd_scroll_handle.scroll_to_item(0);
                return true;
            }
            return true;
        }

        // Global Cmd+F focuses Outliner Search immediately!
        if cmd && key.eq_ignore_ascii_case("f") && !self.show_command_palette {
            self.pending_chord = None;
            self.workspace = StudioWorkspace::SpatialRig;
            self.show_left_sidebar = true;
            self.active_field = Some(ActiveTextField::OutlinerSearch);
            self.field_draft = self.outliner_search.clone();
            return true;
        }
        // Global Cmd+K Command Palette toggle!
        if cmd && key.eq_ignore_ascii_case("k") {
            self.pending_chord = None;
            self.show_shortcuts_modal = false;
            self.show_command_palette = !self.show_command_palette;
            self.show_theme_drawer = false;
            self.active_field = None;
            self.cmd_query.clear();
            self.cmd_selected_idx = 0;
            self.cmd_scroll_handle.scroll_to_item(0);
            return true;
        }
        // Global Cmd+Z Undo / Shift+Cmd+Z Redo
        if cmd && key.eq_ignore_ascii_case("z") && self.active_field.is_none() && !self.show_command_palette {
            self.pending_chord = None;
            if shift {
                self.redo_last_action();
            } else {
                self.undo_last_action();
            }
            return true;
        }
        // Global Cmd+R reload
        if cmd && key.eq_ignore_ascii_case("r") && self.active_field.is_none() {
            self.pending_chord = None;
            self.reload_all();
            self.status_line = "Synced".into();
            return true;
        }
        // Global Sidebar Collapse Shortcuts: Cmd+B (Left), Shift+Cmd+B / Cmd+I (Right), Cmd+\ (Both)
        if cmd && self.active_field.is_none() && !self.show_command_palette {
            if key.eq_ignore_ascii_case("b") {
                if shift {
                    self.show_right_sidebar = !self.show_right_sidebar;
                    self.status_line = if self.show_right_sidebar { "Right inspector shown".into() } else { "Right inspector collapsed (⇧⌘B)".into() };
                } else {
                    self.show_left_sidebar = !self.show_left_sidebar;
                    self.status_line = if self.show_left_sidebar { "Left sidebar shown".into() } else { "Left sidebar collapsed (⌘B)".into() };
                }
                return true;
            }
            if key.eq_ignore_ascii_case("i") {
                self.show_right_sidebar = !self.show_right_sidebar;
                self.status_line = if self.show_right_sidebar { "Right inspector shown".into() } else { "Right inspector collapsed (⌘I)".into() };
                return true;
            }
            if key == "\\" {
                let any_open = self.show_left_sidebar || self.show_right_sidebar;
                self.show_left_sidebar = !any_open;
                self.show_right_sidebar = !any_open;
                self.status_line = if any_open { "Full-screen 3D viewport (⌘\\ to restore sidebars)".into() } else { "Sidebars restored".into() };
                return true;
            }
        }

        // Vim / Linear-style sequential two-key chords (press prefix, then follow-up within 1.2s — no holding!)
        if !cmd && self.active_field.is_none() && !self.show_command_palette {
            if let Some(prefix) = self.active_chord() {
                self.pending_chord = None;
                if key == "escape" {
                    self.status_line = "Chord cancelled".into();
                    return true;
                }
                let second_char = key_char
                    .and_then(|s| s.chars().next())
                    .or_else(|| if key.len() == 1 { key.chars().next() } else { None })
                    .map(|c| c.to_ascii_lowercase());
                if let Some(sc) = second_char {
                    return self.execute_chord(prefix, sc);
                }
                return true;
            } else if self.pending_chord.is_some() {
                // Expired chord -> clear silently
                self.pending_chord = None;
            }

            if !shift {
                match key {
                    "g" | "v" | "l" | "f" | "t" => {
                        let ch = key.chars().next().unwrap();
                        self.pending_chord = Some((ch, std::time::Instant::now()));
                        self.chord_seq = self.chord_seq.wrapping_add(1);
                        return true;
                    }
                    "/" => {
                        self.workspace = StudioWorkspace::SpatialRig;
                        self.show_left_sidebar = true;
                        self.active_field = Some(ActiveTextField::OutlinerSearch);
                        self.field_draft = self.outliner_search.clone();
                        return true;
                    }
                    "u" => {
                        self.undo_last_action();
                        return true;
                    }
                    _ => {}
                }
            }
        }
        // Viewport Keyboard Zoom (+ / = / - / 0) & Pan (W/A/S/D / Arrow keys) when not typing
        if self.workspace == StudioWorkspace::SpatialRig
            && self.active_field.is_none()
            && !self.show_command_palette
        {
            match key {
                "=" | "+" => {
                    self.zoom_camera_by_factor(1.25);
                    return true;
                }
                "-" | "_" => {
                    self.zoom_camera_by_factor(0.80);
                    return true;
                }
                "0" if cmd || !cmd => {
                    self.set_camera_preset(self.viewport_mode, -28.0, 34.0);
                    return true;
                }
                "n" if !cmd => {
                    self.night_mode = !self.night_mode;
                    self.status_line = if self.night_mode {
                        "Night / Dusk Glow mode ON (press N for Day)".into()
                    } else {
                        "Daylight architectural mode ON (press N for Night)".into()
                    };
                    return true;
                }
                "up" if !cmd && self.viewport_tool == ViewportTool::Move && self.selected_asset_id.is_some() => {
                    let s = self.rig_step_m;
                    if ev.keystroke.modifiers.shift {
                        self.rig_selected_model(0.0, 0.0, s, 0.0, 0.0, 0.0, 0.0);
                    } else {
                        self.rig_selected_model(0.0, s, 0.0, 0.0, 0.0, 0.0, 0.0);
                    }
                    return true;
                }
                "down" if !cmd && self.viewport_tool == ViewportTool::Move && self.selected_asset_id.is_some() => {
                    let s = self.rig_step_m;
                    if ev.keystroke.modifiers.shift {
                        self.rig_selected_model(0.0, 0.0, -s, 0.0, 0.0, 0.0, 0.0);
                    } else {
                        self.rig_selected_model(0.0, -s, 0.0, 0.0, 0.0, 0.0, 0.0);
                    }
                    return true;
                }
                "left" if !cmd && self.viewport_tool == ViewportTool::Move && self.selected_asset_id.is_some() => {
                    let s = self.rig_step_m;
                    self.rig_selected_model(-s, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
                    return true;
                }
                "right" if !cmd && self.viewport_tool == ViewportTool::Move && self.selected_asset_id.is_some() => {
                    let s = self.rig_step_m;
                    self.rig_selected_model(s, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
                    return true;
                }
                "w" | "up" if !cmd => {
                    self.pan_camera_by_screen_delta(0.0, 48.0);
                    return true;
                }
                "s" | "down" if !cmd => {
                    self.pan_camera_by_screen_delta(0.0, -48.0);
                    return true;
                }
                "a" | "left" if !cmd => {
                    self.pan_camera_by_screen_delta(48.0, 0.0);
                    return true;
                }
                "d" | "right" if !cmd => {
                    self.pan_camera_by_screen_delta(-48.0, 0.0);
                    return true;
                }
                "space" if !cmd => {
                    self.is_space_held = true;
                    return true;
                }
                _ => {}
            }
        }
        // Global Cmd+1..6 quick workspace switching
        if cmd && self.active_field.is_none() && !self.show_command_palette {
            let idx = match key {
                "1" => Some(0),
                "2" => Some(1),
                "3" => Some(2),
                "4" => Some(3),
                "5" => Some(4),
                "6" => Some(5),
                _ => None,
            };
            if let Some(i) = idx {
                self.workspace = StudioWorkspace::ALL[i];
                self.show_theme_drawer = false;
                return true;
            }
        }

        // Command Palette active keyboard routing (Tab / Shift+Tab / Up / Down / Ctrl+N / Ctrl+P + auto-scroll!)
        if self.show_command_palette {
            let items = self.filtered_command_items();
            if key == "escape" {
                self.show_command_palette = false;
                self.cmd_query.clear();
                self.cmd_selected_idx = 0;
                return true;
            }
            let move_down = key == "down"
                || (key == "tab" && !shift)
                || (ev.keystroke.modifiers.control && key.eq_ignore_ascii_case("n"));
            let move_up = key == "up"
                || (key == "tab" && shift)
                || (ev.keystroke.modifiers.control && key.eq_ignore_ascii_case("p"));
            if move_down {
                if !items.is_empty() {
                    self.cmd_selected_idx = (self.cmd_selected_idx + 1) % items.len();
                    self.cmd_scroll_handle.scroll_to_item(self.cmd_selected_idx);
                }
                return true;
            }
            if move_up {
                if !items.is_empty() {
                    self.cmd_selected_idx = (self.cmd_selected_idx + items.len() - 1) % items.len();
                    self.cmd_scroll_handle.scroll_to_item(self.cmd_selected_idx);
                }
                return true;
            }
            if key == "enter" || key == "return" {
                if let Some(item) = items.get(self.cmd_selected_idx) {
                    self.execute_command_action(item.action.clone(), cx);
                }
                return true;
            }
            if key == "backspace" {
                self.cmd_query.pop();
                self.cmd_selected_idx = 0;
                self.cmd_scroll_handle.scroll_to_item(0);
                return true;
            }
            if !cmd && key != "tab" {
                if let Some(ref ch) = ev.keystroke.key_char {
                    if !ch.chars().any(|c| c.is_control()) {
                        self.cmd_query.push_str(ch);
                        self.cmd_selected_idx = 0;
                        self.cmd_scroll_handle.scroll_to_item(0);
                        return true;
                    }
                } else if key == "space" {
                    self.cmd_query.push(' ');
                    self.cmd_selected_idx = 0;
                    self.cmd_scroll_handle.scroll_to_item(0);
                    return true;
                }
            }
            return true;
        }

        let Some(field) = self.active_field else {
            return false;
        };
        if key == "escape" {
            if field == ActiveTextField::OutlinerSearch {
                self.outliner_search.clear();
            }
            self.active_field = None;
            self.field_draft.clear();
            self.status_line = "Cancelled edit".into();
            return true;
        }
        if key == "enter" || key == "return" {
            self.commit_active_field();
            return true;
        }
        if key == "backspace" {
            self.field_draft.pop();
            if field == ActiveTextField::OutlinerSearch {
                self.outliner_search = self.field_draft.clone();
            } else if field == ActiveTextField::BlenderPrompt {
                self.blender_prompt = self.field_draft.clone();
            }
            return true;
        }
        // macOS Cmd+V paste!
        if (ev.keystroke.modifiers.platform || ev.keystroke.modifiers.control) && key.eq_ignore_ascii_case("v") {
            if let Some(txt) = clipboard_text {
                let clean = txt.replace(['\n', '\r'], " ");
                self.field_draft.push_str(&clean);
                if field == ActiveTextField::OutlinerSearch {
                    self.outliner_search = self.field_draft.clone();
                } else if field == ActiveTextField::BlenderPrompt {
                    self.blender_prompt = self.field_draft.clone();
                }
            }
            return true;
        }
        if (ev.keystroke.modifiers.platform || ev.keystroke.modifiers.control) && key.eq_ignore_ascii_case("a") {
            self.field_draft.clear();
            if field == ActiveTextField::OutlinerSearch {
                self.outliner_search.clear();
            } else if field == ActiveTextField::BlenderPrompt {
                self.blender_prompt.clear();
            }
            return true;
        }
        if !ev.keystroke.modifiers.platform && !ev.keystroke.modifiers.control {
            if let Some(ref ch) = ev.keystroke.key_char {
                if !ch.chars().any(|c| c.is_control()) {
                    self.field_draft.push_str(ch);
                    if field == ActiveTextField::OutlinerSearch {
                        self.outliner_search = self.field_draft.clone();
                    } else if field == ActiveTextField::BlenderPrompt {
                        self.blender_prompt = self.field_draft.clone();
                    }
                    return true;
                }
            } else if key == "space" {
                self.field_draft.push(' ');
                if field == ActiveTextField::OutlinerSearch {
                    self.outliner_search = self.field_draft.clone();
                } else if field == ActiveTextField::BlenderPrompt {
                    self.blender_prompt = self.field_draft.clone();
                }
                return true;
            }
        }
        false
    }

    pub fn handle_key_up(&mut self, ev: &KeyUpEvent) -> bool {
        if ev.keystroke.key.as_str() == "space" && self.is_space_held {
            self.is_space_held = false;
            return true;
        }
        false
    }

    pub fn commit_active_field(&mut self) {
        let Some(field) = self.active_field.take() else { return };
        let val = self.field_draft.trim().to_string();
        self.field_draft.clear();

        match field {
            ActiveTextField::AssetName
            | ActiveTextField::AssetManufacturer
            | ActiveTextField::AssetModel
            | ActiveTextField::AssetSerial
            | ActiveTextField::AssetInstallDate
            | ActiveTextField::AssetWarranty => {
                let Some(aid) = self.selected_asset_id.clone() else { return };
                if let Some(snap) = self.capture_asset_snapshot(&aid) {
                    self.push_undo_snapshot(snap);
                }
                let mut inp = UpdateAssetInput {
                    name: None,
                    manufacturer: None,
                    model_number: None,
                    serial_number: None,
                    install_date: None,
                    warranty_expires: None,
                    specs: None,
                };
                match field {
                    ActiveTextField::AssetName if !val.is_empty() => inp.name = Some(val.clone()),
                    ActiveTextField::AssetManufacturer => inp.manufacturer = Some(val.clone()),
                    ActiveTextField::AssetModel => inp.model_number = Some(val.clone()),
                    ActiveTextField::AssetSerial => inp.serial_number = Some(val.clone()),
                    ActiveTextField::AssetInstallDate => inp.install_date = Some(val.clone()),
                    ActiveTextField::AssetWarranty => inp.warranty_expires = Some(val.clone()),
                    _ => {}
                }
                match open_and_migrate(&self.cfg.db_path)
                    .and_then(|mut conn| update_asset(&mut conn, &aid, inp))
                {
                    Ok(a) => {
                        self.reload_all();
                        self.status_line = format!("Saved '{}' → Diesel SQLite", a.name);
                    }
                    Err(e) => self.status_line = format!("Save error: {e}"),
                }
            }
            ActiveTextField::NewPartName => {
                self.new_part_name = val;
            }
            ActiveTextField::NewPartNumber => {
                self.new_part_number = val;
            }
            ActiveTextField::NewMaintSummary => {
                self.new_maint_summary = val;
            }
            ActiveTextField::NewMaintCost => {
                self.new_maint_cost = val;
            }
            ActiveTextField::NewHouseName => {
                self.new_house_name = val;
            }
            ActiveTextField::NewHouseAddress => {
                self.new_house_address = val;
            }
            ActiveTextField::GeminiApiKey => {
                self.gemini_api_key = val;
                self.persist_user_settings();
                self.status_line = if self.gemini_key_present() {
                    "Saved Gemini API Key locally (~/.config/sentinel-twin/config.json)".into()
                } else {
                    "Cleared Gemini API Key".into()
                };
            }
            ActiveTextField::OllamaUrl => {
                if !val.is_empty() {
                    self.ollama_url = val;
                    self.persist_user_settings();
                    self.status_line = format!("Ollama endpoint → {}", self.ollama_url);
                }
            }
            ActiveTextField::SentinelCoreUrl => {
                if !val.is_empty() {
                    self.sentinel_core_url = val;
                    self.sentinel_conn_check = None;
                    self.persist_user_settings();
                    self.status_line = format!("Sentinel Core URL → {}", self.sentinel_core_url);
                }
            }
            ActiveTextField::SentinelApiToken => {
                let cleaned = val
                    .trim()
                    .strip_prefix("Bearer ")
                    .or_else(|| val.trim().strip_prefix("bearer "))
                    .unwrap_or(val.trim())
                    .trim()
                    .to_string();
                self.sentinel_api_token = cleaned;
                self.sentinel_conn_check = None;
                self.persist_user_settings();
                self.status_line = if self.sentinel_api_token.is_empty() {
                    "Cleared Sentinel Bearer Token".into()
                } else {
                    "Saved Sentinel Bearer Token (~/.config/sentinel-twin/config.json)".into()
                };
            }
            ActiveTextField::BlueprintPinX(idx) => {
                if let (Some(pin), Ok(num)) = (self.blueprint_pins.get_mut(idx), val.parse::<f64>()) {
                    pin.world_x_m = num;
                    self.recompute_blueprint_sim2();
                }
            }
            ActiveTextField::BlueprintPinY(idx) => {
                if let (Some(pin), Ok(num)) = (self.blueprint_pins.get_mut(idx), val.parse::<f64>()) {
                    pin.world_y_m = num;
                    self.recompute_blueprint_sim2();
                }
            }
            ActiveTextField::OutlinerSearch => {
                self.outliner_search = val;
            }
            ActiveTextField::BlenderPrompt => {
                self.blender_prompt = val;
            }
        }
    }

    pub fn sync_pipeline_config(&self) {
        if let Ok(t) = self.cfg.server_target.lock() {
            if let Ok(mut p) = t.pipeline.lock() {
                p.auto_ingest_enabled = self.auto_ingest_on_upload;
                p.auto_approve_threshold = if self.auto_approve_high_conf {
                    Some(0.90)
                } else {
                    None
                };
                p.vision_provider = self.vision_backend.clone();
                p.gemini_api_key = self.gemini_api_key.clone();
                p.ollama_url = self.ollama_url.clone();
            }
        }
    }

    pub fn pipeline_snapshot(&self) -> PipelineRuntimeState {
        self.cfg
            .server_target
            .lock()
            .ok()
            .and_then(|t| t.pipeline.lock().ok().map(|p| p.clone()))
            .unwrap_or_default()
    }

    pub fn persist_user_settings(&self) {
        self.sync_pipeline_config();
        if let Ok(home) = std::env::var("HOME") {
            let dir = PathBuf::from(home).join(".config/sentinel-twin");
            let _ = std::fs::create_dir_all(&dir);
            let s = PersistedUserSettings {
                gemini_api_key: self.gemini_api_key.clone(),
                ollama_url: self.ollama_url.clone(),
                sentinel_core_url: self.sentinel_core_url.clone(),
                sentinel_api_token: self.sentinel_api_token.clone(),
                auto_ingest_on_upload: self.auto_ingest_on_upload,
                auto_approve_high_conf: self.auto_approve_high_conf,
                auto_push_on_export: self.auto_push_on_export,
            };
            if let Ok(txt) = serde_json::to_string_pretty(&s) {
                let _ = std::fs::write(dir.join("config.json"), txt);
            }
        }
    }

    /// Computes per-asset visibility mask for the viewport Seasonal Mode filter (`All | Winter | Autumn | Off`).
    pub fn effective_hidden_assets(&self) -> HashSet<String> {
        let mut hidden = HashSet::new();
        if self.seasonal_mode == SeasonalFilterMode::All {
            return hidden;
        }
        for eq in &self.scene.equipment {
            if eq.asset.asset_category == "seasonal" {
                let season = serde_json::from_str::<serde_json::Value>(&eq.asset.specs_json)
                    .ok()
                    .and_then(|v| v.get("season").and_then(|s| s.as_str()).map(|s| s.to_lowercase()))
                    .unwrap_or_default();
                let keep = match self.seasonal_mode {
                    SeasonalFilterMode::All => true,
                    SeasonalFilterMode::Spring => season.contains("spring"),
                    SeasonalFilterMode::Summer => season.contains("summer"),
                    SeasonalFilterMode::Autumn => season.contains("autumn") || season.contains("fall"),
                    SeasonalFilterMode::Winter => season.contains("winter"),
                    SeasonalFilterMode::Off => false,
                };
                if !keep {
                    hidden.insert(eq.asset.id.clone());
                }
            }
        }
        hidden
    }

    /// Starts the lightweight background poller that watches for automatic iOS upload AI pipeline
    /// progress & completions, hot-reloading the 3D scene and Vision Review Queue automatically!
    pub fn start_pipeline_watcher(&mut self, cx: &mut Context<Self>) {
        self.sync_pipeline_config();
        let target_arc = self.cfg.server_target.clone();
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(450))
                .await;
            let snap = target_arc
                .lock()
                .ok()
                .and_then(|t| t.pipeline.lock().ok().map(|p| p.clone()));
            let Some(snap) = snap else { continue };
            let res = this.update(cx, |view, cx| {
                if snap.running {
                    view.status_line = format!(
                        "AI Pipeline ({:.0}%): {}",
                        snap.progress * 100.0,
                        snap.detail
                    );
                    cx.notify();
                } else if snap.completed_revision > view.last_seen_pipeline_rev {
                    view.last_seen_pipeline_rev = snap.completed_revision;
                    view.reload_all();
                    if let Some(ref err) = snap.last_error {
                        view.status_line = format!("AI Pipeline error: {err}");
                    } else if let Some(ref sum) = snap.last_summary {
                        view.status_line = sum.clone();
                    }
                    cx.notify();
                }
            });
            if res.is_err() {
                break;
            }
        })
        .detach();
    }

    /// Lazily converts and caches the real iPhone scan frame photo (HEIC/JPEG) as a GPUI thumbnail
    /// for the Vision Review Queue so the user sees the actual photo alongside each AI detection!
    pub fn detection_thumbnail(&self, det: &EquipmentDetection) -> Option<Arc<RenderImage>> {
        if let Some(cached) = self.detection_thumbs.borrow().get(&det.id) {
            return cached.clone();
        }
        let img_opt = (|| {
            let pkg_id = det.source_package_id.as_deref()?;
            let rel_img = det.source_image_path.as_deref()?;
            let pkg_dir_a = self.cfg.assets_dir.join("incoming_packages").join(format!("{pkg_id}.scpkg"));
            let pkg_dir_b = self.cfg.assets_dir.join("incoming_packages").join(pkg_id);
            let src = if pkg_dir_a.join(rel_img).is_file() {
                pkg_dir_a.join(rel_img)
            } else if pkg_dir_b.join(rel_img).is_file() {
                pkg_dir_b.join(rel_img)
            } else {
                return None;
            };
            let ext = src.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
            if ext == "jpg" || ext == "jpeg" || ext == "png" {
                return load_png_to_render_image(&src);
            }
            // Cache converted HEIC thumbnail on disk so subsequent opens are instant
            let cache_dir = self.cfg.assets_dir.join(".thumb_cache");
            let _ = std::fs::create_dir_all(&cache_dir);
            let frame_slug = det.source_frame_id.as_deref().unwrap_or("0000");
            let dst = cache_dir.join(format!("{pkg_id}_{frame_slug}.jpg"));
            if !dst.is_file() {
                let status = Command::new("sips")
                    .args(["-s", "format", "jpeg", "-Z", "220"])
                    .arg(&src)
                    .arg("--out")
                    .arg(&dst)
                    .output()
                    .ok()?;
                if !status.status.success() {
                    return None;
                }
            }
            load_png_to_render_image(&dst)
        })();
        self.detection_thumbs
            .borrow_mut()
            .insert(det.id.clone(), img_opt.clone());
        img_opt
    }

    /// Generates or re-skins the currently selected asset's 3D `.glb` using headless Blender 4.1
    /// + optional Gemini AI Blender geometry synthesis, running completely off the UI thread!
    pub fn generate_selected_asset_with_blender(&mut self, cx: &mut Context<Self>) {
        self.commit_active_field();
        let Some(aid) = self.selected_asset_id.clone() else {
            self.status_line = "Select an asset first to generate a Blender GLB".into();
            return;
        };
        if self.blender_mint_state.lock().map(|s| s.active).unwrap_or(false) {
            return;
        }
        let prompt = if self.blender_prompt.trim().is_empty() {
            None
        } else {
            Some(self.blender_prompt.trim().to_string())
        };
        let gemini_key = if self.gemini_api_key.trim().is_empty() {
            None
        } else {
            Some(self.gemini_api_key.trim().to_string())
        };
        let db_path = self.cfg.db_path.clone();
        let assets_dir = self.cfg.assets_dir.clone();
        let shared = self.blender_mint_state.clone();
        if let Ok(mut st) = shared.lock() {
            *st = BlenderMintJobState {
                active: true,
                target_asset_id: Some(aid.clone()),
                summary: if prompt.is_some() {
                    "Synthesizing custom 3D mesh in Gemini + Blender 4.1…".into()
                } else {
                    "Rebuilding PBR 3D mesh via Blender 4.1 template…".into()
                },
                ok: None,
            };
        }
        self.status_line = "Running headless Blender Asset Studio…".into();

        let worker_state = shared.clone();
        let aid_w = aid.clone();
        std::thread::spawn(move || {
            let res = open_and_migrate(&db_path).and_then(|mut conn| {
                regenerate_asset_glb_via_blender(&mut conn, &assets_dir, &aid_w, prompt, None, gemini_key)
            });
            if let Ok(mut st) = worker_state.lock() {
                st.active = false;
                match res {
                    Ok((glb_rel, mode)) => {
                        st.ok = Some(true);
                        st.summary = format!("Minted {glb_rel} via {mode}!");
                    }
                    Err(e) => {
                        st.ok = Some(false);
                        st.summary = format!("Blender Asset Studio error: {e}");
                    }
                }
            }
        });

        let poll_state = shared;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(120))
                .await;
            let snap = poll_state.lock().map(|s| s.clone()).unwrap_or_default();
            let active = snap.active;
            let update_res = this.update(cx, |view, cx| {
                view.status_line = snap.summary.clone();
                if !active {
                    if let Some(ref mut r) = *view.pbr_renderer.borrow_mut() {
                        r.clear_cache();
                    }
                    view.reload_all();
                }
                cx.notify();
            });
            if update_res.is_err() || !active {
                break;
            }
        })
        .detach();
    }

    pub fn submit_new_part(&mut self) {
        let Some(aid) = self.selected_asset_id.clone() else { return };
        if self.new_part_name.trim().is_empty() {
            self.status_line = "Enter a part name first (click Part Name field)".into();
            return;
        }
        let pname = self.new_part_name.trim().to_string();
        let pnum = if self.new_part_number.trim().is_empty() {
            None
        } else {
            Some(self.new_part_number.trim().to_string())
        };
        match open_and_migrate(&self.cfg.db_path).and_then(|mut conn| {
            add_asset_part(
                &mut conn,
                &aid,
                NewPartInput {
                    part_role: "consumable".into(),
                    part_name: pname.clone(),
                    part_number: pnum,
                    manufacturer: None,
                    quantity_required: Some(1),
                    replacement_interval_days: Some(180),
                    next_due_at: None,
                    estimated_cost_usd: None,
                    notes: None,
                },
            )
        }) {
            Ok(_) => {
                self.new_part_name.clear();
                self.new_part_number.clear();
                self.reload_all();
                self.status_line = format!("Added part '{pname}'");
            }
            Err(e) => self.status_line = format!("Add part failed: {e}"),
        }
    }

    pub fn submit_new_maintenance(&mut self) {
        let Some(aid) = self.selected_asset_id.clone() else { return };
        let summary = if self.new_maint_summary.trim().is_empty() {
            "Visual inspection & spatial verification".to_string()
        } else {
            self.new_maint_summary.trim().to_string()
        };
        let cost = self.new_maint_cost.trim().parse::<f64>().ok();
        let today = now_utc()[..10].to_string();
        match open_and_migrate(&self.cfg.db_path).and_then(|mut conn| {
            add_maintenance_record(
                &mut conn,
                &aid,
                NewMaintenanceInput {
                    performed_at: today.clone(),
                    maintenance_type: "service".into(),
                    summary: summary.clone(),
                    performed_by: Some("Homeowner".into()),
                    cost_usd: cost,
                    next_due_date: None,
                    notes: None,
                },
            )
        }) {
            Ok(_) => {
                self.new_maint_summary.clear();
                self.new_maint_cost.clear();
                self.reload_all();
                self.status_line = format!("Logged service ({today}): {summary}");
            }
            Err(e) => self.status_line = format!("Log service failed: {e}"),
        }
    }

    // ==================== CAMERA PAN / ZOOM & UNDO / REDO ====================

    pub fn zoom_camera_by_factor(&mut self, factor: f32) {
        self.cam_zoom = (self.cam_zoom * factor).clamp(0.20, 28.0);
    }

    /// Pans the 3D/2D camera across the horizontal ground plane relative to the current camera yaw.
    pub fn pan_camera_by_screen_delta(&mut self, dx_px: f32, dy_px: f32) {
        let yaw = if self.viewport_mode == ViewportProjection::Plan2D {
            0.0_f32
        } else {
            self.cam_yaw_deg.to_radians()
        };
        let (sy, cy) = yaw.sin_cos();
        // Scale pan speed inversely with zoom so dragging feels 1:1 from 70m lot down to 1.5m kitchen close-up!
        let meters_per_px = (0.042 / self.cam_zoom.max(0.20)).clamp(0.0020, 0.28);
        // Camera right = (cy, -sy), camera forward = (-sy, -cy) in glTF (X, Z)
        self.cam_pan_x += (-dx_px * cy - dy_px * sy) * meters_per_px;
        self.cam_pan_y += (dx_px * sy - dy_px * cy) * meters_per_px;
    }

    pub fn capture_asset_snapshot(&self, asset_id: &str) -> Option<AssetPoseSnapshot> {
        let item = self.scene.equipment.iter().find(|e| e.asset.id == asset_id)?;
        Some(AssetPoseSnapshot {
            asset_id: item.asset.id.clone(),
            model_id: item.model.id.clone(),
            name: item.asset.name.clone(),
            manufacturer: item.asset.manufacturer.clone(),
            model_number: item.asset.model_number.clone(),
            serial_number: item.asset.serial_number.clone(),
            install_date: item.asset.install_date.clone(),
            warranty_expires: item.asset.warranty_expires.clone(),
            center_x: item.model.center_x,
            center_y: item.model.center_y,
            center_z: item.model.center_z,
            size_x: item.model.size_x,
            size_y: item.model.size_y,
            size_z: item.model.size_z,
            yaw_deg: item.model.yaw_deg,
        })
    }

    pub fn push_undo_snapshot(&mut self, snap: AssetPoseSnapshot) {
        self.undo_stack.push(snap);
        if self.undo_stack.len() > 40 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    fn apply_asset_snapshot(&mut self, snap: &AssetPoseSnapshot) -> Result<(), String> {
        let mut conn = open_and_migrate(&self.cfg.db_path)?;
        diesel::update(equipment_3d_models::table.filter(equipment_3d_models::id.eq(&snap.model_id)))
            .set((
                equipment_3d_models::center_x.eq(snap.center_x),
                equipment_3d_models::center_y.eq(snap.center_y),
                equipment_3d_models::center_z.eq(snap.center_z),
                equipment_3d_models::size_x.eq(snap.size_x),
                equipment_3d_models::size_y.eq(snap.size_y),
                equipment_3d_models::size_z.eq(snap.size_z),
                equipment_3d_models::yaw_deg.eq(snap.yaw_deg),
                equipment_3d_models::updated_at.eq(now_utc()),
            ))
            .execute(&mut conn)
            .map_err(|e| e.to_string())?;
        let _ = update_asset(
            &mut conn,
            &snap.asset_id,
            UpdateAssetInput {
                name: Some(snap.name.clone()),
                manufacturer: snap.manufacturer.clone(),
                model_number: snap.model_number.clone(),
                serial_number: snap.serial_number.clone(),
                install_date: snap.install_date.clone(),
                warranty_expires: snap.warranty_expires.clone(),
                specs: None,
            },
        );
        Ok(())
    }

    pub fn undo_last_action(&mut self) {
        let Some(prev) = self.undo_stack.pop() else {
            self.status_line = "Nothing to undo".into();
            return;
        };
        if let Some(cur) = self.capture_asset_snapshot(&prev.asset_id) {
            self.redo_stack.push(cur);
        }
        match self.apply_asset_snapshot(&prev) {
            Ok(()) => {
                self.selected_asset_id = Some(prev.asset_id.clone());
                self.reload_all();
                self.status_line = format!("Undid change to '{}'", prev.name);
            }
            Err(e) => self.status_line = format!("Undo failed: {e}"),
        }
    }

    pub fn redo_last_action(&mut self) {
        let Some(next) = self.redo_stack.pop() else {
            self.status_line = "Nothing to redo".into();
            return;
        };
        if let Some(cur) = self.capture_asset_snapshot(&next.asset_id) {
            self.undo_stack.push(cur);
        }
        match self.apply_asset_snapshot(&next) {
            Ok(()) => {
                self.selected_asset_id = Some(next.asset_id.clone());
                self.reload_all();
                self.status_line = format!("Redid change to '{}'", next.name);
            }
            Err(e) => self.status_line = format!("Redo failed: {e}"),
        }
    }

    // ==================== 3D DIRECT DRAG-TO-MOVE ====================

    /// Slides the currently selected equipment model in real time across the floor plane at its
    /// current elevation during a Move-tool (or Shift+Drag) pointer move.
    pub fn drag_selected_asset_to_pointer(&mut self, pos: Point<Pixels>) {
        let Some(aid) = self.selected_asset_id.clone() else { return };
        let bounds_opt = *self.last_viewport_bounds.borrow();
        let Some(bounds) = bounds_opt else { return };
        let bw: f32 = bounds.size.width.into();
        let bh: f32 = bounds.size.height.into();
        if bw < 2.0 || bh < 2.0 {
            return;
        }
        let nx = (f32::from(pos.x) - f32::from(bounds.origin.x)) / bw;
        let ny = (f32::from(pos.y) - f32::from(bounds.origin.y)) / bh;

        let cur_z = self
            .scene
            .equipment
            .iter()
            .find(|e| e.asset.id == aid)
            .map(|e| e.model.center_z as f32)
            .unwrap_or(0.8);

        let hit_bldg = self
            .pbr_renderer
            .borrow()
            .as_ref()
            .and_then(|r| r.ray_intersect_horizontal_plane_bldg(nx, ny, cur_z));

        if let Some([hx, hy, _]) = hit_bldg {
            // Snap cleanly to 2 cm grid for crisp architectural placement
            let sx = (hx * 50.0).round() / 50.0;
            let sy = (hy * 50.0).round() / 50.0;
            if let Some(item) = self.scene.equipment.iter_mut().find(|e| e.asset.id == aid) {
                item.model.center_x = sx;
                item.model.center_y = sy;
            }
            if let Some(ref mut page) = self.service_page {
                if let Some(ref mut m) = page.model_3d {
                    m.center_x = sx;
                    m.center_y = sy;
                }
            }
            self.status_line = format!("Moving → X {:.2} m · Y {:.2} m (2 cm snap)", sx, sy);
        }
    }

    pub fn persist_dragged_asset_pose(&mut self) {
        let Some(aid) = self.selected_asset_id.clone() else { return };
        let Some(item) = self.scene.equipment.iter().find(|e| e.asset.id == aid) else { return };
        let (mid, nx, ny, nz) = (
            item.model.id.clone(),
            item.model.center_x,
            item.model.center_y,
            item.model.center_z,
        );
        if let Ok(mut conn) = open_and_migrate(&self.cfg.db_path) {
            let _ = diesel::update(
                equipment_3d_models::table.filter(equipment_3d_models::id.eq(&mid)),
            )
            .set((
                equipment_3d_models::center_x.eq(nx),
                equipment_3d_models::center_y.eq(ny),
                equipment_3d_models::center_z.eq(nz),
                equipment_3d_models::updated_at.eq(now_utc()),
            ))
            .execute(&mut conn);
        }
        self.status_line = format!("Placed at ({:.2}, {:.2}, {:.2}) m — saved to Diesel", nx, ny, nz);
        self.reload_all();
    }

    // ==================== INTERACTIVE MULTI-PAGE BLUEPRINT PDF RENDERER & PINS ====================

    pub fn select_blueprint_pdf(&mut self, idx: usize) {
        if idx >= self.blueprint_pdfs.len() {
            return;
        }
        self.active_blueprint_idx = idx;
        self.active_blueprint_page = 0;
        let pdf_path = self.blueprint_pdfs[idx].clone();
        let cache_root = self.cfg.assets_dir.join("blueprints").join(".pages");
        self.blueprint_pages = rasterize_pdf_all_pages(&pdf_path, &cache_root);
        self.blueprint_preview_image = self
            .blueprint_pages
            .first()
            .and_then(|p| load_png_to_render_image(p))
            .or_else(|| render_pdf_first_page_to_render_image(&pdf_path));
        let total = self.blueprint_pages.len().max(1);
        self.status_line = format!(
            "Loaded '{}' ({total} sheet{})",
            pdf_path.file_name().and_then(|s| s.to_str()).unwrap_or("PDF"),
            if total == 1 { "" } else { "s" }
        );
    }

    pub fn select_blueprint_page(&mut self, page_idx: usize) {
        if self.blueprint_pages.is_empty() {
            return;
        }
        let clamped = page_idx.min(self.blueprint_pages.len() - 1);
        self.active_blueprint_page = clamped;
        self.blueprint_preview_image = load_png_to_render_image(&self.blueprint_pages[clamped]);
        self.status_line = format!(
            "Sheet {} / {}",
            clamped + 1,
            self.blueprint_pages.len()
        );
    }

    pub fn step_blueprint_page(&mut self, delta: isize) {
        if self.blueprint_pages.is_empty() {
            return;
        }
        let next = (self.active_blueprint_page as isize + delta)
            .clamp(0, (self.blueprint_pages.len() - 1) as isize) as usize;
        self.select_blueprint_page(next);
    }

    pub fn handle_blueprint_canvas_click(&mut self, pos: Point<Pixels>) {
        let bounds_opt = *self.blueprint_canvas_bounds.borrow();
        let Some(bounds) = bounds_opt else { return };
        let bw: f32 = bounds.size.width.into();
        let bh: f32 = bounds.size.height.into();
        if bw < 20.0 || bh < 20.0 {
            return;
        }
        let mut nx = ((f32::from(pos.x) - f32::from(bounds.origin.x)) / bw).clamp(0.015, 0.985) as f64;
        let mut ny = ((f32::from(pos.y) - f32::from(bounds.origin.y)) / bh).clamp(0.015, 0.985) as f64;

        match self.blueprint_tool_mode {
            BlueprintToolMode::Pins => {
                self.add_blueprint_pin_at_pointer(pos);
            }
            BlueprintToolMode::GardenBed => {
                self.add_garden_bed_point([nx, ny]);
            }
            BlueprintToolMode::DrawWall => {
                // Snap to any existing wall endpoint within 2.2% of canvas
                let snap_r = 0.022;
                let mut best_d = snap_r;
                for w in &self.traced_walls {
                    for &(ex, ey) in &[(w.x0, w.y0), (w.x1, w.y1)] {
                        let d = ((nx - ex).powi(2) + (ny - ey).powi(2)).sqrt();
                        if d < best_d {
                            best_d = d;
                            nx = ex;
                            ny = ey;
                        }
                    }
                }
                if let Some([sx, sy]) = self.trace_wall_start.take() {
                    let dx = nx - sx;
                    let dy = ny - sy;
                    let len = (dx * dx + dy * dy).sqrt();
                    if len < 0.015 {
                        self.status_line = "Wall too short — click farther apart to trace a wall".into();
                        return;
                    }
                    // Snap orthogonal (horizontal / vertical within ~8 deg)
                    let angle_deg = dy.atan2(dx).to_degrees().abs();
                    if angle_deg < 8.0 || (180.0 - angle_deg) < 8.0 {
                        ny = sy;
                    } else if (90.0 - angle_deg).abs() < 8.0 {
                        nx = sx;
                    }
                    self.traced_walls.push(TracedBlueprintWall {
                        x0: sx,
                        y0: sy,
                        x1: nx,
                        y1: ny,
                        is_exterior: true,
                        openings: Vec::new(),
                    });
                    self.status_line = format!(
                        "Traced wall #{} ({} total) — click Generate 3D Shell when ready",
                        self.traced_walls.len(),
                        self.traced_walls.len()
                    );
                } else {
                    self.trace_wall_start = Some([nx, ny]);
                    self.status_line = "Wall start placed — click the other corner to finish wall".into();
                }
            }
            BlueprintToolMode::AddDoor | BlueprintToolMode::AddWindow => {
                if self.traced_walls.is_empty() {
                    self.status_line = "Trace or AI Auto-Trace walls first before placing doors/windows".into();
                    return;
                }
                let mut best_idx = None;
                let mut best_t = 0.5_f64;
                let mut best_dist = 0.05_f64;
                for (i, w) in self.traced_walls.iter().enumerate() {
                    let vx = w.x1 - w.x0;
                    let vy = w.y1 - w.y0;
                    let l2 = vx * vx + vy * vy;
                    if l2 < 1e-6 {
                        continue;
                    }
                    let t = (((nx - w.x0) * vx + (ny - w.y0) * vy) / l2).clamp(0.08, 0.92);
                    let px_ = w.x0 + vx * t;
                    let py_ = w.y0 + vy * t;
                    let dist = ((nx - px_).powi(2) + (ny - py_).powi(2)).sqrt();
                    if dist < best_dist {
                        best_dist = dist;
                        best_idx = Some(i);
                        best_t = t;
                    }
                }
                if let Some(wi) = best_idx {
                    let (kind, width_m) = if self.blueprint_tool_mode == BlueprintToolMode::AddDoor {
                        ("door", 0.92)
                    } else {
                        ("window", 1.30)
                    };
                    self.traced_walls[wi].openings.push(TracedBlueprintOpening {
                        kind: kind.to_string(),
                        t: best_t,
                        width_m,
                    });
                    self.status_line = format!("Added {kind} ({width_m:.2}m) to wall #{}", wi + 1);
                } else {
                    self.status_line = "Click directly on a traced wall line to place a door or window".into();
                }
            }
        }
    }

    pub fn blueprint_norm_to_meters(&self, nx: f64, ny: f64) -> [f64; 2] {
        if let Some(ref sim) = self.sim2_result {
            if sim.scale_m_per_px.is_finite() && sim.scale_m_per_px > 1e-5 {
                let px_ = nx * 1000.0;
                let py_ = (1.0 - ny) * 750.0;
                let (s, c) = sim.rotation_deg.to_radians().sin_cos();
                let wx = sim.scale_m_per_px * (c * px_ - s * py_) + sim.translation_m[0];
                let wy = sim.scale_m_per_px * (s * px_ + c * py_) + sim.translation_m[1];
                return [wx, wy];
            }
        }
        [nx * 14.0, (1.0 - ny) * 10.5]
    }

    pub fn ai_trace_blueprint_walls(&mut self, cx: &mut Context<Self>) {
        if self.blueprint_ai_busy {
            return;
        }
        let Some(page_path) = self.blueprint_pages.get(self.active_blueprint_page).cloned() else {
            self.status_line = "Import a blueprint PDF first before running AI Auto-Trace".into();
            return;
        };
        let key = self.gemini_api_key.trim().to_string();
        if key.is_empty() {
            self.status_line = "Add your Gemini API key in Vision AI or Settings to enable AI Auto-Trace".into();
            return;
        }
        self.blueprint_ai_busy = true;
        self.status_line = "Gemini Vision is tracing blueprint walls, doors & windows…".into();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = std::thread::spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| format!("runtime: {e}"))?;
                rt.block_on(ai_trace_blueprint_image(&page_path, &key))
            })
            .join()
            .unwrap_or_else(|_| Err("AI Auto-Trace worker panicked".into()));

            let _ = this.update(cx, |this, cx| {
                this.blueprint_ai_busy = false;
                match res {
                    Ok(walls) => {
                        let openings: usize = walls.iter().map(|w| w.openings.len()).sum();
                        this.traced_walls = walls;
                        this.trace_wall_start = None;
                        this.status_line = format!(
                            "AI traced {} walls & {} openings — click Generate 3D Shell to build!",
                            this.traced_walls.len(),
                            openings
                        );
                    }
                    Err(e) => {
                        this.status_line = format!("AI Auto-Trace failed: {e}");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn generate_3d_shell_from_traced_walls(&mut self, cx: &mut Context<Self>) {
        if self.traced_walls.is_empty() {
            self.status_line = "Draw walls on the canvas (or click AI Auto-Trace) before generating 3D Shell".into();
            return;
        }
        let mut p_walls: Vec<ParametricWall> = Vec::with_capacity(self.traced_walls.len());
        for w in &self.traced_walls {
            let p0 = self.blueprint_norm_to_meters(w.x0, w.y0);
            let p1 = self.blueprint_norm_to_meters(w.x1, w.y1);
            let len = ((p1[0] - p0[0]).powi(2) + (p1[1] - p0[1]).powi(2)).sqrt();
            if len < 0.25 {
                continue;
            }
            let openings: Vec<ParametricOpening> = w
                .openings
                .iter()
                .map(|op| {
                    let is_door = op.kind == "door";
                    let ow = op.width_m.min((len - 0.15).max(0.45));
                    let offset = (op.t * len - ow * 0.5).clamp(0.05, (len - ow - 0.05).max(0.05));
                    ParametricOpening {
                        kind: op.kind.clone(),
                        offset_m: offset,
                        width_m: ow,
                        sill_z: if is_door { 0.0 } else { 0.90 },
                        height_m: if is_door { 2.10 } else { 1.35 },
                    }
                })
                .collect();
            p_walls.push(ParametricWall {
                x0: p0[0],
                y0: p0[1],
                x1: p1[0],
                y1: p1[1],
                height: 2.75,
                thickness: 0.15,
                is_exterior: w.is_exterior,
                openings,
            });
        }
        if p_walls.is_empty() {
            self.status_line = "No valid wall segments to build".into();
            return;
        }
        let house_name = self.active_house_label();
        let spec = ParametricHouseSpec {
            name: house_name,
            floor_id: "fl_main".into(),
            elevation_z: 0.0,
            ceiling_height_m: 2.75,
            wall_thickness_m: 0.15,
            roof_pitch_deg: 24.0,
            generate_exterior: true,
            generate_framing: true,
            walls: p_walls,
            rooms: vec![],
        };
        let db_path = self.cfg.db_path.clone();
        let assets_dir = self.cfg.assets_dir.clone();
        self.status_line = "Building 3D Interior, Exterior & Framing shell in Blender…".into();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = std::thread::spawn(move || -> Result<sentinel_twin::shell_builder::ShellBuildReport, String> {
                let mut conn = open_and_migrate(&db_path)?;
                build_house_shell_from_spec(&mut conn, &assets_dir, &spec)
            })
            .join()
            .unwrap_or_else(|_| Err("3D Shell builder panicked".into()));

            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(rep) => {
                        this.reload_all();
                        this.active_floor_id = Some("fl_exterior".into());
                        this.workspace = StudioWorkspace::SpatialRig;
                        this.set_camera_preset(ViewportProjection::Pbr3D, -36.0, 28.0);
                        let engine = if rep.used_blender { "Blender 4.1" } else { "Rust fallback" };
                        this.status_line = format!(
                            "Generated 3D shell ({} walls, {} layers via {engine})",
                            rep.walls_built,
                            rep.layers_generated.len()
                        );
                    }
                    Err(e) => {
                        this.status_line = format!("3D Shell build failed: {e}");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn generate_auto_lot_context(&mut self, cx: &mut Context<Self>) {
        if self.lot_context_busy {
            return;
        }
        let house_name = self.active_house_label();
        let active_house = self.active_house().cloned();
        let house_id = active_house.as_ref().map(|h| h.id.clone());
        let address = active_house.as_ref().and_then(|h| h.address.clone());
        let initial_coords = active_house
            .as_ref()
            .and_then(|h| match (h.lat, h.lon) {
                (Some(la), Some(lo)) => Some((la, lo)),
                _ => None,
            });

        // Estimate house center & span from existing rooms so the lot wraps cleanly around the house
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for rm in &self.scene.rooms {
            if rm.id.contains("site") || rm.parent_id.as_deref() == Some("fl_site") {
                continue;
            }
            min_x = min_x.min(rm.bbox_min_x);
            max_x = max_x.max(rm.bbox_max_x);
            min_y = min_y.min(rm.bbox_min_y);
            max_y = max_y.max(rm.bbox_max_y);
        }
        let (center_xy, span_xy) = if min_x.is_finite() {
            ([(min_x + max_x) * 0.5, (min_y + max_y) * 0.5], [(max_x - min_x).max(8.0), (max_y - min_y).max(8.0)])
        } else {
            ([7.0, 5.25], [12.0, 9.0])
        };

        let db_path = self.cfg.db_path.clone();
        let assets_dir = self.cfg.assets_dir.clone();
        self.lot_context_busy = true;
        self.status_line = "Fetching OSM parcel & building Site/Lot terrain layer…".into();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = std::thread::spawn(move || -> Result<sentinel_twin::lot_context::LotContextReport, String> {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| format!("runtime: {e}"))?;
                let mut conn = open_and_migrate(&db_path)?;
                rt.block_on(fetch_and_build_lot_context(
                    &mut conn,
                    &assets_dir,
                    &house_name,
                    address.as_deref(),
                    initial_coords,
                    center_xy,
                    span_xy,
                ))
            })
            .join()
            .unwrap_or_else(|_| Err("Lot context worker panicked".into()));

            let _ = this.update(cx, |this, cx| {
                this.lot_context_busy = false;
                match res {
                    Ok(rep) => {
                        if let (Some(hid), Some(la), Some(lo)) = (house_id.as_deref(), rep.latitude, rep.longitude) {
                            let _ = update_house_coordinates(&mut this.house_registry, hid, la, lo);
                        }
                        this.reload_all();
                        this.status_line = rep.summary;
                    }
                    Err(e) => {
                        this.status_line = format!("Auto Lot failed: {e}");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn add_blueprint_pin_at_pointer(&mut self, pos: Point<Pixels>) {
        let bounds_opt = *self.blueprint_canvas_bounds.borrow();
        let Some(bounds) = bounds_opt else { return };
        let bw: f32 = bounds.size.width.into();
        let bh: f32 = bounds.size.height.into();
        if bw < 20.0 || bh < 20.0 {
            return;
        }
        let nx = ((f32::from(pos.x) - f32::from(bounds.origin.x)) / bw).clamp(0.02, 0.98) as f64;
        let ny = ((f32::from(pos.y) - f32::from(bounds.origin.y)) / bh).clamp(0.02, 0.98) as f64;
        let next_num = self.blueprint_pins.len() + 1;

        // Predict real-world meters if we already have a solved Sim(2), else simple estimate
        let (wx, wy) = (
            ((nx * 6.0) * 100.0).round() / 100.0,
            (((1.0 - ny) * 4.5) * 100.0).round() / 100.0,
        );
        self.blueprint_pins.push(BlueprintControlPoint {
            label: format!("P{next_num}"),
            norm_x: nx,
            norm_y: ny,
            world_x_m: wx,
            world_y_m: wy,
        });
        self.recompute_blueprint_sim2();
        self.status_line = format!(
            "Pinned P{next_num} on blueprint — edit X/Y meters below to solve Sim(2) alignment"
        );
    }

    pub fn remove_blueprint_pin(&mut self, idx: usize) {
        if idx < self.blueprint_pins.len() {
            self.blueprint_pins.remove(idx);
            for (i, p) in self.blueprint_pins.iter_mut().enumerate() {
                p.label = format!("P{}", i + 1);
            }
            self.recompute_blueprint_sim2();
        }
    }

    pub fn recompute_blueprint_sim2(&mut self) {
        let src_px: Vec<[f64; 2]> = self
            .blueprint_pins
            .iter()
            .map(|p| [p.norm_x * 1000.0, (1.0 - p.norm_y) * 750.0])
            .collect();
        let dst_m: Vec<[f64; 2]> = self
            .blueprint_pins
            .iter()
            .map(|p| [p.world_x_m, p.world_y_m])
            .collect();
        self.sim2_result = fit_blueprint_sim2(&src_px, &dst_m).ok();
    }

    // ==================== PROJECT & FLOOR / ROOM MANAGEMENT ====================

    pub fn effective_hidden_rooms(&self) -> HashSet<String> {
        let mut hidden = self.hidden_rooms.clone();
        if let Some(ref fid) = self.active_floor_id {
            let is_2d = self.viewport_mode == ViewportProjection::Plan2D;
            for r in &self.scene.rooms {
                let parent = r.parent_id.as_deref();
                // Architectural "peel back the onion" in 3D: every floor layer stays grounded on the real lot & foundation (`fl_site`)!
                // In 2D Plan mode, isolate the selected architectural floor cleanly without trees/lot cluttering the blueprint.
                let keep = if is_2d {
                    match fid.as_str() {
                        "fl_site" => matches!(parent, Some("fl_site") | Some("fl_exterior")),
                        other => parent == Some(other),
                    }
                } else {
                    match fid.as_str() {
                        "fl_site" => matches!(parent, Some("fl_site") | Some("fl_exterior")),
                        "fl_exterior" => matches!(parent, Some("fl_site") | Some("fl_exterior")),
                        "fl_framing" => matches!(parent, Some("fl_site") | Some("fl_framing")),
                        "fl_main" => matches!(parent, Some("fl_site") | Some("fl_lower") | Some("fl_main")),
                        "fl_lower" => matches!(parent, Some("fl_site") | Some("fl_lower")),
                        other => parent == Some(other) || parent == Some("fl_site"),
                    }
                };
                if !keep {
                    hidden.insert(r.id.clone());
                }
            }
        }
        hidden
    }

    pub fn toggle_run_domain(&mut self, domain: &str) {
        if !self.hidden_run_domains.remove(domain) {
            self.hidden_run_domains.insert(domain.to_string());
        }
    }

    pub fn isolate_floor(&mut self, floor_id: Option<String>) {
        self.active_floor_id = floor_id.clone();
        self.cam_pan_x = 0.0;
        self.cam_pan_y = 0.0;
        self.cam_target_world = None;
        self.cam_dist_override = None;
        self.active_viewpoint_id = None;
        self.cam_zoom = 1.08;
        self.status_line = match floor_id {
            None => "All levels".into(),
            Some(fid) => {
                let name = self
                    .scene
                    .floors
                    .iter()
                    .find(|f| f.id == fid)
                    .map(|f| f.name.as_str())
                    .unwrap_or(&fid);
                format!("{name}")
            }
        };
    }

    /// Curated inspection camera viewpoints for the current house, filtered to existing rooms/floors.
    pub fn camera_viewpoints(&self) -> Vec<CameraViewpoint> {
        let has_room = |rid: &str| self.scene.rooms.iter().any(|r| r.id == rid);
        let mut out = Vec::new();
        // Exterior hero perspectives
        if has_room("rm_exterior_shell") {
            out.push(CameraViewpoint {
                id: "vp_front",
                label: "Front",
                floor_id: None,
                anchor_bldg: [13.1, 2.0, 3.2],
                yaw_deg: -24.0,
                pitch_deg: 20.0,
                dist_m: 26.0,
            });
            out.push(CameraViewpoint {
                id: "vp_rear",
                label: "Rear",
                floor_id: None,
                anchor_bldg: [13.1, 7.2, 3.0],
                yaw_deg: 152.0,
                pitch_deg: 22.0,
                dist_m: 26.0,
            });
        }
        // Lower Level inspection viewpoints
        if has_room("rm_garage") {
            out.push(CameraViewpoint {
                id: "vp_breaker_wall",
                label: "Breaker Wall",
                floor_id: Some("fl_lower"),
                anchor_bldg: [0.35, 6.30, 1.35],
                yaw_deg: 64.0,
                pitch_deg: 26.0,
                dist_m: 4.3,
            });
        }
        if has_room("rm_service_room") {
            out.push(CameraViewpoint {
                id: "vp_service_room",
                label: "Service Room",
                floor_id: Some("fl_lower"),
                anchor_bldg: [16.3, 0.80, 1.15],
                yaw_deg: -112.0,
                pitch_deg: 50.0,
                dist_m: 5.4,
            });
        }
        if has_room("rm_under_stairs") {
            out.push(CameraViewpoint {
                id: "vp_network_rack",
                label: "12U Rack",
                floor_id: Some("fl_lower"),
                anchor_bldg: [7.80, 0.72, 1.52],
                yaw_deg: 90.0,
                pitch_deg: 8.0,
                dist_m: 2.2,
            });
        }
        if has_room("rm_bsmt_main") {
            out.push(CameraViewpoint {
                id: "vp_lower_living",
                label: "Lower TV",
                floor_id: Some("fl_lower"),
                anchor_bldg: [16.0, 6.95, 0.95],
                yaw_deg: -18.0,
                pitch_deg: 16.0,
                dist_m: 3.4,
            });
        }
        if has_room("rm_bsmt_suite") {
            out.push(CameraViewpoint {
                id: "vp_inlaw",
                label: "In-Law",
                floor_id: Some("fl_lower"),
                anchor_bldg: [20.5, 4.40, 1.20],
                yaw_deg: -56.0,
                pitch_deg: 42.0,
                dist_m: 6.4,
            });
        }
        // 1st Floor inspection viewpoints
        if has_room("rm_great_room") {
            out.push(CameraViewpoint {
                id: "vp_kitchen",
                label: "Kitchen",
                floor_id: Some("fl_main"),
                anchor_bldg: [16.7, 3.80, 4.15],
                yaw_deg: -54.0,
                pitch_deg: 38.0,
                dist_m: 6.2,
            });
            out.push(CameraViewpoint {
                id: "vp_living_tv",
                label: "Living TV",
                floor_id: Some("fl_main"),
                anchor_bldg: [9.4, 3.65, 4.30],
                yaw_deg: 64.0,
                pitch_deg: 30.0,
                dist_m: 5.8,
            });
        }
        if has_room("rm_main_bath") {
            out.push(CameraViewpoint {
                id: "vp_main_bath",
                label: "Main Bath",
                floor_id: Some("fl_main"),
                anchor_bldg: [24.4, 5.80, 4.10],
                yaw_deg: -42.0,
                pitch_deg: 46.0,
                dist_m: 4.8,
            });
        }
        if has_room("rm_laundry") {
            out.push(CameraViewpoint {
                id: "vp_laundry",
                label: "Laundry",
                floor_id: Some("fl_main"),
                anchor_bldg: [18.8, 4.85, 4.15],
                yaw_deg: 62.0,
                pitch_deg: 46.0,
                dist_m: 3.8,
            });
        }
        if has_room("rm_office") {
            out.push(CameraViewpoint {
                id: "vp_office",
                label: "Office",
                floor_id: Some("fl_main"),
                anchor_bldg: [19.9, 2.20, 4.20],
                yaw_deg: -32.0,
                pitch_deg: 44.0,
                dist_m: 5.2,
            });
        }
        if has_room("rm_main_suite") {
            out.push(CameraViewpoint {
                id: "vp_master",
                label: "Master",
                floor_id: Some("fl_main"),
                anchor_bldg: [23.9, 2.60, 4.20],
                yaw_deg: -35.0,
                pitch_deg: 42.0,
                dist_m: 6.0,
            });
        }
        if has_room("rm_hall_bath") {
            out.push(CameraViewpoint {
                id: "vp_west_wing",
                label: "West Wing",
                floor_id: Some("fl_main"),
                anchor_bldg: [5.0, 3.80, 4.20],
                yaw_deg: 30.0,
                pitch_deg: 46.0,
                dist_m: 8.2,
            });
        }
        out
    }

    pub fn apply_camera_viewpoint(&mut self, vp: &CameraViewpoint) {
        self.active_floor_id = vp.floor_id.map(|s| s.to_string());
        self.viewport_mode = ViewportProjection::Pbr3D;
        self.show_walls_layer = true;
        self.cam_yaw_deg = vp.yaw_deg;
        self.cam_pitch_deg = vp.pitch_deg;
        self.cam_zoom = 1.0;
        self.cam_pan_x = 0.0;
        self.cam_pan_y = 0.0;
        // Building Z-up (x, y, z) -> glTF Y-up (x, z, -y)
        self.cam_target_world = Some([vp.anchor_bldg[0], vp.anchor_bldg[2], -vp.anchor_bldg[1]]);
        self.cam_dist_override = Some(vp.dist_m);
        self.active_viewpoint_id = Some(vp.id.to_string());
        self.status_line = format!("Camera · {}", vp.label);
    }

    pub fn focus_asset(&mut self, asset_id: &str) {
        let Some(eq) = self.scene.equipment.iter().find(|e| e.asset.id == asset_id).cloned() else {
            return;
        };
        if let Some(ref rid) = eq.asset.room_id {
            self.hidden_rooms.remove(rid);
            if let Some(rm) = self.scene.rooms.iter().find(|r| &r.id == rid) {
                if let Some(ref fid) = rm.parent_id {
                    self.active_floor_id = Some(fid.clone());
                }
            }
        }
        self.select_asset(eq.asset.id.clone());
        let m = &eq.model;
        let max_dim = (m.size_x.max(m.size_y).max(m.size_z) as f32).clamp(0.45, 4.5);
        // Position camera in front of the asset's facing direction (front = +Z rotated by yaw_deg in glTF)
        let facing_yaw = m.yaw_deg as f32;
        self.viewport_mode = ViewportProjection::Pbr3D;
        self.cam_yaw_deg = facing_yaw + 22.0;
        self.cam_pitch_deg = if m.mount_type == "ceiling" { 52.0 } else { 32.0 };
        self.cam_zoom = 1.0;
        self.cam_pan_x = 0.0;
        self.cam_pan_y = 0.0;
        self.cam_target_world = Some([m.center_x as f32, m.center_z as f32, -(m.center_y as f32)]);
        self.cam_dist_override = Some((max_dim * 2.8 + 1.6).clamp(2.4, 8.5));
        self.active_viewpoint_id = None;
        self.status_line = format!("Inspecting {}", eq.asset.name);
    }

    pub fn focus_room(&mut self, room_id: &str) {
        self.hidden_rooms.remove(room_id);
        let rm_info = self
            .scene
            .rooms
            .iter()
            .find(|r| r.id == room_id)
            .map(|r| (r.name.clone(), r.parent_id.clone()));
        let Some((name, parent_id)) = rm_info else {
            return;
        };
        if let Some(fid) = parent_id {
            self.active_floor_id = Some(fid);
        }
        let geom = self
            .pbr_renderer
            .borrow()
            .as_ref()
            .and_then(|r| r.room_center_and_radius_gltf(room_id));
        if let Some((center, radius)) = geom {
            self.viewport_mode = ViewportProjection::Pbr3D;
            self.cam_yaw_deg = -32.0;
            self.cam_pitch_deg = 42.0;
            self.cam_zoom = 1.0;
            self.cam_pan_x = 0.0;
            self.cam_pan_y = 0.0;
            self.cam_target_world = Some(center);
            self.cam_dist_override = Some((radius * 2.1).clamp(3.6, 16.0));
            self.active_viewpoint_id = None;
            self.status_line = format!("Room · {name}");
        }
    }

    pub fn toggle_floor_collapse(&mut self, floor_id: String) {
        if !self.collapsed_floors.remove(&floor_id) {
            self.collapsed_floors.insert(floor_id);
        }
    }

    pub fn toggle_floor_visibility(&mut self, floor_id: String) {
        let floor_room_ids: Vec<String> = self
            .scene
            .rooms
            .iter()
            .filter(|r| r.parent_id.as_deref() == Some(floor_id.as_str()))
            .map(|r| r.id.clone())
            .collect();
        let all_hidden = !floor_room_ids.is_empty()
            && floor_room_ids.iter().all(|rid| self.hidden_rooms.contains(rid));
        for rid in floor_room_ids {
            if all_hidden {
                self.hidden_rooms.remove(&rid);
            } else {
                self.hidden_rooms.insert(rid);
            }
        }
    }

    pub fn toggle_room_visibility(&mut self, room_id: String) {
        if !self.hidden_rooms.remove(&room_id) {
            self.hidden_rooms.insert(room_id);
        }
    }

    pub fn toggle_room_collapse(&mut self, room_id: String) {
        if !self.collapsed_rooms.remove(&room_id) {
            self.collapsed_rooms.insert(room_id);
        }
    }

    pub fn active_house(&self) -> Option<&HouseProfile> {
        self.house_registry
            .houses
            .iter()
            .find(|h| h.id == self.house_registry.active_house_id)
    }

    pub fn active_house_label(&self) -> String {
        self.active_house()
            .map(|h| h.name.clone())
            .unwrap_or_else(|| self.cfg.active_project.label().to_string())
    }

    /// Switches active SQLite DB, Metal PBR assets directory, and live Axum LAN server
    /// to any house in `~/.config/sentinel-twin/houses.json`.
    pub fn switch_to_house(&mut self, house_id: &str) {
        let Some(house) = self
            .house_registry
            .houses
            .iter()
            .find(|h| h.id == house_id)
            .cloned()
        else {
            return;
        };

        let db = match ensure_house_initialized(&house) {
            Ok(p) => p,
            Err(e) => {
                self.status_line = format!("Failed to open house '{}': {e}", house.name);
                return;
            }
        };

        self.house_registry.active_house_id = house.id.clone();
        let _ = save_house_registry(&self.house_registry);

        self.cfg.active_project = if house.is_demo {
            ActiveProject::CalibrationDemo
        } else {
            ActiveProject::MyHouse
        };
        self.cfg.db_path = db;
        self.cfg.assets_dir = house.assets_dir();
        self.cfg.export_out = house
            .root_dir
            .join(format!("{}_release.stwin", house.id));

        if let Ok(mut guard) = self.cfg.server_target.lock() {
            guard.db_path = self.cfg.db_path.clone();
            guard.assets_dir = self.cfg.assets_dir.clone();
        }
        if let Some(ref mut r) = *self.pbr_renderer.borrow_mut() {
            r.clear_cache();
        }

        self.show_houses_popover = false;
        self.selected_asset_id = None;
        self.service_page = None;
        self.active_floor_id = None;
        self.collapsed_floors.clear();
        self.hidden_rooms.clear();
        self.blueprint_pages.clear();
        self.blueprint_pdfs.clear();
        self.active_blueprint_idx = 0;
        self.active_blueprint_page = 0;
        self.traced_walls.clear();
        self.trace_wall_start = None;
        self.reload_all();
        self.set_camera_preset(ViewportProjection::Pbr3D, -36.0, 28.0);
        self.status_line = format!("Switched to house '{}'", house.name);
    }

    pub fn create_and_switch_house(&mut self) {
        // Flush any active draft in the NewHouse fields before creating
        if let Some(field) = self.active_field {
            if matches!(field, ActiveTextField::NewHouseName | ActiveTextField::NewHouseAddress) {
                self.commit_active_field();
            }
        }
        let name = self.new_house_name.trim().to_string();
        let address = if self.new_house_address.trim().is_empty() {
            None
        } else {
            Some(self.new_house_address.trim().to_string())
        };
        let stories = self.new_house_stories;
        match create_new_house(&mut self.house_registry, &name, address, stories, None, None) {
            Ok(profile) => {
                self.new_house_name.clear();
                self.new_house_address.clear();
                self.switch_to_house(&profile.id);
                self.status_line = format!(
                    "Created house '{}' ({} stories) — scan rooms or import blueprints!",
                    profile.name, profile.stories
                );
            }
            Err(e) => self.status_line = format!("Create house error: {e}"),
        }
    }

    pub fn delete_house_by_id(&mut self, house_id: &str) {
        let was_active = self.house_registry.active_house_id == house_id;
        match delete_custom_house(&mut self.house_registry, house_id) {
            Ok(()) => {
                if was_active {
                    self.switch_to_house("my_house");
                }
                self.status_line = "Deleted house workspace".into();
            }
            Err(e) => self.status_line = e,
        }
    }

    /// Writes the embedded exact-scale 150 mm AprilTag 36h11 (IDs 00–09) PDF sheet and opens it
    /// in macOS Preview ready for ⌘P printing at 100% scale.
    pub fn open_printable_apriltags_pdf(&mut self) {
        const APRILTAG_PDF: &[u8] = include_bytes!("../../../docs/fiducials/sentinel_apriltag_36h11_150mm_ids_00_09.pdf");
        let out_dir = std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join("Downloads"))
            .unwrap_or_else(std::env::temp_dir);
        let _ = std::fs::create_dir_all(&out_dir);
        let out_path = out_dir.join("sentinel_apriltag_36h11_150mm_ids_00_09.pdf");
        match std::fs::write(&out_path, APRILTAG_PDF) {
            Ok(()) => {
                let _ = Command::new("open")
                    .args(["-a", "Preview", out_path.to_str().unwrap_or("")])
                    .spawn();
                self.status_line =
                    "Opened 150mm AprilTag 36h11 PDF in Preview — print at 100% Actual Size (⌘P)".into();
            }
            Err(e) => self.status_line = format!("Failed to export AprilTag PDF: {e}"),
        }
    }

    pub fn switch_project(&mut self, next: ActiveProject) {
        if self.cfg.active_project == next {
            return;
        }
        self.cfg.active_project = next;
        match next {
            ActiveProject::MyHouse => match init_real_house_workspace(&self.cfg.house_root) {
                Ok(db) => {
                    self.cfg.db_path = db;
                    self.cfg.assets_dir = self.cfg.house_root.clone();
                    self.cfg.export_out =
                        self.cfg.house_root.join("sentinel_house_release.stwin");
                }
                Err(e) => {
                    self.status_line = format!("Failed to init My House workspace: {e}");
                    return;
                }
            },
            ActiveProject::CalibrationDemo => {
                let db = self.cfg.demo_root.join("sentinel_twin_demo.sqlite");
                if !db.is_file() {
                    let _ = seed_synthetic_calibration_workbench(&self.cfg.demo_root);
                }
                self.cfg.db_path = db;
                self.cfg.assets_dir = self.cfg.demo_root.clone();
                self.cfg.export_out = self.cfg.demo_root.join("sentinel_release.stwin");
            }
        }

        if let Ok(home) = std::env::var("HOME") {
            let pref_dir = PathBuf::from(home).join(".config/sentinel-twin");
            let _ = std::fs::create_dir_all(&pref_dir);
            let _ = std::fs::write(
                pref_dir.join("project.txt"),
                if next == ActiveProject::MyHouse { "my_house" } else { "demo" },
            );
        }

        if let Ok(mut guard) = self.cfg.server_target.lock() {
            guard.db_path = self.cfg.db_path.clone();
            guard.assets_dir = self.cfg.assets_dir.clone();
        }
        if let Some(ref mut r) = *self.pbr_renderer.borrow_mut() {
            r.clear_cache();
        }

        self.selected_asset_id = None;
        self.service_page = None;
        self.active_floor_id = None;
        self.collapsed_floors.clear();
        self.hidden_rooms.clear();
        self.blueprint_pages.clear();
        self.active_blueprint_page = 0;
        self.active_blueprint_idx = 0;
        self.blueprint_preview_image = None;
        self.last_export = None;
        self.show_add_asset_drawer = false;
        self.reload_all();
        if let Some(first) = self.scene.equipment.first().map(|e| e.asset.id.clone()) {
            self.select_asset(first);
        }
        self.set_camera_preset(self.viewport_mode, -28.0, 36.0);
        self.status_line = format!(
            "Switched workspace → {} (LAN :{} & WebGL synced)",
            next.label(),
            self.cfg.server_port
        );
    }

    pub fn set_camera_preset(&mut self, mode: ViewportProjection, yaw: f32, pitch: f32) {
        self.viewport_mode = mode;
        self.cam_yaw_deg = yaw;
        self.cam_pitch_deg = pitch;
        self.cam_pan_x = 0.0;
        self.cam_pan_y = 0.0;
        self.cam_target_world = None;
        self.cam_dist_override = None;
        self.active_viewpoint_id = None;
        self.cam_zoom = 1.05;
    }

    pub fn hit_test_viewport(&mut self, pos: Point<Pixels>) -> bool {
        // 1. Check clickable 3D Camera Hotspots first (highest priority!)
        if self.show_cameras_layer {
            let cam_hits = self.camera_hit_targets.borrow();
            let matched = cam_hits
                .iter()
                .find(|h| h.screen_bounds.contains(&pos))
                .map(|h| h.viewpoint.clone());
            drop(cam_hits);
            if let Some(vp) = matched {
                self.apply_camera_viewpoint(&vp);
                return true;
            }
        }

        if self.viewport_mode == ViewportProjection::Pbr3D {
            let bounds_opt = *self.last_viewport_bounds.borrow();
            if let Some(bounds) = bounds_opt {
                let bw: f32 = bounds.size.width.into();
                let bh: f32 = bounds.size.height.into();
                if bw > 1.0 && bh > 1.0 {
                    let nx = (f32::from(pos.x) - f32::from(bounds.origin.x)) / bw;
                    let ny = (f32::from(pos.y) - f32::from(bounds.origin.y)) / bh;
                    let hidden = self.effective_hidden_rooms();
                    let hidden_assets = self.effective_hidden_assets();
                    let picked = self
                        .pbr_renderer
                        .borrow()
                        .as_ref()
                        .and_then(|r| r.pick_asset(&self.scene, &hidden, &hidden_assets, nx, ny));
                    if let Some(aid) = picked {
                        self.select_asset(aid);
                        return true;
                    }
                }
            }
            return false;
        }

        let targets = self.hit_targets.borrow();
        let mut best: Option<&ViewportHitTarget> = None;
        for t in targets.iter() {
            if t.screen_bounds.contains(&pos) {
                if best.map(|b| t.depth >= b.depth).unwrap_or(true) {
                    best = Some(t);
                }
            }
        }
        if let Some(hit) = best {
            let aid = hit.asset_id.clone();
            let is_ai = hit.is_pending_ai;
            drop(targets);
            if is_ai {
                self.workspace = StudioWorkspace::AiVision;
                self.status_line = "Opened pending AI detection for review".into();
            } else {
                self.select_asset(aid);
            }
            true
        } else {
            false
        }
    }

    pub fn set_theme(&mut self, theme_id: &str) {
        self.theme = theme_by_id(theme_id);
        save_persisted_theme(self.theme.id);
        self.status_line = format!("Theme set to {}", self.theme.name);
    }

    pub fn reload_all(&mut self) {
        match open_and_migrate(&self.cfg.db_path) {
            Ok(mut conn) => {
                if let Ok(s) = load_twin_scene(&mut conn, &self.cfg.assets_dir) {
                    self.scene = s;
                }
                if let Ok(d) = list_detections(&mut conn) {
                    self.detections = d;
                }
                if let Some(ref aid) = self.selected_asset_id {
                    self.service_page = load_asset_service_page(&mut conn, aid).ok();
                }
                self.outage_report =
                    simulate_power_outage(&mut conn, self.outage_backup_active).ok();
                self.valve_report =
                    trace_shutoff_valve_blast_radius(&mut conn, &self.selected_valve_id).ok();
            }
            Err(e) => {
                self.status_line = format!("Diesel DB error: {e}");
            }
        }

        self.library_assets = list_library_assets(&self.cfg.assets_dir);
        let repo_root = self
            .cfg
            .demo_root
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        let mut search_roots = vec![
            self.cfg.assets_dir.join("incoming_packages"),
            self.cfg.house_root.join("incoming_packages"),
            repo_root.join("raw-assets/captures"),
            repo_root.join("raw-assets"),
        ];
        search_roots.dedup();
        self.local_packages = scan_local_scpkg_bundles(&search_roots);
        let (tracks, pins) = load_outdoor_gps_overlays(&search_roots);
        self.gps_tracks = tracks;
        self.gps_pins = pins;
        self.available_events = load_seasonal_events(&self.cfg.assets_dir, &self.scene);
        self.refresh_scanned_plans();

        let mut pdfs: Vec<PathBuf> = Vec::new();
        for dir in [
            self.cfg.assets_dir.join("blueprints"),
            repo_root.join("raw-assets/blueprints"),
        ] {
            if let Ok(rd) = std::fs::read_dir(&dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.extension()
                        .and_then(|s| s.to_str())
                        .map(|s| s.eq_ignore_ascii_case("pdf"))
                        .unwrap_or(false)
                    {
                        if !pdfs.iter().any(|x| x.file_name() == p.file_name()) {
                            pdfs.push(p);
                        }
                    }
                }
            }
        }
        pdfs.sort();
        self.blueprint_pdfs = pdfs;
        if self.active_blueprint_idx >= self.blueprint_pdfs.len() {
            self.active_blueprint_idx = 0;
        }
        if self.blueprint_preview_image.is_none() && !self.blueprint_pdfs.is_empty() {
            let p = self.blueprint_pdfs[self.active_blueprint_idx].clone();
            let cache_root = self.cfg.assets_dir.join("blueprints").join(".pages");
            self.blueprint_pages = rasterize_pdf_all_pages(&p, &cache_root);
            self.active_blueprint_page = 0;
            self.blueprint_preview_image = self
                .blueprint_pages
                .first()
                .and_then(|pg| load_png_to_render_image(pg))
                .or_else(|| render_pdf_first_page_to_render_image(&p));
        }
    }

    pub fn select_asset(&mut self, asset_id: String) {
        self.selected_asset_id = Some(asset_id.clone());
        if let Ok(mut conn) = open_and_migrate(&self.cfg.db_path) {
            self.service_page = load_asset_service_page(&mut conn, &asset_id).ok();
        }
    }

    pub fn import_room_glb_via_dialog(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |weak, cx| {
            let Some(handle) = rfd::AsyncFileDialog::new()
                .set_title("Import Blender Room or House Shell (.glb)")
                .add_filter("glTF Binary (.glb)", &["glb"])
                .pick_file()
                .await
            else {
                return;
            };
            let path = handle.path().to_path_buf();
            let _ = weak.update(cx, |this, cx| {
                match open_and_migrate(&this.cfg.db_path).and_then(|mut conn| {
                    import_room_glb_file(&mut conn, &this.cfg.assets_dir, &path, None, None)
                }) {
                    Ok(room) => {
                        this.reload_all();
                        this.workspace = StudioWorkspace::SpatialRig;
                        this.set_camera_preset(ViewportProjection::Pbr3D, -28.0, 34.0);
                        this.status_line = format!("Imported Blender 3D room '{}' → live in Metal PBR", room.name);
                    }
                    Err(e) => this.status_line = format!("Room import failed: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn swap_selected_glb_via_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(asset_id) = self.selected_asset_id.clone() else {
            self.status_line = "Select an equipment asset first".into();
            return;
        };
        cx.spawn(async move |weak, cx| {
            let Some(handle) = rfd::AsyncFileDialog::new()
                .set_title("Swap Equipment Model with Blender / OEM .glb")
                .add_filter("glTF Binary (.glb)", &["glb"])
                .pick_file()
                .await
            else {
                return;
            };
            let path = handle.path().to_path_buf();
            let _ = weak.update(cx, |this, cx| {
                match open_and_migrate(&this.cfg.db_path).and_then(|mut conn| {
                    swap_equipment_glb_file(&mut conn, &this.cfg.assets_dir, &asset_id, &path)
                }) {
                    Ok(mdl) => {
                        this.reload_all();
                        this.status_line = format!("Swapped to Tier 3 Blender/OEM CAD ({})", mdl.glb_relative_path);
                    }
                    Err(e) => this.status_line = format!("GLB swap failed: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn crop_selected_from_obj_via_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(asset_id) = self.selected_asset_id.clone() else { return };
        cx.spawn(async move |weak, cx| {
            let Some(handle) = rfd::AsyncFileDialog::new()
                .set_title("Select LiDAR Scan Mesh (.obj) to Crop Equipment")
                .add_filter("Wavefront OBJ (.obj)", &["obj"])
                .pick_file()
                .await
            else {
                return;
            };
            let path = handle.path().to_path_buf();
            let _ = weak.update(cx, |this, cx| {
                match open_and_migrate(&this.cfg.db_path).and_then(|mut conn| {
                    crop_equipment_glb_from_obj(&mut conn, &this.cfg.assets_dir, &asset_id, &path, None, 0.08)
                }) {
                    Ok((mdl, tris)) => {
                        this.reload_all();
                        this.status_line = format!("Cropped {tris} triangles into Tier 2 mesh ({})", mdl.glb_relative_path);
                    }
                    Err(e) => this.status_line = format!("Scan crop failed: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn import_scpkg_folder_via_dialog(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |weak, cx| {
            let Some(handle) = rfd::AsyncFileDialog::new()
                .set_title("Select .scpkg Spatial Capture Folder from iPhone")
                .pick_folder()
                .await
            else {
                return;
            };
            let src_dir = handle.path().to_path_buf();
            let _ = weak.update(cx, |this, cx| {
                if !src_dir.join("manifest.json").is_file() {
                    this.status_line = "Selected folder is missing manifest.json".into();
                    cx.notify();
                    return;
                }
                let folder_name = src_dir.file_name().and_then(|s| s.to_str()).unwrap_or("imported.scpkg");
                let dest_dir = this.cfg.assets_dir.join("incoming_packages").join(folder_name);

                match copy_dir_recursive(&src_dir, &dest_dir) {
                    Ok(cnt) => {
                        this.reload_all();
                        this.status_line = format!("Imported {folder_name} ({cnt} files) — ready to Ingest");
                    }
                    Err(e) => this.status_line = format!("Import failed: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn import_blueprint_pdf_via_dialog(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |weak, cx| {
            let Some(handle) = rfd::AsyncFileDialog::new()
                .set_title("Import Architectural Blueprint PDF")
                .add_filter("PDF Document", &["pdf"])
                .pick_file()
                .await
            else {
                return;
            };
            let src = handle.path().to_path_buf();
            let _ = weak.update(cx, |this, cx| {
                let bp_dir = this.cfg.assets_dir.join("blueprints");
                let _ = std::fs::create_dir_all(&bp_dir);
                let fname = src.file_name().and_then(|s| s.to_str()).unwrap_or("blueprint.pdf");
                let dest = bp_dir.join(fname);
                match std::fs::copy(&src, &dest) {
                    Ok(_) => {
                        this.reload_all();
                        if let Some(idx) = this.blueprint_pdfs.iter().position(|p| p == &dest) {
                            this.select_blueprint_pdf(idx);
                        }
                    }
                    Err(e) => this.status_line = format!("Blueprint copy failed: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn ocr_breaker_panel_via_dialog(&mut self, cx: &mut Context<Self>) {
        let panel_asset_id = self.selected_asset_id.clone().or_else(|| {
            self.scene
                .equipment
                .iter()
                .find(|e| e.model.equipment_class == "electrical_panel")
                .map(|e| e.asset.id.clone())
        });
        let Some(panel_id) = panel_asset_id else {
            self.status_line = "Select or add an Electrical Panel asset first".into();
            return;
        };
        let cfg = self.build_vision_config(if self.vision_backend == "annotations" {
            Some("gemini")
        } else {
            None
        });
        let db_path = self.cfg.db_path.clone();

        cx.spawn(async move |weak, cx| {
            let Some(handle) = rfd::AsyncFileDialog::new()
                .set_title("Select Breaker Panel Directory Photo")
                .add_filter("Images", &["heic", "HEIC", "jpg", "jpeg", "png"])
                .pick_file()
                .await
            else {
                return;
            };
            let photo_path = handle.path().to_path_buf();
            let _ = weak.update(cx, |this, cx| {
                this.status_line = "Running Breaker Panel OCR…".into();
                cx.notify();
            });

            let result = cx
                .background_executor()
                .spawn(async move {
                    let rt = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .map_err(|e| format!("Runtime error: {e}"))?;
                    rt.block_on(async move {
                        let breakers = extract_panel_directory_from_photo(&cfg, &photo_path).await?;
                        let mut conn = open_and_migrate(&db_path)?;
                        let minted = mint_breaker_nodes_for_panel(&mut conn, &panel_id, &breakers)?;
                        Ok::<(usize, usize), String>((breakers.len(), minted))
                    })
                })
                .await;

            let _ = weak.update(cx, |this, cx| {
                match result {
                    Ok((parsed, minted)) => {
                        this.reload_all();
                        this.status_line = format!("Panel OCR parsed {parsed} breakers → minted {minted} circuits");
                    }
                    Err(e) => this.status_line = format!("Panel OCR failed: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn add_manual_equipment(&mut self, eq_class: &str) {
        let is_exterior_default = matches!(
            eq_class,
            "hvac_condenser" | "doorbell_camera" | "security_camera" | "seasonal_light" | "seasonal_decor" | "septic_tank" | "water_well" | "generator" | "landscape_tree"
        );
        // Pick the most intuitive room for the active view (active floor, selected asset's room, or exterior shell)
        let target_room = if let Some(ref fid) = self.active_floor_id {
            if fid == "fl_site" || fid == "fl_exterior" {
                self.scene.rooms.iter().find(|r| r.id == "rm_exterior_shell")
                    .or_else(|| self.scene.rooms.iter().find(|r| r.parent_id.as_deref() == Some(fid.as_str())))
            } else {
                self.selected_asset_id
                    .as_deref()
                    .and_then(|aid| self.scene.equipment.iter().find(|e| e.asset.id == aid))
                    .and_then(|e| e.asset.room_id.as_deref())
                    .and_then(|rid| self.scene.rooms.iter().find(|r| r.id == rid && r.parent_id.as_deref() == Some(fid.as_str())))
                    .or_else(|| self.scene.rooms.iter().find(|r| r.parent_id.as_deref() == Some(fid.as_str())))
            }
        } else if is_exterior_default {
            self.scene.rooms.iter().find(|r| r.id == "rm_exterior_shell")
        } else {
            self.selected_asset_id
                .as_deref()
                .and_then(|aid| self.scene.equipment.iter().find(|e| e.asset.id == aid))
                .and_then(|e| e.asset.room_id.as_deref())
                .and_then(|rid| self.scene.rooms.iter().find(|r| r.id == rid))
                .or_else(|| self.scene.rooms.iter().find(|r| r.id == "rm_great_room"))
                .or_else(|| self.scene.rooms.first())
        };
        let room_id = target_room.map(|r| r.id.clone());
        let center = if let Some(t_gltf) = self.cam_target_world {
            // Convert glTF Y-up [x, y, z] back to building Z-up [x, -z, y]
            [t_gltf[0] as f64, -t_gltf[2] as f64, (t_gltf[1] as f64).max(0.5)]
        } else if let Some(r) = target_room {
            [
                (r.bbox_min_x + r.bbox_max_x) * 0.5,
                (r.bbox_min_y + r.bbox_max_y) * 0.5,
                r.bbox_min_z + 1.4,
            ]
        } else {
            [13.0, 3.6, 4.2]
        };
        match open_and_migrate(&self.cfg.db_path).and_then(|mut conn| {
            mint_manual_equipment(&mut conn, &self.cfg.assets_dir, eq_class, room_id.as_deref(), center, None)
        }) {
            Ok(item) => {
                self.show_add_asset_drawer = false;
                self.reload_all();
                self.select_asset(item.asset.id.clone());
                self.viewport_tool = ViewportTool::Move;
                if eq_class == "landscape_tree" {
                    let _ = open_and_migrate(&self.cfg.db_path).and_then(|mut conn| {
                        sentinel_twin::tree_catalog::swap_tree_species(
                            &mut conn,
                            &self.cfg.assets_dir,
                            &item.asset.id,
                            "red_maple",
                            false,
                        )
                    });
                    self.reload_all();
                    self.select_asset(item.asset.id.clone());
                }
                self.status_line = format!("Added '{}' — drag in viewport to place or edit details on the right", item.asset.name);
            }
            Err(e) => self.status_line = format!("Add equipment failed: {e}"),
        }
    }

    pub fn change_tree_species(&mut self, asset_id: &str, species_id: &str, is_sapling: bool) {
        match open_and_migrate(&self.cfg.db_path).and_then(|mut conn| {
            sentinel_twin::tree_catalog::swap_tree_species(
                &mut conn,
                &self.cfg.assets_dir,
                asset_id,
                species_id,
                is_sapling,
            )
        }) {
            Ok(msg) => {
                self.reload_all();
                self.select_asset(asset_id.to_string());
                self.status_line = format!("Tree updated: {msg}");
            }
            Err(e) => self.status_line = format!("Tree species swap failed: {e}"),
        }
    }

    pub fn delete_selected_equipment(&mut self) {
        let Some(aid) = self.selected_asset_id.clone() else { return };
        match open_and_migrate(&self.cfg.db_path)
            .and_then(|mut conn| delete_equipment_asset(&mut conn, &aid))
        {
            Ok(()) => {
                self.selected_asset_id = None;
                self.service_page = None;
                self.reload_all();
                if let Some(first) = self.scene.equipment.first().map(|e| e.asset.id.clone()) {
                    self.select_asset(first);
                }
                self.status_line = format!("Removed asset {aid}");
            }
            Err(e) => self.status_line = format!("Delete failed: {e}"),
        }
    }

    pub fn rig_selected_model(
        &mut self,
        dx: f64,
        dy: f64,
        dz: f64,
        dw: f64,
        dd: f64,
        dh: f64,
        dyaw: f64,
    ) {
        let Some((asset_id, asset_name, mdl_id, mdl_tier, mdl_path, mdl_sha, mdl_elem_id, mdl_class, mdl_route, dom, prov_tier, new_x, new_y, new_z, new_w, new_d, new_h, new_yaw)) =
            self.service_page.as_ref().and_then(|page| {
                page.model_3d.as_ref().map(|mdl| {
                    (
                        page.asset.id.clone(),
                        page.asset.name.clone(),
                        mdl.id.clone(),
                        mdl.model_tier.clone(),
                        mdl.glb_relative_path.clone(),
                        mdl.glb_sha256.clone(),
                        mdl.spatial_element_id.clone().unwrap_or_default(),
                        mdl.equipment_class.clone(),
                        mdl.service_route.clone(),
                        page.asset.asset_category.clone(),
                        page.provenance.verification_tier.clone(),
                        mdl.center_x + dx,
                        mdl.center_y + dy,
                        (mdl.center_z + dz).max(0.05),
                        (mdl.size_x + dw).clamp(0.06, 6.0),
                        (mdl.size_y + dd).clamp(0.05, 6.0),
                        (mdl.size_z + dh).clamp(0.06, 4.5),
                        (mdl.yaw_deg + dyaw).rem_euclid(360.0),
                    )
                })
            })
        else {
            return;
        };
        if let Some(snap) = self.capture_asset_snapshot(&asset_id) {
            self.push_undo_snapshot(snap);
        }

        let new_sha = if mdl_tier == "parametric_procedural" {
            let glb_bytes = generate_procedural_equipment_glb(
                [new_w as f32, new_d as f32, new_h as f32],
                &EquipmentGlbMetadata {
                    physical_asset_id: asset_id.clone(),
                    spatial_element_id: mdl_elem_id,
                    equipment_class: mdl_class,
                    domain: dom,
                    name: asset_name.clone(),
                    service_route: mdl_route,
                    verification_tier: prov_tier,
                },
            );
            let sha = sha256_hex(&glb_bytes);
            let _ = std::fs::write(self.cfg.assets_dir.join(&mdl_path), &glb_bytes);
            sha
        } else {
            mdl_sha
        };

        if let Ok(mut conn) = open_and_migrate(&self.cfg.db_path) {
            let _ = diesel::update(
                equipment_3d_models::table.filter(equipment_3d_models::id.eq(&mdl_id)),
            )
            .set((
                equipment_3d_models::center_x.eq(new_x),
                equipment_3d_models::center_y.eq(new_y),
                equipment_3d_models::center_z.eq(new_z),
                equipment_3d_models::size_x.eq(new_w),
                equipment_3d_models::size_y.eq(new_d),
                equipment_3d_models::size_z.eq(new_h),
                equipment_3d_models::yaw_deg.eq(new_yaw),
                equipment_3d_models::glb_sha256.eq(new_sha),
                equipment_3d_models::updated_at.eq(now_utc()),
            ))
            .execute(&mut conn);
        }

        self.status_line = format!(
            "Updated {} → ({:.2}, {:.2}, {:.2}) m · {:.0}°",
            asset_name, new_x, new_y, new_z, new_yaw
        );
        self.reload_all();
    }

    pub fn approve_detection(&mut self, det_id: String) {
        if let Ok(mut conn) = open_and_migrate(&self.cfg.db_path) {
            let input = ApproveDetectionInput {
                gemini_api_key: if self.gemini_api_key.trim().is_empty() {
                    None
                } else {
                    Some(self.gemini_api_key.trim().to_string())
                },
                ..Default::default()
            };
            match approve_detection_and_mint_model(&mut conn, &self.cfg.assets_dir, &det_id, input) {
                Ok(minted) => {
                    self.status_line = format!("Added / updated 3D model '{}'", minted.asset.name);
                    if let Some(ref mut r) = *self.pbr_renderer.borrow_mut() {
                        r.clear_cache();
                    }
                    self.reload_all();
                    self.select_asset(minted.asset.id);
                    self.workspace = StudioWorkspace::SpatialRig;
                }
                Err(e) => self.status_line = format!("Approve failed: {e}"),
            }
        }
    }

    pub fn approve_all_high_confidence(&mut self, min_conf: f64) {
        let ids: Vec<String> = self
            .detections
            .iter()
            .filter(|d| d.review_status == "pending_review" && d.confidence >= min_conf)
            .map(|d| d.id.clone())
            .collect();
        if ids.is_empty() {
            self.status_line = format!("No pending detections ≥ {:.0}% confidence", min_conf * 100.0);
            return;
        }
        let mut ok_cnt = 0usize;
        if let Ok(mut conn) = open_and_migrate(&self.cfg.db_path) {
            for id in ids {
                let input = ApproveDetectionInput {
                    gemini_api_key: if self.gemini_api_key.trim().is_empty() {
                        None
                    } else {
                        Some(self.gemini_api_key.trim().to_string())
                    },
                    ..Default::default()
                };
                if approve_detection_and_mint_model(&mut conn, &self.cfg.assets_dir, &id, input).is_ok() {
                    ok_cnt += 1;
                }
            }
        }
        if let Some(ref mut r) = *self.pbr_renderer.borrow_mut() {
            r.clear_cache();
        }
        self.reload_all();
        self.status_line = format!("Batch approved & minted {} high-confidence asset(s)", ok_cnt);
    }

    pub fn reject_det(&mut self, det_id: String) {
        if let Ok(mut conn) = open_and_migrate(&self.cfg.db_path) {
            let _ = reject_detection(&mut conn, &det_id);
            self.status_line = format!("Dismissed detection {det_id}");
            self.reload_all();
        }
    }

    pub fn toggle_outage_backup(&mut self, backup_active: bool) {
        self.outage_backup_active = backup_active;
        if let Ok(mut conn) = open_and_migrate(&self.cfg.db_path) {
            if let Ok(rep) = simulate_power_outage(&mut conn, backup_active) {
                self.status_line = format!(
                    "Outage simulation: {} protected, {} offline",
                    rep.protected_nodes.len(),
                    rep.offline_nodes.len()
                );
                self.outage_report = Some(rep);
            }
        }
    }

    pub fn run_valve_trace(&mut self, valve_id: String) {
        self.selected_valve_id = valve_id.clone();
        if let Ok(mut conn) = open_and_migrate(&self.cfg.db_path) {
            if let Ok(rep) = trace_shutoff_valve_blast_radius(&mut conn, &valve_id) {
                self.status_line = format!(
                    "Closing '{}' isolates {} downstream asset(s)",
                    rep.valve_label,
                    rep.isolated_downstream.len()
                );
                self.valve_report = Some(rep);
            }
        }
    }

    pub fn mint_selected_route(&mut self) {
        if self.scene.equipment.len() < 2 {
            self.status_line = "Need at least 2 assets to connect".into();
            return;
        }
        let src = &self.scene.equipment[self.route_src_idx % self.scene.equipment.len()];
        let dst = &self.scene.equipment[self.route_dst_idx % self.scene.equipment.len()];
        if src.asset.id == dst.asset.id {
            self.status_line = "Choose two different assets".into();
            return;
        }
        let domain = ROUTE_DOMAINS[self.route_domain_idx % ROUTE_DOMAINS.len()].to_string();
        let edge_type = ROUTE_EDGE_TYPES[self.route_edge_type_idx % ROUTE_EDGE_TYPES.len()].to_string();

        if let Ok(mut conn) = open_and_migrate(&self.cfg.db_path) {
            match create_orthogonal_system_route(
                &mut conn,
                CreateSystemRouteInput {
                    source_asset_id: src.asset.id.clone(),
                    target_asset_id: dst.asset.id.clone(),
                    domain: domain.clone(),
                    edge_type: edge_type.clone(),
                    label_notes: Some("Authored in Sentinel Studio".into()),
                    route_ceiling_z: None,
                    waypoints: None,
                },
            ) {
                Ok(_) => {
                    self.status_line = format!("Connected {} → {} ({})", src.asset.name, dst.asset.name, domain);
                    self.reload_all();
                }
                Err(e) => self.status_line = format!("Route error: {e}"),
            }
        }
    }

    pub fn run_registration_diagnostics(&mut self) {
        self.recompute_blueprint_sim2();

        let arkit_tags = vec![
            [0.002, 1.450, -0.005],
            [4.196, 1.448, -0.004],
            [4.195, 1.452, -3.397],
            [0.004, 1.451, -3.402],
        ];
        let bldg_tags = vec![
            [0.000, 0.000, 1.450],
            [4.200, 0.000, 1.450],
            [4.200, 3.400, 1.450],
            [0.000, 3.400, 1.450],
        ];
        self.se3_result = fit_session_se3_kabsch(&arkit_tags, &bldg_tags).ok();
    }

    pub fn library_thumbnail(&self, item: &LibraryAssetItem) -> Option<Arc<RenderImage>> {
        if let Some(cached) = self.library_thumbs.borrow().get(&item.id) {
            return cached.clone();
        }
        let img_opt = item.thumb_relative_path.as_deref().and_then(|rel| {
            let full = self.cfg.assets_dir.join(rel);
            if full.is_file() {
                load_png_to_render_image(&full)
            } else {
                None
            }
        });
        self.library_thumbs
            .borrow_mut()
            .insert(item.id.clone(), img_opt.clone());
        img_opt
    }

    pub fn place_library_asset_now(&mut self, item_id: String) {
        let target_room = self.active_floor_id.as_deref().and_then(|fid| {
            self.scene
                .rooms
                .iter()
                .find(|r| r.parent_id.as_deref() == Some(fid))
                .map(|r| r.id.clone())
        });
        match open_and_migrate(&self.cfg.db_path).and_then(|mut conn| {
            place_library_asset_in_scene(&mut conn, &self.cfg.assets_dir, &item_id, target_room, None)
        }) {
            Ok(placed) => {
                if let Some(ref mut r) = *self.pbr_renderer.borrow_mut() {
                    r.clear_cache();
                }
                self.show_add_asset_drawer = false;
                self.workspace = StudioWorkspace::SpatialRig;
                self.viewport_tool = ViewportTool::Move;
                self.reload_all();
                self.select_asset(placed.asset.id);
                self.status_line = format!(
                    "Placed '{}' at true scale ({:.0}×{:.0}×{:.0} in) — drag or arrow-nudge in Move mode",
                    placed.asset.name,
                    placed.model.size_x * 39.3701,
                    placed.model.size_y * 39.3701,
                    placed.model.size_z * 39.3701
                );
            }
            Err(e) => self.status_line = format!("Place library asset failed: {e}"),
        }
    }

    pub fn delete_library_asset_now(&mut self, item_id: String) {
        match delete_library_asset(&self.cfg.assets_dir, &item_id) {
            Ok(()) => {
                self.library_thumbs.borrow_mut().remove(&item_id);
                self.reload_all();
                self.status_line = format!("Removed '{item_id}' from Asset Library");
            }
            Err(e) => self.status_line = format!("Delete library asset failed: {e}"),
        }
    }

    pub fn import_object_to_library_via_dialog(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |weak, cx| {
            let Some(handle) = rfd::AsyncFileDialog::new()
                .set_title("Add 3D Object (.usdz, .glb, .obj) to Sentinel Asset Library")
                .add_filter("3D Models", &["usdz", "glb", "gltf", "obj"])
                .pick_file()
                .await
            else {
                return;
            };
            let path = handle.path().to_path_buf();
            let _ = weak.update(cx, |this, cx| {
                match import_model_file_into_library(
                    &path,
                    &this.cfg.assets_dir,
                    None,
                    "seasonal_decor",
                ) {
                    Ok(item) => {
                        this.reload_all();
                        this.status_line = format!(
                            "Added '{}' ({:.0}×{:.0}×{:.0} in) to Asset Library",
                            item.name,
                            item.width_m * 39.3701,
                            item.depth_m * 39.3701,
                            item.height_m * 39.3701
                        );
                    }
                    Err(e) => this.status_line = format!("Import to library failed: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn verify_package(&mut self, pkg_path: PathBuf) {
        match verify_scpkg_checksums(&pkg_path) {
            Ok((ok, bad)) => {
                let msg = format!(
                    "SHA-256 {}: {} verified, {} failed",
                    pkg_path.file_name().and_then(|s| s.to_str()).unwrap_or("pkg"),
                    ok,
                    bad
                );
                self.last_pkg_verify = Some(msg.clone());
                self.status_line = msg;
            }
            Err(e) => {
                let msg = format!("Checksum error: {e}");
                self.last_pkg_verify = Some(msg.clone());
                self.status_line = msg;
            }
        }
    }

    pub fn ingest_package_now(&mut self, pkg_path: PathBuf) {
        self.sync_pipeline_config();
        let target_opt = self.cfg.server_target.lock().ok().map(|g| g.clone());
        if let Some(target) = target_opt {
            spawn_background_ingest_job(target, pkg_path, 8);
            self.status_line = "Started non-blocking AI pipeline in background…".into();
        } else {
            self.status_line = "Could not lock server target for background ingest".into();
        }
    }

    pub fn run_stwin_export(&mut self) {
        if let Ok(mut conn) = open_and_migrate(&self.cfg.db_path) {
            match export_stwin_bundle(&mut conn, &self.cfg.assets_dir, &self.cfg.export_out) {
                Ok(m) => {
                    let comp_note = m
                        .compression
                        .as_ref()
                        .map(|c| format!(" · meshopt -{:.0}%", c.saved_pct))
                        .unwrap_or_default();
                    self.status_line = format!(
                        "Exported {} ({} rooms, {} models{})",
                        m.release_id, m.room_count, m.equipment_count, comp_note
                    );
                    self.last_export = Some(m);
                }
                Err(e) => self.status_line = format!("Export failed: {e}"),
            }
        }
    }

    fn effective_sentinel_token(&self) -> Option<String> {
        let t = self.sentinel_api_token.trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
        std::env::var("SENTINEL_API_TOKEN")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    pub fn test_sentinel_connection_now(&mut self) {
        self.commit_active_field();
        let url = self.sentinel_core_url.clone();
        let token = self.effective_sentinel_token();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build();
        match rt {
            Ok(rt) => {
                let res = rt.block_on(test_sentinel_connection(&url, token.as_deref()));
                self.status_line = if res.ok {
                    format!("✓ {}", res.summary)
                } else {
                    format!("✕ {}", res.summary)
                };
                self.sentinel_conn_check = Some(res);
            }
            Err(e) => {
                self.status_line = format!("Runtime error: {e}");
            }
        }
    }

    pub fn push_stwin_to_sentinel_now(&mut self, cx: &mut Context<Self>) {
        self.commit_active_field();
        if self
            .sentinel_push_state
            .lock()
            .map(|s| s.active)
            .unwrap_or(false)
        {
            return;
        }
        self.run_stwin_export();
        let bundle = self.cfg.export_out.clone();
        let url = self.sentinel_core_url.clone();
        let token = self.effective_sentinel_token();
        let release_id = self
            .last_export
            .as_ref()
            .map(|m| m.release_id.clone())
            .unwrap_or_else(|| "bundle".into());

        let shared = self.sentinel_push_state.clone();
        if let Ok(mut st) = shared.lock() {
            *st = PushProgressState {
                active: true,
                completed: 0,
                total: 0,
                current_file: "Preparing .stwin manifest…".into(),
                ok: None,
                summary: format!("Pushing {release_id} → {url}…"),
            };
        }
        self.status_line = format!("Pushing {release_id} → {url}…");

        let worker_state = shared.clone();
        let worker_url = url.clone();
        let worker_rid = release_id.clone();
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            let res = match rt {
                Ok(rt) => rt.block_on(push_stwin_bundle_with_progress(
                    &bundle,
                    &worker_url,
                    token.as_deref(),
                    |done, total, rel| {
                        if let Ok(mut st) = worker_state.lock() {
                            st.completed = done;
                            st.total = total;
                            st.current_file = rel.to_string();
                            st.summary = format!("Uploading {done}/{total} · {rel}");
                        }
                    },
                )),
                Err(e) => Err(format!("Runtime error: {e}")),
            };
            if let Ok(mut st) = worker_state.lock() {
                st.active = false;
                match res {
                    Ok(cnt) => {
                        st.completed = cnt;
                        st.total = cnt;
                        st.ok = Some(true);
                        st.current_file.clear();
                        st.summary = format!("Pushed {worker_rid} ({cnt} verified files) → {worker_url}");
                    }
                    Err(e) => {
                        st.ok = Some(false);
                        st.summary = format!("Push failed: {e}");
                    }
                }
            }
        });

        // Poll background upload state every 60ms on GPUI executor so the progress bar animates smoothly without freezing UI
        let poll_state = shared;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(60))
                .await;
            let snap = poll_state.lock().map(|s| s.clone()).unwrap_or_default();
            let keep_going = snap.active;
            let update_res = this.update(cx, |view, cx| {
                if !snap.summary.is_empty() {
                    view.status_line = snap.summary.clone();
                }
                cx.notify();
            });
            if update_res.is_err() || !keep_going {
                break;
            }
        })
        .detach();
    }

    pub fn open_threejs_preview(&mut self) {
        let url = format!("http://127.0.0.1:{}", self.cfg.server_port);
        match Command::new("open").arg(&url).spawn() {
            Ok(_) => self.status_line = format!("Opened WebGL 3D preview at {url}"),
            Err(e) => self.status_line = format!("Failed to open browser: {e}"),
        }
    }

    pub fn outage_status_sets(&self) -> (HashSet<String>, HashSet<String>) {
        let mut offline = HashSet::new();
        let mut protected = HashSet::new();
        if let Some(ref rep) = self.outage_report {
            for n in &rep.offline_nodes {
                if let Some(ref aid) = n.physical_asset_id {
                    offline.insert(aid.clone());
                }
            }
            for n in &rep.protected_nodes {
                if let Some(ref aid) = n.physical_asset_id {
                    protected.insert(aid.clone());
                }
            }
        }
        (offline, protected)
    }

    pub fn pending_detection_count(&self) -> usize {
        self.detections
            .iter()
            .filter(|d| d.review_status == "pending_review")
            .count()
    }
}

fn load_user_settings() -> PersistedUserSettings {
    if let Ok(home) = std::env::var("HOME") {
        let p = PathBuf::from(home).join(".config/sentinel-twin/config.json");
        if let Ok(txt) = std::fs::read_to_string(p) {
            if let Ok(parsed) = serde_json::from_str::<PersistedUserSettings>(&txt) {
                return parsed;
            }
        }
    }
    PersistedUserSettings::default()
}

fn load_png_to_render_image(png_path: &Path) -> Option<Arc<RenderImage>> {
    let dyn_img = image::open(png_path).ok()?;
    let mut rgba = dyn_img.to_rgba8();
    // Swap RGBA -> BGRA for GPUI Metal atlas
    for px in rgba.pixels_mut() {
        px.0.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(smallvec![Frame::new(rgba)])))
}

/// Rasterizes all pages of a multi-page architectural/civil PDF into cached PNG sheets using `pdftoppm`.
fn rasterize_pdf_all_pages(pdf_path: &Path, cache_root: &Path) -> Vec<PathBuf> {
    let stem = pdf_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("sheet");
    let out_dir = cache_root.join(stem);
    let _ = std::fs::create_dir_all(&out_dir);

    let collect_pages = |dir: &Path| -> Vec<PathBuf> {
        let mut pages: Vec<PathBuf> = std::fs::read_dir(dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .and_then(|s| s.to_str())
                    .map(|s| s.eq_ignore_ascii_case("png"))
                    .unwrap_or(false)
            })
            .collect();
        pages.sort();
        pages
    };

    let existing = collect_pages(&out_dir);
    if !existing.is_empty() {
        return existing;
    }

    let prefix = out_dir.join("page");
    let pdftoppm_bins = ["/opt/homebrew/bin/pdftoppm", "/usr/local/bin/pdftoppm", "pdftoppm"];
    for bin in pdftoppm_bins {
        if let Ok(out) = Command::new(bin)
            .args(["-png", "-r", "130"])
            .arg(pdf_path)
            .arg(&prefix)
            .output()
        {
            if out.status.success() {
                let pages = collect_pages(&out_dir);
                if !pages.is_empty() {
                    return pages;
                }
            }
        }
    }
    Vec::new()
}

/// Fallback: renders page 1 of any architectural Blueprint PDF to a BGRA `RenderImage` using macOS QuickLook (`qlmanage`).
fn render_pdf_first_page_to_render_image(pdf_path: &Path) -> Option<Arc<RenderImage>> {
    let tmp_dir = std::env::temp_dir().join("sentinel_bp_thumbs");
    let _ = std::fs::create_dir_all(&tmp_dir);
    let _ = Command::new("/usr/bin/qlmanage")
        .args(["-t", "-s", "1600", "-o"])
        .arg(&tmp_dir)
        .arg(pdf_path)
        .output()
        .ok()?;
    let fname = pdf_path.file_name()?.to_str()?;
    let png_path = tmp_dir.join(format!("{fname}.png"));
    load_png_to_render_image(&png_path)
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<usize, String> {
    std::fs::create_dir_all(dst).map_err(|e| format!("mkdir {}: {e}", dst.display()))?;
    let mut count = 0usize;
    for entry in std::fs::read_dir(src).map_err(|e| e.to_string())?.flatten() {
        let sp = entry.path();
        let dp = dst.join(entry.file_name());
        if sp.is_dir() {
            count += copy_dir_recursive(&sp, &dp)?;
        } else {
            std::fs::copy(&sp, &dp).map_err(|e| format!("copy {}: {e}", sp.display()))?;
            count += 1;
        }
    }
    Ok(count)
}

/// Converts WGS84 `(lat, lon)` to canonical Building Z-up meters `(x, y, z)`
/// anchored on `SENTINEL_GPS_REF_LAT` / `SENTINEL_GPS_REF_LON` (or generic default origin).
pub fn gps_lat_lon_to_bldg_xy(lat: f64, lon: f64) -> [f32; 3] {
    let ref_lat: f64 = std::env::var("SENTINEL_GPS_REF_LAT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(40.0);
    let ref_lon: f64 = std::env::var("SENTINEL_GPS_REF_LON")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(-75.0);
    let cos_lat = ref_lat.to_radians().cos();
    let east_m = (lon - ref_lon) * 111_320.0 * cos_lat;
    let north_m = (lat - ref_lat) * 111_132.0;
    let bx = east_m as f32;
    let by = north_m as f32;
    // Approximate terrain grade Z so pins sit cleanly above the lawn
    let bz = (2.6 + (by * -0.025).clamp(-1.0, 0.8)).clamp(1.2, 3.8);
    [bx, by, bz]
}

/// Loads all outdoor `.scpkg` GPS breadcrumb tracks (`outdoor/gps_track.geojson`) and
/// dropped waypoint pins (`outdoor/waypoints.json` or `annotations.json`) from capture search roots.
pub fn load_outdoor_gps_overlays(search_roots: &[PathBuf]) -> (Vec<GpsTrackOverlay>, Vec<GpsPinOverlay>) {
    let mut tracks: Vec<GpsTrackOverlay> = Vec::new();
    let mut pins: Vec<GpsPinOverlay> = Vec::new();
    let mut seen_pkgs: HashSet<String> = HashSet::new();

    for root in search_roots {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let pkg_dir = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if !pkg_dir.is_dir() || !name.ends_with(".scpkg") {
                continue;
            }
            if !seen_pkgs.insert(name.clone()) {
                continue;
            }
            let pkg_id = name.trim_end_matches(".scpkg").to_string();

            // 1. Parse outdoor/gps_track.geojson
            let geo_path = pkg_dir.join("outdoor/gps_track.geojson");
            if let Ok(raw) = std::fs::read_to_string(&geo_path) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                    if let Some(features) = v.get("features").and_then(|f| f.as_array()) {
                        let mut pts: Vec<[f32; 3]> = Vec::new();
                        for feat in features {
                            let geom = feat.get("geometry");
                            let gtype = geom.and_then(|g| g.get("type")).and_then(|s| s.as_str());
                            if gtype == Some("LineString") {
                                if let Some(coords) = geom.and_then(|g| g.get("coordinates")).and_then(|c| c.as_array()) {
                                    for c in coords {
                                        if let (Some(lon), Some(lat)) = (
                                            c.get(0).and_then(|x| x.as_f64()),
                                            c.get(1).and_then(|y| y.as_f64()),
                                        ) {
                                            let p = gps_lat_lon_to_bldg_xy(lat, lon);
                                            if p[0].abs() < 80.0 && p[1].abs() < 80.0 {
                                                pts.push(p);
                                            }
                                        }
                                    }
                                }
                            } else if gtype == Some("Point") {
                                if let Some(coords) = geom.and_then(|g| g.get("coordinates")).and_then(|c| c.as_array()) {
                                    if let (Some(lon), Some(lat)) = (
                                        coords.get(0).and_then(|x| x.as_f64()),
                                        coords.get(1).and_then(|y| y.as_f64()),
                                    ) {
                                        let p = gps_lat_lon_to_bldg_xy(lat, lon);
                                        if p[0].abs() < 80.0 && p[1].abs() < 80.0 {
                                            let label = feat
                                                .get("properties")
                                                .and_then(|pr| pr.get("label"))
                                                .and_then(|s| s.as_str())
                                                .unwrap_or("GPS Pin")
                                                .to_string();
                                            let layer = feat
                                                .get("properties")
                                                .and_then(|pr| pr.get("layer"))
                                                .and_then(|s| s.as_str())
                                                .unwrap_or("environmental")
                                                .to_string();
                                            let notes = feat
                                                .get("properties")
                                                .and_then(|pr| pr.get("notes"))
                                                .and_then(|s| s.as_str())
                                                .map(String::from);
                                            let frame_id = feat
                                                .get("properties")
                                                .and_then(|pr| pr.get("frame_id"))
                                                .and_then(|s| s.as_str());
                                            let photo_path = frame_id.and_then(|fid| {
                                                let heic = pkg_dir.join(format!("frames/{fid}.heic"));
                                                let jpg = pkg_dir.join(format!("frames/{fid}.jpg"));
                                                if heic.is_file() {
                                                    Some(heic)
                                                } else if jpg.is_file() {
                                                    Some(jpg)
                                                } else {
                                                    None
                                                }
                                            });
                                            pins.push(GpsPinOverlay {
                                                package_id: pkg_id.clone(),
                                                label,
                                                layer,
                                                notes,
                                                pos_bldg: p,
                                                lat,
                                                lon,
                                                photo_path,
                                            });
                                        }
                                    }
                                }
                            }
                        }
                        if pts.len() >= 2 {
                            tracks.push(GpsTrackOverlay {
                                package_id: pkg_id.clone(),
                                points_bldg: pts,
                            });
                        }
                    }
                }
            }
        }
    }
    (tracks, pins)
}

/// Loads declarative 3D Seasonal Events & Santa Tracker paths from exported `.stwin/graph/events.json`,
/// `specs/events.json`, or synthesizes defaults matching the current scene.
pub fn load_seasonal_events(assets_dir: &Path, scene: &TwinSceneResponse) -> Vec<SeasonalEventSpec> {
    let candidates = [
        assets_dir.join("specs/events.json"),
        assets_dir.join("sentinel_release.stwin/graph/events.json"),
        assets_dir
            .parent()
            .map(|p| p.join("sentinel_release.stwin/graph/events.json"))
            .unwrap_or_default(),
    ];
    for c in candidates {
        if let Ok(raw) = std::fs::read_to_string(&c) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(arr) = v.get("events") {
                    if let Ok(parsed) = serde_json::from_value::<Vec<SeasonalEventSpec>>(arr.clone()) {
                        if !parsed.is_empty() {
                            return parsed;
                        }
                    }
                }
            }
        }
    }

    // Fallback built-in Santa Roof Landing & Yard Visit scaled cleanly to scene rooms
    let mut cx = 13.4_f32;
    let mut cy = 5.3_f32;
    let mut roof_z = 8.0_f32;
    for r in &scene.rooms {
        if r.id == "rm_great_room" {
            cx = ((r.bbox_min_x + r.bbox_max_x) * 0.5) as f32;
            cy = ((r.bbox_min_y + r.bbox_max_y) * 0.5) as f32;
            roof_z = (r.bbox_max_z as f32) + 2.35;
        }
    }
    vec![
        SeasonalEventSpec {
            event_id: "evt_santa_roof_landing".into(),
            title: "Santa's Roof Landing".into(),
            subtitle: "Sleigh & Rudolph land on the roof ridge, deliver gifts, and blast off!".into(),
            season: "winter_holiday".into(),
            duration_s: 18.0,
            night_recommended: true,
            camera_preset: Some(EventCameraPreset {
                target_bldg_z_up: [cx, cy - 1.5, roof_z - 1.2],
                yaw_deg: 32.0,
                pitch_deg: 24.0,
                dist_m: 32.0,
            }),
            actors: vec![EventActorSpec {
                actor_id: "santa_sleigh_primary".into(),
                label: "Santa's Sleigh & Rudolph".into(),
                catalog_id: "santa_sleigh_team".into(),
                glb_relative_path: "models/catalog/santa_sleigh_team.glb".into(),
                scale: 1.0,
                trail_color_hex: Some("#FFD76A".into()),
                keyframes: vec![
                    EventKeyframeSpec { t_s: 0.0,  pos_bldg_z_up: [cx + 34.0, cy + 22.0, roof_z + 18.0], yaw_deg: 215.0, pitch_deg: -10.0, roll_deg: -14.0, action: Some("approach".into()) },
                    EventKeyframeSpec { t_s: 3.2,  pos_bldg_z_up: [cx + 16.0, cy - 14.0, roof_z + 10.5], yaw_deg: 255.0, pitch_deg: -8.0,  roll_deg: -22.0, action: Some("bank".into()) },
                    EventKeyframeSpec { t_s: 6.0,  pos_bldg_z_up: [cx - 8.0,  cy - 12.0, roof_z + 5.2],  yaw_deg: 35.0,  pitch_deg: -6.0,  roll_deg: -16.0, action: Some("final_approach".into()) },
                    EventKeyframeSpec { t_s: 8.0,  pos_bldg_z_up: [cx - 1.5,  cy,        roof_z + 0.15], yaw_deg: 90.0,  pitch_deg: 4.0,   roll_deg: 0.0,   action: Some("touchdown".into()) },
                    EventKeyframeSpec { t_s: 11.8, pos_bldg_z_up: [cx + 0.8,  cy,        roof_z + 0.12], yaw_deg: 90.0,  pitch_deg: 0.0,   roll_deg: 0.0,   action: Some("deliver_gifts".into()) },
                    EventKeyframeSpec { t_s: 13.6, pos_bldg_z_up: [cx + 11.0, cy - 4.0,  roof_z + 4.8],  yaw_deg: 110.0, pitch_deg: 22.0,  roll_deg: 8.0,   action: Some("takeoff".into()) },
                    EventKeyframeSpec { t_s: 18.0, pos_bldg_z_up: [cx + 38.0, cy - 26.0, roof_z + 24.0], yaw_deg: 130.0, pitch_deg: 28.0,  roll_deg: 14.0,  action: Some("depart".into()) },
                ],
            }],
        },
        SeasonalEventSpec {
            event_id: "evt_santa_yard_landing".into(),
            title: "Santa's Front Yard Visit".into(),
            subtitle: "Sleigh lands gently on the front lawn by the oak & dogwood!".into(),
            season: "winter_holiday".into(),
            duration_s: 16.0,
            night_recommended: true,
            camera_preset: Some(EventCameraPreset {
                target_bldg_z_up: [cx - 2.0, -7.0, 4.0],
                yaw_deg: 22.0,
                pitch_deg: 20.0,
                dist_m: 26.0,
            }),
            actors: vec![EventActorSpec {
                actor_id: "santa_sleigh_yard".into(),
                label: "Santa's Sleigh & Rudolph".into(),
                catalog_id: "santa_sleigh_team".into(),
                glb_relative_path: "models/catalog/santa_sleigh_team.glb".into(),
                scale: 1.0,
                trail_color_hex: Some("#FFD76A".into()),
                keyframes: vec![
                    EventKeyframeSpec { t_s: 0.0,  pos_bldg_z_up: [cx - 30.0, -22.0, 16.5], yaw_deg: 62.0, pitch_deg: -12.0, roll_deg: 12.0, action: Some("approach".into()) },
                    EventKeyframeSpec { t_s: 4.2,  pos_bldg_z_up: [cx - 12.0, -12.0, 6.2],  yaw_deg: 78.0, pitch_deg: -6.0,  roll_deg: 6.0,  action: Some("final_approach".into()) },
                    EventKeyframeSpec { t_s: 6.5,  pos_bldg_z_up: [cx - 4.0,  -9.2,  2.9],  yaw_deg: 85.0, pitch_deg: 3.0,   roll_deg: 0.0,  action: Some("touchdown".into()) },
                    EventKeyframeSpec { t_s: 10.5, pos_bldg_z_up: [cx - 2.4,  -8.9,  2.9],  yaw_deg: 85.0, pitch_deg: 0.0,   roll_deg: 0.0,  action: Some("deliver_gifts".into()) },
                    EventKeyframeSpec { t_s: 12.6, pos_bldg_z_up: [cx + 9.0,  -6.0,  8.6],  yaw_deg: 72.0, pitch_deg: 24.0,  roll_deg: -10.0, action: Some("takeoff".into()) },
                    EventKeyframeSpec { t_s: 16.0, pos_bldg_z_up: [cx + 32.0,  8.0,  26.0], yaw_deg: 55.0, pitch_deg: 28.0,  roll_deg: -12.0, action: Some("depart".into()) },
                ],
            }],
        },
    ]
}

fn lerp_angle_deg(a: f32, b: f32, u: f32) -> f32 {
    let mut diff = (b - a) % 360.0;
    if diff > 180.0 {
        diff -= 360.0;
    } else if diff < -180.0 {
        diff += 360.0;
    }
    a + diff * u
}

fn sample_actor_pose_at(actor: &EventActorSpec, t_s: f32) -> Option<([f32; 3], f32, f32, f32)> {
    let kfs = &actor.keyframes;
    if kfs.is_empty() {
        return None;
    }
    if t_s <= kfs[0].t_s {
        let k = &kfs[0];
        return Some((k.pos_bldg_z_up, k.yaw_deg, k.pitch_deg, k.roll_deg));
    }
    if t_s >= kfs[kfs.len() - 1].t_s {
        let k = &kfs[kfs.len() - 1];
        return Some((k.pos_bldg_z_up, k.yaw_deg, k.pitch_deg, k.roll_deg));
    }
    for w in kfs.windows(2) {
        if t_s >= w[0].t_s && t_s <= w[1].t_s {
            let span = (w[1].t_s - w[0].t_s).max(1e-4);
            let raw_u = ((t_s - w[0].t_s) / span).clamp(0.0, 1.0);
            // Smoothstep easing for graceful swoops & soft roof touchdowns
            let u = raw_u * raw_u * (3.0 - 2.0 * raw_u);
            let pos = [
                w[0].pos_bldg_z_up[0] + (w[1].pos_bldg_z_up[0] - w[0].pos_bldg_z_up[0]) * u,
                w[0].pos_bldg_z_up[1] + (w[1].pos_bldg_z_up[1] - w[0].pos_bldg_z_up[1]) * u,
                w[0].pos_bldg_z_up[2] + (w[1].pos_bldg_z_up[2] - w[0].pos_bldg_z_up[2]) * u,
            ];
            let yaw = lerp_angle_deg(w[0].yaw_deg, w[1].yaw_deg, u);
            let pitch = w[0].pitch_deg + (w[1].pitch_deg - w[0].pitch_deg) * u;
            let roll = w[0].roll_deg + (w[1].roll_deg - w[0].roll_deg) * u;
            return Some((pos, yaw, pitch, roll));
        }
    }
    None
}

pub fn sample_event_actors_at(
    event: &SeasonalEventSpec,
    t_s: f32,
) -> Vec<crate::pbr_renderer::DynamicEventActorRender> {
    let mut out = Vec::new();
    for actor in &event.actors {
        let Some((pos, yaw, pitch, roll)) = sample_actor_pose_at(actor, t_s) else {
            continue;
        };
        // Sample trailing 3.6 seconds of stardust ribbon behind the actor
        let mut trail: Vec<[f32; 3]> = Vec::new();
        let trail_start = (t_s - 3.6).max(0.0);
        let steps = 18;
        for i in 0..=steps {
            let st = trail_start + (t_s - trail_start) * (i as f32 / steps as f32);
            if let Some((tp, _, _, _)) = sample_actor_pose_at(actor, st) {
                trail.push(tp);
            }
        }
        let trail_hex = actor
            .trail_color_hex
            .as_deref()
            .and_then(|s| u32::from_str_radix(s.trim_start_matches('#'), 16).ok())
            .unwrap_or(0xFFD76A);
        out.push(crate::pbr_renderer::DynamicEventActorRender {
            glb_relative_path: actor.glb_relative_path.clone(),
            pos_bldg_z_up: pos,
            yaw_deg: yaw,
            pitch_deg: pitch,
            roll_deg: roll,
            scale: actor.scale,
            trail_points_bldg_z_up: trail,
            trail_color_hex: trail_hex,
        });
    }
    out
}

impl SentinelStudioView {
    pub fn refresh_scanned_plans(&mut self) {
        let mut out: Vec<PathBuf> = Vec::new();
        for dir in [
            self.cfg.assets_dir.join("plans"),
            self.cfg.house_root.join("plans"),
        ] {
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for e in entries.flatten() {
                    let p = e.path();
                    if p.is_file() {
                        let ext = p
                            .extension()
                            .and_then(|s| s.to_str())
                            .map(|s| s.to_lowercase())
                            .unwrap_or_default();
                        if matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "heic") {
                            if !out.contains(&p) {
                                out.push(p);
                            }
                        }
                    }
                }
            }
        }
        out.sort();
        out.reverse();
        self.scanned_plan_files = out;
    }

    pub fn load_scanned_plan_image(&mut self, path: PathBuf) {
        if let Some(img) = load_png_to_render_image(&path) {
            self.blueprint_preview_image = Some(img);
            self.blueprint_tool_mode = BlueprintToolMode::GardenBed;
            self.draft_garden_bed_pts.clear();
            let fname = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("plan");
            self.status_line = format!(
                "Loaded scanned plan '{fname}' — click corners on the plan to trace garden beds"
            );
        } else {
            self.status_line = format!("Could not decode plan image: {}", path.display());
        }
    }

    pub fn add_garden_bed_point(&mut self, norm_xy: [f64; 2]) {
        self.draft_garden_bed_pts.push(norm_xy);
        self.status_line = format!(
            "Garden bed vertex #{} added — click 'Finish Bed' once outlined",
            self.draft_garden_bed_pts.len()
        );
    }

    pub fn finish_draft_garden_bed(&mut self) {
        if self.draft_garden_bed_pts.len() < 3 {
            self.status_line = "Click at least 3 corners to outline a garden bed".into();
            return;
        }
        let idx = self.traced_garden_beds.len() + 1;
        let pts = std::mem::take(&mut self.draft_garden_bed_pts);
        self.traced_garden_beds.push(TracedGardenBed {
            id: format!("bed_{idx}"),
            label: format!("Garden Bed #{idx}"),
            points_norm: pts,
            plant_notes: "Perennials & native shrubs (traced from garden plan)".into(),
        });
        self.status_line = format!(
            "Saved Garden Bed #{idx} — click 'Mint Beds to 3D' to place into the yard"
        );
    }

    pub fn mint_garden_beds_to_3d(&mut self) {
        if self.traced_garden_beds.is_empty() {
            self.status_line = "Trace at least one garden bed first".into();
            return;
        }
        let Ok(mut conn) = open_and_migrate(&self.cfg.db_path) else {
            self.status_line = "DB unavailable".into();
            return;
        };
        let mut minted = 0usize;
        for bed in &self.traced_garden_beds {
            let n = bed.points_norm.len().max(1) as f64;
            let avg_u: f64 = bed.points_norm.iter().map(|p| p[0]).sum::<f64>() / n;
            let avg_v: f64 = bed.points_norm.iter().map(|p| p[1]).sum::<f64>() / n;
            let min_u = bed.points_norm.iter().map(|p| p[0]).fold(1.0_f64, f64::min);
            let max_u = bed.points_norm.iter().map(|p| p[0]).fold(0.0_f64, f64::max);
            let min_v = bed.points_norm.iter().map(|p| p[1]).fold(1.0_f64, f64::min);
            let max_v = bed.points_norm.iter().map(|p| p[1]).fold(0.0_f64, f64::max);

            // Map normalized plan coords onto the yard bounds (-24..34 m X, -18..18 m Y)
            let cx = -22.0 + avg_u * 54.0;
            let cy = 16.0 - avg_v * 34.0;
            let _sx = ((max_u - min_u) * 54.0).clamp(1.2, 16.0);
            let _sy = ((max_v - min_v) * 34.0).clamp(1.0, 12.0);
            let cz = 2.65;

            let room_id = self
                .scene
                .rooms
                .iter()
                .find(|r| r.id == "rm_site_terrain")
                .map(|r| r.id.clone())
                .or_else(|| self.scene.rooms.first().map(|r| r.id.clone()))
                .unwrap_or_else(|| "rm_site_terrain".to_string());

            if mint_manual_equipment(
                &mut conn,
                &self.cfg.assets_dir,
                "garden_bed",
                Some(&bed.label),
                [cx, cy, cz],
                Some(room_id),
            )
            .is_ok()
            {
                minted += 1;
            }
        }
        self.reload_all();
        self.status_line = format!("Minted {minted} garden bed(s) straight into the 3D yard!");
    }

    /// Drops a new selectable, removable 4-season botanical tree asset at Building Z-up `(x, y)`.
    pub fn drop_tree_at_pointer(&mut self, pos: Point<Pixels>) {
        let Some(bounds) = *self.last_viewport_bounds.borrow() else {
            return;
        };
        let bw: f32 = bounds.size.width.into();
        let bh: f32 = bounds.size.height.into();
        if bw < 2.0 || bh < 2.0 {
            return;
        }
        let nx = (f32::from(pos.x) - f32::from(bounds.origin.x)) / bw;
        let ny = (f32::from(pos.y) - f32::from(bounds.origin.y)) / bh;
        let hit = self
            .pbr_renderer
            .borrow()
            .as_ref()
            .and_then(|r| r.ray_intersect_horizontal_plane_bldg(nx, ny, 2.5));
        if let Some([hx, hy, _]) = hit {
            let sp = self.drop_tree_species.clone();
            let sap = self.drop_tree_sapling;
            self.drop_tree_at_bldg_xy(hx as f64, hy as f64, &sp, sap, None);
        }
    }

    pub fn drop_tree_at_bldg_xy(
        &mut self,
        bx: f64,
        by: f64,
        species_id: &str,
        is_sapling: bool,
        custom_label: Option<&str>,
    ) {
        let sp = sentinel_twin::tree_catalog::lookup_tree_species(species_id)
            .unwrap_or(&sentinel_twin::tree_catalog::TREE_SPECIES[0]);
        let sz = if is_sapling {
            sp.sapling_size_m
        } else {
            sp.mature_size_m
        };
        let label = custom_label
            .map(|s| s.to_string())
            .unwrap_or_else(|| {
                if is_sapling {
                    format!("{} Sapling", sp.display_name)
                } else {
                    format!("{} Tree", sp.display_name)
                }
            });
        // Approximate terrain ground Z cleanly
        let ground_z = (2.60 - (by + 10.0) * 0.025).clamp(1.2, 3.3);
        let cz = ground_z + (sz[2] as f64) * 0.48;
        let Ok(mut conn) = open_and_migrate(&self.cfg.db_path) else {
            self.status_line = "DB unavailable".into();
            return;
        };
        let room_id = self
            .scene
            .rooms
            .iter()
            .find(|r| r.id == "rm_site_terrain")
            .map(|r| r.id.clone())
            .or_else(|| self.scene.rooms.first().map(|r| r.id.clone()))
            .unwrap_or_else(|| "rm_site_terrain".to_string());

        match mint_manual_equipment(
            &mut conn,
            &self.cfg.assets_dir,
            "landscape_tree",
            Some(&label),
            [bx, by, cz],
            Some(room_id),
        ) {
            Ok(item) => {
                let new_id = item.asset.id.clone();
                let _ = sentinel_twin::tree_catalog::swap_tree_species(
                    &mut conn,
                    &self.cfg.assets_dir,
                    &new_id,
                    sp.id,
                    is_sapling,
                );
                self.reload_all();
                self.select_asset(new_id);
                self.status_line = format!(
                    "Planted '{label}' at ({bx:.1}, {by:.1}) — drag with Move tool anytime"
                );
            }
            Err(e) => {
                self.status_line = format!("Failed to plant tree: {e}");
            }
        }
    }

    /// Pulls wall/wiring overlay edits back from Sentinel Core into Studio's workspace.
    pub fn pull_sentinel_core_now(&mut self) {
        let url = self.sentinel_core_url.trim().to_string();
        let tok = self.sentinel_api_token.trim().to_string();
        let assets_dir = self.cfg.assets_dir.clone();
        let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
            Ok(r) => r,
            Err(e) => {
                self.status_line = format!("Runtime error: {e}");
                return;
            }
        };
        match rt.block_on(pull_sentinel_core_edits(
            &url,
            if tok.is_empty() { None } else { Some(tok.as_str()) },
            &assets_dir,
        )) {
            Ok(rep) => {
                self.status_line = rep.summary.clone();
                self.sentinel_pull_report = Some(rep);
            }
            Err(e) => {
                self.status_line = format!("Pull from Sentinel Core failed: {e}");
            }
        }
    }

    pub fn active_event(&self) -> Option<&SeasonalEventSpec> {
        let id = self.active_event_id.as_deref()?;
        self.available_events.iter().find(|e| e.event_id == id)
    }

    pub fn activate_event(&mut self, event_id: Option<String>, cx: &mut Context<Self>) {
        self.active_event_id = event_id.clone();
        self.event_playing = false;
        self.event_time_s = 0.0;
        if let Some(ev) = self.active_event().cloned() {
            if ev.night_recommended {
                self.night_mode = true;
            }
            match ev.season.as_str() {
                "winter_holiday" => self.seasonal_mode = SeasonalFilterMode::Winter,
                "autumn" => self.seasonal_mode = SeasonalFilterMode::Autumn,
                "spring" => self.seasonal_mode = SeasonalFilterMode::Spring,
                "summer" => self.seasonal_mode = SeasonalFilterMode::Summer,
                _ => {}
            }
            if let Some(cam) = ev.camera_preset {
                self.cam_target_world = Some([
                    cam.target_bldg_z_up[0],
                    cam.target_bldg_z_up[2],
                    -cam.target_bldg_z_up[1],
                ]);
                self.cam_yaw_deg = cam.yaw_deg;
                self.cam_pitch_deg = cam.pitch_deg;
                self.cam_dist_override = Some(cam.dist_m);
                self.cam_zoom = 1.0;
                self.cam_pan_x = 0.0;
                self.cam_pan_y = 0.0;
            }
            self.event_playing = true;
            self.status_line = format!("Playing event: {} — tap Export Clip to save MP4!", ev.title);
            self.spawn_event_playback_loop(cx);
        } else {
            self.status_line = "Event overlay closed".into();
        }
    }

    pub fn toggle_event_playback(&mut self, cx: &mut Context<Self>) {
        if self.active_event_id.is_none() {
            if let Some(first) = self.available_events.first().map(|e| e.event_id.clone()) {
                self.activate_event(Some(first), cx);
                return;
            }
            return;
        }
        self.event_playing = !self.event_playing;
        if self.event_playing {
            self.spawn_event_playback_loop(cx);
        }
    }

    fn spawn_event_playback_loop(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(50))
                    .await;
                let keep_going = this
                    .update(cx, |view, cx| {
                        if !view.event_playing {
                            return false;
                        }
                        let dur = view
                            .active_event()
                            .map(|e| e.duration_s.max(2.0))
                            .unwrap_or(16.0);
                        view.event_time_s += 0.08;
                        if view.event_time_s > dur {
                            view.event_time_s = 0.0;
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    /// Exports the active seasonal event (e.g. Santa Roof Landing) as a real playable 1280x720
    /// Metal PBR video clip (`~/Desktop/Sentinel_<event_id>.mp4` via ffmpeg, or PNG sequence fallback).
    pub fn export_active_event_clip(&mut self, cx: &mut Context<Self>) {
        let Some(ev) = self.active_event().cloned() else {
            self.status_line = "Select an event (like Santa Roof Landing) first".into();
            return;
        };
        if self.event_clip_busy {
            return;
        }
        self.event_clip_busy = true;
        self.event_playing = false;
        self.status_line = format!("Rendering '{}' 3D video clip to Desktop…", ev.title);

        let scene = self.scene.clone();
        let assets_dir = self.cfg.assets_dir.clone();
        let theme = self.theme;
        let hidden_rooms = self.hidden_rooms.clone();
        let hidden_assets = self.effective_hidden_assets();
        let show_walls = true;
        let night_mode = ev.night_recommended || self.night_mode;
        let foliage_season = self.seasonal_mode.foliage_season_key().to_string();
        let cam_yaw = self.cam_yaw_deg;
        let cam_pitch = self.cam_pitch_deg;
        let cam_zoom = self.cam_zoom;
        let cam_target = self.cam_target_world;
        let cam_dist = self.cam_dist_override;

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut renderer = MetalPbrRenderer::new()?;
                    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
                    let desktop = PathBuf::from(&home).join("Desktop");
                    let frames_dir = std::env::temp_dir().join(format!("sentinel_clip_{}", ev.event_id));
                    let _ = std::fs::remove_dir_all(&frames_dir);
                    std::fs::create_dir_all(&frames_dir).map_err(|e| e.to_string())?;

                    let fps = 15u32;
                    let total_frames = ((ev.duration_s.clamp(6.0, 20.0)) * (fps as f32)).round() as u32;
                    let empty_set: HashSet<String> = HashSet::new();

                    for fi in 0..total_frames {
                        let t_s = (fi as f32 / (total_frames.max(1) as f32)) * ev.duration_s;
                        let dyn_actors = sample_event_actors_at(&ev, t_s);
                        let opts = crate::pbr_renderer::PbrRenderOptions {
                            width: 1280,
                            height: 720,
                            camera: crate::pbr_renderer::PbrCameraParams {
                                yaw_deg: cam_yaw + (fi as f32 * 0.06),
                                pitch_deg: cam_pitch,
                                zoom: cam_zoom,
                                pan_x: 0.0,
                                pan_y: 0.0,
                                target_world_gltf: cam_target,
                                dist_override: cam_dist,
                            },
                            orthographic: false,
                            theme,
                            selected_asset_id: None,
                            show_walls,
                            show_connections: false,
                            hidden_run_domains: &empty_set,
                            show_outage_overlay: false,
                            offline_assets: &empty_set,
                            protected_assets: &empty_set,
                            hidden_rooms: &hidden_rooms,
                            hidden_assets: &hidden_assets,
                            night_mode,
                            frame_full_site: true,
                            foliage_season: &foliage_season,
                            sun_hour: None,
                            dynamic_actors: &dyn_actors,
                        };
                        let frame_path = frames_dir.join(format!("frame_{fi:04}.png"));
                        renderer.render_scene_to_png(&scene, &assets_dir, &opts, &frame_path)?;
                    }

                    let out_mp4 = desktop.join(format!("Sentinel_{}.mp4", ev.event_id));
                    let ffmpeg_ok = Command::new("ffmpeg")
                        .args([
                            "-y",
                            "-framerate",
                            &fps.to_string(),
                            "-i",
                            &frames_dir.join("frame_%04d.png").to_string_lossy(),
                            "-c:v",
                            "libx264",
                            "-pix_fmt",
                            "yuv420p",
                            "-crf",
                            "20",
                        ])
                        .arg(&out_mp4)
                        .output()
                        .map(|o| o.status.success())
                        .unwrap_or(false);

                    if ffmpeg_ok {
                        let _ = std::fs::remove_dir_all(&frames_dir);
                        Ok::<String, String>(out_mp4.to_string_lossy().to_string())
                    } else {
                        Ok::<String, String>(frames_dir.to_string_lossy().to_string())
                    }
                })
                .await;

            let _ = this.update(cx, |view, cx| {
                view.event_clip_busy = false;
                match result {
                    Ok(path) => {
                        view.last_clip_path = Some(path.clone());
                        view.status_line = format!("Saved clip → {path}");
                    }
                    Err(e) => {
                        view.status_line = format!("Clip export error: {e}");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
