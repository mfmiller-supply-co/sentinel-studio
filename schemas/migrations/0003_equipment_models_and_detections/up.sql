-- Diesel-compatible SQLite migration 0003:
-- AI Equipment Detections, Clickable 3D Physical Equipment Models, and Service Page Parts/Consumables.
-- Builds cleanly on top of 0001_digital_twin_core and 0002_spatial_observations.
PRAGMA foreign_keys = ON;

-- 1. Clickable 3D physical equipment model bindings (parametric procedural, scan-cropped, or manufacturer CAD GLB)
CREATE TABLE equipment_3d_models (
    id TEXT PRIMARY KEY NOT NULL,                      -- e.g. 'mdl_el_pnl_main'
    physical_asset_id TEXT NOT NULL UNIQUE REFERENCES physical_assets(id) ON DELETE CASCADE,
    spatial_element_id TEXT REFERENCES spatial_elements(id) ON DELETE SET NULL,
    equipment_class TEXT NOT NULL,                     -- Strictly from Sentinel Pertinent Equipment Taxonomy (zero decor!)
    model_tier TEXT NOT NULL CHECK (model_tier IN (
        'parametric_procedural', 'scan_cropped', 'manufacturer_cad'
    )),
    mount_type TEXT NOT NULL DEFAULT 'wall' CHECK (mount_type IN (
        'wall', 'floor', 'ceiling', 'rack', 'inline_pipe', 'exterior_pad', 'exterior_wall'
    )),
    glb_relative_path TEXT NOT NULL,                   -- Relative path under runtime assets, e.g. 'models/ast_el_pnl_main.glb'
    glb_sha256 TEXT NOT NULL,
    -- Oriented 3D Bounding Box in Canonical Building Z-up meters
    center_x REAL NOT NULL,
    center_y REAL NOT NULL,
    center_z REAL NOT NULL,
    size_x REAL NOT NULL CHECK (size_x > 0),           -- Width (m)
    size_y REAL NOT NULL CHECK (size_y > 0),           -- Depth (m)
    size_z REAL NOT NULL CHECK (size_z > 0),           -- Height (m)
    yaw_deg REAL NOT NULL DEFAULT 0.0,
    pitch_deg REAL NOT NULL DEFAULT 0.0,
    roll_deg REAL NOT NULL DEFAULT 0.0,
    service_route TEXT NOT NULL,                       -- Deep link in Sentinel UI, e.g. '/twin/assets/ast_el_pnl_main'
    is_clickable INTEGER NOT NULL DEFAULT 1 CHECK (is_clickable IN (0, 1)),
    provenance_id TEXT NOT NULL REFERENCES provenance_records(id),
    metadata_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);

CREATE INDEX idx_equipment_3d_models_class ON equipment_3d_models(equipment_class);
CREATE INDEX idx_equipment_3d_models_element ON equipment_3d_models(spatial_element_id);

-- 2. AI Equipment Detection & Nameplate OCR Review Queue (human-in-the-loop promotion before minting canonical assets)
CREATE TABLE equipment_detection_queue (
    id TEXT PRIMARY KEY NOT NULL,                      -- e.g. 'det_20261206_0001'
    capture_session_id TEXT REFERENCES capture_sessions(id) ON DELETE SET NULL,
    source_package_id TEXT,
    source_frame_id TEXT,
    source_image_path TEXT,
    vision_backend TEXT NOT NULL,                      -- e.g. 'ollama:qwen2.5vl', 'gemini:gemini-2.5-flash', 'mlx:qwen2.5-vl', 'scpkg_annotation'
    equipment_class TEXT NOT NULL,
    domain TEXT NOT NULL CHECK (domain IN (
        'electrical', 'networking', 'plumbing', 'hvac', 'security', 'energy', 'environmental', 'appliance'
    )),
    suggested_name TEXT NOT NULL,
    room_hint TEXT,
    confidence REAL NOT NULL CHECK (confidence >= 0.0 AND confidence <= 1.0),
    bbox_2d_json TEXT,                                 -- Normalized [ymin, xmin, ymax, xmax] or pixel box
    obb_3d_json TEXT,                                  -- Lifted 3D OBB {"center":[x,y,z], "size":[w,d,h], "yaw_deg":..., "valid_depth_pts":N}
    ocr_manufacturer TEXT,
    ocr_model_number TEXT,
    ocr_serial_number TEXT,
    ocr_specs_json TEXT NOT NULL DEFAULT '{}',         -- Extracted voltage, amps, BTU, gallons, circuit directory, IP/MAC, etc.
    review_status TEXT NOT NULL DEFAULT 'pending_review' CHECK (review_status IN (
        'pending_review', 'approved', 'merged', 'rejected'
    )),
    promoted_asset_id TEXT REFERENCES physical_assets(id) ON DELETE SET NULL,
    review_notes TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    reviewed_at TEXT
);

CREATE INDEX idx_detection_queue_status ON equipment_detection_queue(review_status, created_at DESC);
CREATE INDEX idx_detection_queue_class ON equipment_detection_queue(equipment_class);

-- 3. Service Page Consumables, Replacement Parts & Specifications per Physical Asset
CREATE TABLE asset_consumables_and_parts (
    id TEXT PRIMARY KEY NOT NULL,                      -- e.g. 'part_hvac_filter_01'
    physical_asset_id TEXT NOT NULL REFERENCES physical_assets(id) ON DELETE CASCADE,
    part_role TEXT NOT NULL,                           -- e.g. 'air_filter', 'anode_rod', 'breaker', 'sediment_cartridge', 'ups_battery', 'belt'
    part_name TEXT NOT NULL,                           -- e.g. '20x25x4 MERV 13 Pleated Air Filter'
    part_number TEXT,                                  -- OEM or aftermarket SKU
    manufacturer TEXT,
    quantity_required INTEGER NOT NULL DEFAULT 1,
    replacement_interval_days INTEGER,                 -- e.g. 90, 180, 365, 1825
    last_replaced_at TEXT,                             -- ISO-8601 YYYY-MM-DD
    next_due_at TEXT,                                  -- ISO-8601 YYYY-MM-DD
    estimated_cost_usd REAL,
    notes TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);

CREATE INDEX idx_asset_parts_asset ON asset_consumables_and_parts(physical_asset_id);
CREATE INDEX idx_asset_parts_due ON asset_consumables_and_parts(next_due_at);
