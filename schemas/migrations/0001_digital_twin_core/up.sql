-- Diesel-compatible SQLite migration: Sentinel Residential Digital Twin Core
-- Requires SQLite compiled with R*Tree (standard in Python 3.12+, libsqlite3-sys bundled, and Diesel SQLite).
PRAGMA foreign_keys = ON;

-- 1. Provenance & epistemic certainty records
CREATE TABLE provenance_records (
    id TEXT PRIMARY KEY NOT NULL,
    verification_tier TEXT NOT NULL CHECK (verification_tier IN ('measured', 'documented', 'inferred', 'unknown')),
    source_type TEXT NOT NULL,            -- e.g. laser_tape, lidar_scan, roomplan, photogrammetry, arch_plan, framing_photo, panel_directory, visual_inspection
    source_manifest_id TEXT,              -- links to immutable raw manifest / SHA-256
    capture_date TEXT,                    -- ISO-8601 YYYY-MM-DD (nullable if unknown)
    revision INTEGER NOT NULL DEFAULT 1,
    verification_status TEXT NOT NULL DEFAULT 'unverified' CHECK (verification_status IN ('unverified', 'spot_checked', 'verified', 'disputed', 'superseded')),
    estimated_accuracy_mm REAL,           -- NULL when verification_tier = 'unknown'
    confidence REAL NOT NULL CHECK (confidence >= 0.0 AND confidence <= 1.0),
    notes TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);

-- 2. Canonical spatial hierarchy (Site -> Building -> Floor -> Room -> Wall/Door/Window/Fixture/etc.)
CREATE TABLE spatial_elements (
    id TEXT PRIMARY KEY NOT NULL,         -- Permanent sentinel_element_id (never reused)
    ifc_global_id TEXT UNIQUE,            -- Optional 22-char IFC GlobalId
    parent_id TEXT REFERENCES spatial_elements(id) ON DELETE RESTRICT,
    element_type TEXT NOT NULL,           -- site, building, floor, room, wall, door, window, stair, slab, roof, foundation, framing, fixture, appliance, furniture, terrain_feature
    layer TEXT NOT NULL CHECK (layer IN (
        'architectural', 'electrical', 'networking', 'plumbing', 'hvac',
        'security', 'environmental', 'energy', 'property', 'documentation'
    )),
    name TEXT NOT NULL,
    description TEXT,
    lifecycle_status TEXT NOT NULL DEFAULT 'active' CHECK (lifecycle_status IN ('planned', 'active', 'modified', 'demolished')),
    valid_from TEXT,
    valid_to TEXT,
    -- Canonical Z-up coordinates in meters (origin at SW foundation corner, ground FFL = 0)
    origin_x REAL NOT NULL DEFAULT 0.0,
    origin_y REAL NOT NULL DEFAULT 0.0,
    origin_z REAL NOT NULL DEFAULT 0.0,
    bbox_min_x REAL NOT NULL DEFAULT 0.0,
    bbox_max_x REAL NOT NULL DEFAULT 0.0,
    bbox_min_y REAL NOT NULL DEFAULT 0.0,
    bbox_max_y REAL NOT NULL DEFAULT 0.0,
    bbox_min_z REAL NOT NULL DEFAULT 0.0,
    bbox_max_z REAL NOT NULL DEFAULT 0.0,
    rtree_rowid INTEGER UNIQUE,           -- Maps 1:1 to spatial_bboxes_rtree.id
    glb_chunk_key TEXT,                   -- e.g. 'arch_floor_01_main'
    provenance_id TEXT NOT NULL REFERENCES provenance_records(id),
    attributes_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);

CREATE INDEX idx_spatial_elements_parent ON spatial_elements(parent_id);
CREATE INDEX idx_spatial_elements_type_layer ON spatial_elements(element_type, layer);

-- 3. 3D R*Tree Spatial Index (sub-millisecond 3D containment / proximity / section-box queries)
CREATE VIRTUAL TABLE spatial_bboxes_rtree USING rtree(
    id,
    min_x, max_x,
    min_y, max_y,
    min_z, max_z
);

