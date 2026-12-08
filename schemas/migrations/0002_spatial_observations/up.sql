-- Diesel-compatible SQLite migration 0002: Spatial Registration, Persistent Observations & Relocalization
-- Depends on 0001_digital_twin_core (spatial_elements, physical_assets, media_documents, provenance_records).
PRAGMA foreign_keys = ON;

-- 1. Permanent Coordinate Reference Frames & Versioned Inter-Frame Transforms
--    Supports all 8 frames: wgs84, property, building, floor:<id>, blueprint:<doc_id>, arkit:<session_id>, camera_*, gltf
CREATE TABLE coordinate_frames (
    id TEXT PRIMARY KEY NOT NULL,            -- e.g. 'wgs84', 'property', 'building', 'floor:fl_01', 'blueprint:doc_plan_01', 'arkit:sess_20261210_01'
    frame_type TEXT NOT NULL CHECK (frame_type IN (
        'wgs84', 'property', 'building', 'floor', 'blueprint', 'arkit_session', 'camera_arkit', 'camera_cv', 'gltf'
    )),
    parent_frame_id TEXT REFERENCES coordinate_frames(id) ON DELETE RESTRICT,
    units TEXT NOT NULL DEFAULT 'meters',    -- meters, degrees, pixels
    handedness TEXT NOT NULL DEFAULT 'right',
    up_axis TEXT NOT NULL DEFAULT '+Z',      -- '+Z', '+Y', '-Y', 'ellipsoidal'
    geodetic_origin_lat_deg REAL,            -- Populated on 'property' / 'building' anchor
    geodetic_origin_lon_deg REAL,
    geodetic_origin_alt_m REAL,
    true_north_azimuth_deg REAL,             -- Clockwise angle from Project North (+Y) to True North
    description TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);

CREATE TABLE coordinate_transforms (
    id TEXT PRIMARY KEY NOT NULL,
    from_frame_id TEXT NOT NULL REFERENCES coordinate_frames(id) ON DELETE CASCADE,
    to_frame_id TEXT NOT NULL REFERENCES coordinate_frames(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL DEFAULT 1,
    is_active INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0, 1)),
    transform_kind TEXT NOT NULL CHECK (transform_kind IN ('se3_rigid', 'sim3_similarity', 'sim2_blueprint', 'geodetic_enu', 'fixed_axis_swap')),
    -- Row-major 4x4 homogeneous matrix stored as JSON array of 16 floats
    matrix_4x4_json TEXT NOT NULL,
    scale_factor REAL NOT NULL DEFAULT 1.0,
    registration_method TEXT NOT NULL,       -- kabsch_svd, umeyama_sim2, icp_point_to_plane, surveyed_datum, worldmap_reloc, analytical
    pos_uncertainty_m REAL,
    rot_uncertainty_deg REAL,
    loocv_rmse_mm REAL,                      -- Leave-one-out cross-validation error on control points
    geometry_revision TEXT NOT NULL DEFAULT 'v0.0.0',
    verification_status TEXT NOT NULL DEFAULT 'unverified' CHECK (verification_status IN (
        'geographically_estimated', 'visually_registered', 'sensor_tracked',
        'manually_registered', 'physically_verified', 'unresolved'
    )),
    notes TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);

CREATE INDEX idx_coord_transforms_pair ON coordinate_transforms(from_frame_id, to_frame_id, is_active);

-- 2. Surveyed Reference Points & Permanent Architectural Control Points
CREATE TABLE spatial_control_points (
    id TEXT PRIMARY KEY NOT NULL,            -- e.g. 'cp_bldg_sw_foundation', 'cp_fl01_kit_win01_tl'
    name TEXT NOT NULL,
    tier TEXT NOT NULL CHECK (tier IN ('tier1_structural', 'tier2_architectural_corner', 'tier3_survey_monument', 'tier4_fiducial_tag')),
    spatial_element_id TEXT REFERENCES spatial_elements(id) ON DELETE SET NULL,
    floor_id TEXT REFERENCES spatial_elements(id) ON DELETE SET NULL,
    room_id TEXT REFERENCES spatial_elements(id) ON DELETE SET NULL,
    -- Canonical Building Frame Z-up coordinates (meters)
    building_x REAL NOT NULL,
    building_y REAL NOT NULL,
    building_z REAL NOT NULL,
    -- Optional surveyed WGS84 coordinates (for property/exterior control points)
    wgs84_lat_deg REAL,
    wgs84_lon_deg REAL,
    wgs84_alt_m REAL,
    pos_uncertainty_mm REAL NOT NULL,
    fiducial_family TEXT,                    -- e.g. 'apriltag_36h11'
    fiducial_tag_id INTEGER,
    fiducial_size_m REAL,
    provenance_id TEXT NOT NULL REFERENCES provenance_records(id),
    notes TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);