-- 4. Physical assets & equipment (smart OR non-smart: panels, water heaters, heat pumps, valves, switches, cameras)
CREATE TABLE physical_assets (
    id TEXT PRIMARY KEY NOT NULL,         -- e.g. 'ast_water_heater_main'
    spatial_element_id TEXT REFERENCES spatial_elements(id) ON DELETE SET NULL,
    room_id TEXT REFERENCES spatial_elements(id) ON DELETE SET NULL,
    asset_category TEXT NOT NULL,         -- electrical, networking, plumbing, hvac, security, appliance, environmental, energy, structure
    name TEXT NOT NULL,
    manufacturer TEXT,
    model_number TEXT,
    serial_number TEXT,
    install_date TEXT,
    warranty_expires TEXT,
    expected_lifespan_years INTEGER,
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('planned', 'active', 'degraded', 'retired')),
    provenance_id TEXT NOT NULL REFERENCES provenance_records(id),
    specs_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);

CREATE INDEX idx_physical_assets_room ON physical_assets(room_id);
CREATE INDEX idx_physical_assets_category ON physical_assets(asset_category);

-- 5. Binding to Sentinel's Authoritative Device Registry (ZERO duplication of live device state)
CREATE TABLE device_spatial_bindings (
    sentinel_device_id TEXT PRIMARY KEY NOT NULL, -- Authoritative ID from Sentinel Device Registry
    room_id TEXT REFERENCES spatial_elements(id) ON DELETE SET NULL,
    mount_element_id TEXT REFERENCES spatial_elements(id) ON DELETE SET NULL,
    physical_asset_id TEXT REFERENCES physical_assets(id) ON DELETE SET NULL,
    layer TEXT NOT NULL,
    -- Exact 3D anchor in canonical Z-up meters
    anchor_x REAL NOT NULL,
    anchor_y REAL NOT NULL,
    anchor_z REAL NOT NULL,
    -- Optional orientation for cameras/sensors (unit vector or yaw/pitch/roll degrees)
    yaw_deg REAL,
    pitch_deg REAL,
    roll_deg REAL,
    fov_horizontal_deg REAL,              -- For UniFi Protect cameras / motion sensors
    fov_vertical_deg REAL,
    fov_range_m REAL,
    provenance_id TEXT NOT NULL REFERENCES provenance_records(id),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);

CREATE INDEX idx_device_bindings_room ON device_spatial_bindings(room_id);

-- 6. Unified Infrastructure Graph (Electrical, Networking, Plumbing, HVAC, Energy, Security)
CREATE TABLE system_nodes (
    id TEXT PRIMARY KEY NOT NULL,         -- e.g. 'el_pnl_main', 'el_ckt_main_14', 'el_out_kit_01', 'net_jck_off_01', 'pl_vlv_main'
    domain TEXT NOT NULL CHECK (domain IN ('electrical', 'networking', 'plumbing', 'hvac', 'security', 'energy', 'environmental')),
    node_type TEXT NOT NULL,              -- grid_feed, generator, transfer_switch, panel, breaker, circuit, outlet, switch, fixture,
                                          -- router, net_switch, patch_port, ethernet_cable, wall_jack, access_point, camera,
                                          -- water_source, shutoff_valve, manifold, pipe_run, plumbing_fixture, septic,
                                          -- heat_pump, air_handler, duct_trunk, damper, register, thermostat, hvac_zone
    label TEXT NOT NULL,                  -- Human/physical label (e.g., 'Breaker 14 - Kitchen GFCI', 'Patch P07 / Cat6-OFF-01')
    spatial_element_id TEXT REFERENCES spatial_elements(id) ON DELETE SET NULL,
    room_id TEXT REFERENCES spatial_elements(id) ON DELETE SET NULL,
    physical_asset_id TEXT REFERENCES physical_assets(id) ON DELETE SET NULL,
    sentinel_device_id TEXT REFERENCES device_spatial_bindings(sentinel_device_id) ON DELETE SET NULL,
    backup_power_protected INTEGER NOT NULL DEFAULT 0 CHECK (backup_power_protected IN (0, 1)),
    provenance_id TEXT NOT NULL REFERENCES provenance_records(id),
    properties_json TEXT NOT NULL DEFAULT '{}', -- e.g. {"amps": 20, "volts": 120, "gfci": true} or {"cable_type": "Cat6A", "poe": true}
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);

CREATE INDEX idx_system_nodes_domain_type ON system_nodes(domain, node_type);
CREATE INDEX idx_system_nodes_room ON system_nodes(room_id);
CREATE INDEX idx_system_nodes_device ON system_nodes(sentinel_device_id);