-- 3. Persistent ARWorldMaps for Cross-Session iOS Relocalization
CREATE TABLE world_maps (
    id TEXT PRIMARY KEY NOT NULL,            -- e.g. 'wm_fl01_v01'
    zone_code TEXT NOT NULL,                 -- fl00, fl01, fl02, ext
    floor_id TEXT REFERENCES spatial_elements(id) ON DELETE SET NULL,
    nas_relative_path TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    source_frame_id TEXT NOT NULL REFERENCES coordinate_frames(id),
    active_transform_id TEXT REFERENCES coordinate_transforms(id) ON DELETE SET NULL,
    feature_count INTEGER,
    anchor_count INTEGER,
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'superseded', 'archived')),
    captured_at TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);

-- 4. Capture Sessions (Sentinel Capture .scpkg OR Historical Photo Import Batches)
CREATE TABLE capture_sessions (
    id TEXT PRIMARY KEY NOT NULL,
    package_id TEXT UNIQUE,
    capture_mode TEXT NOT NULL CHECK (capture_mode IN ('arkit_spatial', 'roomplan_structure', 'historical_import', 'external_lidar')),
    session_frame_id TEXT REFERENCES coordinate_frames(id) ON DELETE SET NULL,
    relocalized_worldmap_id TEXT REFERENCES world_maps(id) ON DELETE SET NULL,
    zone_hint TEXT,
    device_make TEXT,
    device_model TEXT,
    os_version TEXT,
    app_version TEXT,
    nas_package_path TEXT NOT NULL,
    package_manifest_sha256 TEXT NOT NULL,
    started_at TEXT NOT NULL,
    ended_at TEXT,
    notes TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);

-- 5. Immutable Raw Spatial Observations (Raw sensor measurements NEVER overwritten by re-registration!)
CREATE TABLE spatial_observations (
    id TEXT PRIMARY KEY NOT NULL,            -- Permanent observation ID (e.g. 'obs_20261210_fl01_0001')
    capture_session_id TEXT NOT NULL REFERENCES capture_sessions(id) ON DELETE RESTRICT,
    media_document_id TEXT REFERENCES media_documents(id) ON DELETE SET NULL,
    observation_kind TEXT NOT NULL CHECK (observation_kind IN (
        'pose_synced_photo', 'historical_photo', 'lidar_depth_frame', 'roomplan_scan', 'physical_measurement'
    )),
    captured_at TEXT NOT NULL,               -- Exact original acquisition timestamp (ISO-8601)
    arkit_monotonic_ts_s REAL,
    -- Raw original media & depth artifacts (immutable on NAS)
    image_nas_path TEXT NOT NULL,
    image_sha256 TEXT NOT NULL,
    image_width INTEGER NOT NULL,
    image_height INTEGER NOT NULL,
    exif_orientation INTEGER NOT NULL DEFAULT 1,
    depth_nas_path TEXT,
    depth_sha256 TEXT,
    confidence_nas_path TEXT,
    -- Raw camera & lens metadata
    camera_make TEXT,
    camera_model TEXT,
    lens_model TEXT,
    focal_length_mm REAL,
    focal_length_35mm_equiv REAL,
    -- Raw per-frame intrinsics (from ARFrame or EXIF initial estimate)
    raw_fx REAL,
    raw_fy REAL,
    raw_cx REAL,
    raw_cy REAL,
    raw_intrinsics_source TEXT CHECK (raw_intrinsics_source IN ('arkit_frame', 'exif_estimated', 'calibrated_lab', 'unknown')),
    -- Raw ARKit session pose (if captured by Sentinel Capture; NULL for historical photos)
    raw_session_frame_id TEXT REFERENCES coordinate_frames(id) ON DELETE SET NULL,
    raw_pose_convention TEXT CHECK (raw_pose_convention IN ('arkit_cam_to_arkit_world', 'cv_cam_to_building', NULL)),
    raw_camera_to_session_4x4_json TEXT,
    raw_tracking_state TEXT,
    raw_world_mapping_status TEXT,
    -- Raw GPS & heading prior (weak initial evidence only — NEVER authoritative indoors!)
    raw_gps_lat_deg REAL,
    raw_gps_lon_deg REAL,
    raw_gps_alt_m REAL,
    raw_gps_horiz_acc_m REAL,
    raw_gps_vert_acc_m REAL,
    raw_heading_deg REAL,
    raw_heading_acc_deg REAL,
    raw_exif_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);

CREATE INDEX idx_observations_session ON spatial_observations(capture_session_id);
CREATE INDEX idx_observations_captured_at ON spatial_observations(captured_at DESC);

-- 6. Versioned Derived Spatial Registrations (Multiple algorithm revisions can coexist non-destructively!)
CREATE TABLE observation_registrations (
    id TEXT PRIMARY KEY NOT NULL,
    observation_id TEXT NOT NULL REFERENCES spatial_observations(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL DEFAULT 1,
    is_active INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0, 1)),
    -- Target canonical coordinate frame (normally 'building')
    reference_frame_id TEXT NOT NULL DEFAULT 'building' REFERENCES coordinate_frames(id),
    geometry_revision TEXT NOT NULL DEFAULT 'v0.0.0',
    -- Derived 6-DoF Camera Pose in Canonical Building Frame (camera_cv -> building)
    -- NULL when registration_status = 'unresolved'
    cam_pos_x REAL,
    cam_pos_y REAL,
    cam_pos_z REAL,
    -- Unit quaternion (qx, qy, qz, qw) orienting camera_cv (+X right, +Y down, +Z forward) into building Z-up
    cam_quat_x REAL,
    cam_quat_y REAL,
    cam_quat_z REAL,
    cam_quat_w REAL,
    -- Full row-major 4x4 registration transform matrix JSON (camera_cv -> reference_frame)
    registration_transform_4x4_json TEXT,
    -- Refined intrinsics & derived FOVs
    refined_fx REAL,
    refined_fy REAL,
    refined_cx REAL,
    refined_cy REAL,
    distortion_json TEXT,
    hfov_deg REAL,
    vfov_deg REAL,
    -- Explicit uncertainty & method (NEVER omit uncertainty on uncertain estimates!)
    pos_uncertainty_m REAL,
    rot_uncertainty_deg REAL,
    reprojection_rmse_px REAL,
    registration_method TEXT NOT NULL,       -- exif_gps_prior, arkit_worldmap_reloc, arkit_control_points, colmap_sfm, hloc_lightglue_pnp, roma_dense_pnp, manual_pnp, manual_placement, none
    registration_status TEXT NOT NULL CHECK (registration_status IN (
        'geographically_estimated',
        'visually_registered',
        'sensor_tracked',
        'manually_registered',
        'physically_verified',
        'unresolved'
    )),
    -- Semantic spatial associations
    floor_id TEXT REFERENCES spatial_elements(id) ON DELETE SET NULL,
    room_id TEXT REFERENCES spatial_elements(id) ON DELETE SET NULL,
    -- Frustum bounding box rowid in spatial_bboxes_rtree (optional fast frustum lookup)
    frustum_rtree_rowid INTEGER UNIQUE,
    notes TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    UNIQUE (observation_id, revision)
);

CREATE INDEX idx_obs_reg_active ON observation_registrations(observation_id, is_active);
CREATE INDEX idx_obs_reg_room_status ON observation_registrations(room_id, registration_status, is_active);
CREATE INDEX idx_obs_reg_floor ON observation_registrations(floor_id, is_active);

-- 7. Links between Spatial Observations and Architectural Elements / Equipment (many-to-many)
CREATE TABLE observation_element_links (
    observation_id TEXT NOT NULL REFERENCES spatial_observations(id) ON DELETE CASCADE,
    spatial_element_id TEXT REFERENCES spatial_elements(id) ON DELETE CASCADE,
    physical_asset_id TEXT REFERENCES physical_assets(id) ON DELETE CASCADE,
    link_source TEXT NOT NULL CHECK (link_source IN ('frustum_intersection', 'depth_hit', 'manual_tag', 'capture_annotation')),
    coverage_fraction REAL,                  -- Optional estimated fraction of element surface visible (0.0..1.0)
    CHECK (spatial_element_id IS NOT NULL OR physical_asset_id IS NOT NULL),
    PRIMARY KEY (observation_id, link_source, spatial_element_id, physical_asset_id)
);

-- 8. Manual & Automated 2D-to-3D Correspondence Points (Preserved for reproducible PnP & audit!)
CREATE TABLE registration_correspondences (
    id TEXT PRIMARY KEY NOT NULL,
    observation_id TEXT NOT NULL REFERENCES spatial_observations(id) ON DELETE CASCADE,
    registration_id TEXT REFERENCES observation_registrations(id) ON DELETE SET NULL,
    control_point_id TEXT REFERENCES spatial_control_points(id) ON DELETE SET NULL,
    pixel_u REAL NOT NULL,
    pixel_v REAL NOT NULL,
    world_x REAL NOT NULL,
    world_y REAL NOT NULL,
    world_z REAL NOT NULL,
    source TEXT NOT NULL CHECK (source IN ('manual_click', 'lightglue', 'roma', 'colmap', 'apriltag')),
    residual_px REAL,
    is_inlier INTEGER NOT NULL DEFAULT 1 CHECK (is_inlier IN (0, 1)),
    notes TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);

CREATE INDEX idx_correspondences_obs ON registration_correspondences(observation_id);