CREATE TABLE system_edges (
    id TEXT PRIMARY KEY NOT NULL,
    domain TEXT NOT NULL CHECK (domain IN ('electrical', 'networking', 'plumbing', 'hvac', 'security', 'energy', 'environmental')),
    edge_type TEXT NOT NULL,              -- powers, backed_by, feeds_breaker, switches, terminates_at, patches_to, uplinks_to,
                                          -- supplies_water, drains_to, shuts_off, serves_zone, conditions_room, monitors
    source_node_id TEXT NOT NULL REFERENCES system_nodes(id) ON DELETE CASCADE,
    target_node_id TEXT NOT NULL REFERENCES system_nodes(id) ON DELETE CASCADE,
    routing_polyline_json TEXT,           -- Optional 3D path [[x,y,z], ...] for rendering cables/pipes/ducts
    provenance_id TEXT NOT NULL REFERENCES provenance_records(id),
    properties_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);

CREATE INDEX idx_system_edges_source ON system_edges(source_node_id, edge_type);
CREATE INDEX idx_system_edges_target ON system_edges(target_node_id, edge_type);

-- 7. HVAC Zone to Room Mapping (many-to-many with primary flag)
CREATE TABLE hvac_zone_rooms (
    hvac_zone_node_id TEXT NOT NULL REFERENCES system_nodes(id) ON DELETE CASCADE,
    room_id TEXT NOT NULL REFERENCES spatial_elements(id) ON DELETE CASCADE,
    is_primary INTEGER NOT NULL DEFAULT 1 CHECK (is_primary IN (0, 1)),
    PRIMARY KEY (hvac_zone_node_id, room_id)
);

-- 8. Documentation, Construction Photos & Media anchored to physical space
CREATE TABLE media_documents (
    id TEXT PRIMARY KEY NOT NULL,
    doc_category TEXT NOT NULL CHECK (doc_category IN (
        'framing_photo', 'interior_photo', 'exterior_photo', 'panel_photo',
        'architectural_plan', 'property_survey', 'equipment_manual',
        'warranty', 'invoice', 'inspection_report', 'maintenance_attachment', 'raw_scan'
    )),
    title TEXT NOT NULL,
    nas_relative_path TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    mime_type TEXT NOT NULL,
    capture_date TEXT,
    -- Optional 3D camera pose for spatially anchored photos (e.g., framing photo looking at north kitchen wall)
    camera_x REAL,
    camera_y REAL,
    camera_z REAL,
    look_dir_x REAL,
    look_dir_y REAL,
    look_dir_z REAL,
    notes TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);

CREATE INDEX idx_media_documents_category ON media_documents(doc_category);

CREATE TABLE element_documents (
    document_id TEXT NOT NULL REFERENCES media_documents(id) ON DELETE CASCADE,
    spatial_element_id TEXT REFERENCES spatial_elements(id) ON DELETE CASCADE,
    physical_asset_id TEXT REFERENCES physical_assets(id) ON DELETE CASCADE,
    relation_type TEXT NOT NULL DEFAULT 'depicts', -- depicts, manual_for, warranty_for, plan_for, inspection_of
    CHECK (spatial_element_id IS NOT NULL OR physical_asset_id IS NOT NULL),
    PRIMARY KEY (document_id, relation_type, spatial_element_id, physical_asset_id)
);

-- 9. Maintenance & Service History for physical assets
CREATE TABLE maintenance_records (
    id TEXT PRIMARY KEY NOT NULL,
    physical_asset_id TEXT NOT NULL REFERENCES physical_assets(id) ON DELETE CASCADE,
    performed_at TEXT NOT NULL,           -- ISO-8601 YYYY-MM-DD
    maintenance_type TEXT NOT NULL CHECK (maintenance_type IN ('inspection', 'preventive', 'repair', 'replacement', 'calibration', 'cleaning')),
    summary TEXT NOT NULL,
    performed_by TEXT,                    -- Homeowner or contractor name
    cost_usd REAL,
    next_due_date TEXT,
    document_id TEXT REFERENCES media_documents(id) ON DELETE SET NULL,
    notes TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);

CREATE INDEX idx_maintenance_asset_date ON maintenance_records(physical_asset_id, performed_at DESC);
