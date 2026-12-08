use std::path::Path;

use diesel::prelude::*;
use serde_json::json;

use crate::db::{now_utc, open_and_migrate, sha256_hex};
use crate::glb_builder::{
    generate_procedural_equipment_glb, generate_room_shell_glb, EquipmentGlbMetadata,
};
use crate::lidar_lift::Obb3D;
use crate::models::*;
use crate::schema::*;

/// Seeds an EXPLICITLY SYNTHETIC calibration mechanical room (`4.2 m × 3.4 m × 2.5 m`) with:
///   - Diesel-migrated SQLite database (`0001` + `0002` + `0003`)
///   - Architectural `room_shell.glb`
///   - 7 clickable multi-part procedural `.glb` equipment models
///   - Electrical, Plumbing & Networking 3D connection polylines (`system_edges`)
///   - Detailed consumables/parts & maintenance logs
///   - 2 pending AI detections in `equipment_detection_queue` (to test live 1-click 3D minting!)
pub fn seed_synthetic_calibration_workbench(out_dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(out_dir.join("rooms")).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(out_dir.join("models")).map_err(|e| e.to_string())?;

    let db_path = out_dir.join("sentinel_twin_demo.sqlite");
    if db_path.exists() {
        std::fs::remove_file(&db_path).map_err(|e| e.to_string())?;
    }
    let mut conn = open_and_migrate(&db_path)?;
    let ts = now_utc();

    // Provenance records
    let provs = vec![
        ProvenanceRecord {
            id: "prov_cal_measured".to_string(),
            verification_tier: "measured".to_string(),
            source_type: "lidar_scan".to_string(),
            source_manifest_id: Some("SYNTHETIC_CALIBRATION_FIXTURE".to_string()),
            capture_date: Some("2026-12-06".to_string()),
            revision: 1,
            verification_status: "verified".to_string(),
            estimated_accuracy_mm: Some(12.0),
            confidence: 0.97,
            notes: Some("Synthetic calibration mechanical room fixture (NOT actual house geometry)".to_string()),
            created_at: ts.clone(),
            updated_at: ts.clone(),
        },
        ProvenanceRecord {
            id: "prov_cal_inferred".to_string(),
            verification_tier: "inferred".to_string(),
            source_type: "visual_inspection".to_string(),
            source_manifest_id: Some("SYNTHETIC_CALIBRATION_FIXTURE".to_string()),
            capture_date: Some("2026-12-06".to_string()),
            revision: 1,
            verification_status: "spot_checked".to_string(),
            estimated_accuracy_mm: Some(75.0),
            confidence: 0.72,
            notes: Some("Inferred concealed wall run between equipment nodes".to_string()),
            created_at: ts.clone(),
            updated_at: ts.clone(),
        },
    ];
    diesel::insert_into(provenance_records::table)
        .values(&provs)
        .execute(&mut conn)
        .map_err(|e| format!("seed provenance: {e}"))?;

    // Room shell GLB (4.2m W x 3.4m D x 2.5m H)
    let room_id = "rm_fl00_mech_cal";
    let room_glb = generate_room_shell_glb(room_id, 4.2, 3.4, 2.5);
    std::fs::write(out_dir.join("rooms/rm_fl00_mech_cal.glb"), &room_glb)
        .map_err(|e| format!("write room glb: {e}"))?;

    let hierarchy = vec![
        SpatialElement {
            id: "fl_00_cal".to_string(),
            ifc_global_id: None,
            parent_id: None,
            element_type: "floor".to_string(),
            layer: "architectural".to_string(),
            name: "Basement / Lower Level (Calibration)".to_string(),
            description: Some("Synthetic calibration floor for Workbench verification".to_string()),
            lifecycle_status: "active".to_string(),
            valid_from: Some("2026-12-06".to_string()),
            valid_to: None,
            origin_x: 0.0,
            origin_y: 0.0,
            origin_z: 0.0,
            bbox_min_x: 0.0,
            bbox_max_x: 4.2,
            bbox_min_y: 0.0,
            bbox_max_y: 3.4,
            bbox_min_z: 0.0,
            bbox_max_z: 2.5,
            rtree_rowid: None,
            glb_chunk_key: None,
            provenance_id: "prov_cal_measured".to_string(),
            attributes_json: "{}".to_string(),
            created_at: ts.clone(),
            updated_at: ts.clone(),
        },
        SpatialElement {
            id: room_id.to_string(),
            ifc_global_id: None,
            parent_id: Some("fl_00_cal".to_string()),
            element_type: "room".to_string(),
            layer: "architectural".to_string(),
            name: "Mechanical & Utility Room (Calibration Demo)".to_string(),
            description: Some("4.2 m × 3.4 m synthetic calibration room demonstrating clickable 3D equipment models".to_string()),
            lifecycle_status: "active".to_string(),
            valid_from: Some("2026-12-06".to_string()),
            valid_to: None,
            origin_x: 0.0,
            origin_y: 0.0,
            origin_z: 0.0,
            bbox_min_x: 0.0,
            bbox_max_x: 4.2,
            bbox_min_y: 0.0,
            bbox_max_y: 3.4,
            bbox_min_z: 0.0,
            bbox_max_z: 2.5,
            rtree_rowid: None,
            glb_chunk_key: Some("rooms/rm_fl00_mech_cal.glb".to_string()),
            provenance_id: "prov_cal_measured".to_string(),
            attributes_json: json!({ "area_m2": 14.28, "ceiling_m": 2.5 }).to_string(),
            created_at: ts.clone(),
            updated_at: ts.clone(),
        },
    ];
    diesel::insert_into(spatial_elements::table)
        .values(&hierarchy)
        .execute(&mut conn)
        .map_err(|e| format!("seed rooms: {e}"))?;

    // Helper to seed each clickable equipment model + asset + system_node
    struct SeedEq<'a> {
        asset_id: &'a str,
        node_id: &'a str,
        eq_class: &'a str,
        domain: &'a str,
        name: &'a str,
        mfr: &'a str,
        model: &'a str,
        serial: &'a str,
        install: &'a str,
        warranty: &'a str,
        lifespan: i32,
        center: [f64; 3],
        size: [f64; 3],
        yaw: f64,
        mount: &'a str,
        specs: serde_json::Value,
        device_id: Option<&'a str>,
    }

    let items = vec![
        SeedEq {
            asset_id: "ast_el_pnl_main",
            node_id: "nd_el_pnl_main",
            eq_class: "electrical_panel",
            domain: "electrical",
            name: "Main 200A Electrical Panel",
            mfr: "Square D (Schneider Electric)",
            model: "QO140M200P",
            serial: "SQD-CAL-200A-001",
            install: "2021-04-15",
            warranty: "2031-04-15",
            lifespan: 40,
            center: [0.06, 2.35, 1.50],
            size: [0.38, 0.12, 0.96],
            yaw: 90.0,
            mount: "wall",
            specs: json!({
                "service_amps": 200,
                "voltage": "120/240V Split-Phase",
                "spaces": 40,
                "main_breaker": "QOM2200VH",
                "surge_protector": "Square D HEPD80",
                "key_breakers": {
                    "B1-3": "HVAC Air Handler (60A 240V)",
                    "B5-7": "Heat Pump Water Heater (30A 240V)",
                    "B12": "Network Rack Dedicated (20A AFCI)",
                    "B14": "Sump Pump Dedicated (20A)"
                }
            }),
            device_id: Some("dev_energy_main_ct"),
        },
        SeedEq {
            asset_id: "ast_pl_wh_main",
            node_id: "nd_pl_wh_main",
            eq_class: "water_heater",
            domain: "plumbing",
            name: "Hybrid Heat Pump Water Heater",
            mfr: "Rheem",
            model: "PROPH65 T2 RH375-30",
            serial: "RHM-CAL-65G-8821",
            install: "2022-08-10",
            warranty: "2032-08-10",
            lifespan: 14,
            center: [1.15, 3.02, 0.80],
            size: [0.62, 0.62, 1.60],
            yaw: 0.0,
            mount: "floor",
            specs: json!({
                "capacity_gal": 65,
                "uef_efficiency": 3.75,
                "electrical": "240V / 30A",
                "setpoint_f": 125,
                "anode_rod": "Powered Titanium / 3/4 NPT Magnesium",
                "mixing_valve": "Thermostatic 120F output"
            }),
            device_id: Some("dev_rheem_hpwh_01"),
        },
        SeedEq {
            asset_id: "ast_pl_vlv_main",
            node_id: "nd_pl_vlv_main",
            eq_class: "shutoff_valve",
            domain: "plumbing",
            name: "Main Water Shutoff Valve",
            mfr: "Apollo Valves",
            model: "77CLF-105-01 (1\" Lead-Free Brass)",
            serial: "APL-MAIN-01",
            install: "2021-04-15",
            warranty: "2031-04-15",
            lifespan: 30,
            center: [0.42, 3.30, 1.15],
            size: [0.24, 0.11, 0.14],
            yaw: 0.0,
            mount: "inline_pipe",
            specs: json!({
                "pipe_size_in": 1.0,
                "valve_type": "Full-Port Ball Valve",
                "normal_position": "OPEN (handle parallel to pipe)",
                "quarter_turn_off": true,
                "feeds": "Entire house domestic cold + water heater"
            }),
            device_id: None,
        },
        SeedEq {
            asset_id: "ast_hv_ahu_main",
            node_id: "nd_hv_ahu_main",
            eq_class: "hvac_air_handler",
            domain: "hvac",
            name: "Variable-Speed HVAC Air Handler",
            mfr: "Mitsubishi Electric",
            model: "PVA-A36AA7",
            serial: "MIT-CAL-36K-4402",
            install: "2022-05-20",
            warranty: "2034-05-20",
            lifespan: 18,
            center: [2.55, 2.98, 0.78],
            size: [0.58, 0.68, 1.56],
            yaw: 0.0,
            mount: "floor",
            specs: json!({
                "capacity_btu": 36000,
                "tonnage": 3.0,
                "filter_size": "20x25x4 MERV 13",
                "refrigerant": "R-410A",
                "aux_heat_kw": 10.0,
                "condensate_drain": "3/4 PVC w/ SS2 float switch"
            }),
            device_id: Some("dev_hvac_tstat_main"),
        },
        SeedEq {
            asset_id: "ast_net_rack_core",
            node_id: "nd_net_rack_core",
            eq_class: "network_rack",
            domain: "networking",
            name: "12U Core Sentinel & Network Rack",
            mfr: "Ubiquiti / NavePoint",
            model: "12U Wall-Mount + UDM-Pro + USW-Pro-24-PoE",
            serial: "UI-CAL-CORE-01",
            install: "2023-01-12",
            warranty: "2026-01-12",
            lifespan: 10,
            center: [4.10, 2.05, 1.52],
            size: [0.60, 0.50, 0.72],
            yaw: -90.0,
            mount: "wall",
            specs: json!({
                "rack_units": "12U",
                "gateway": "UniFi Dream Machine Pro",
                "switch": "USW-Pro-24-PoE (400W PoE++)",
                "ups": "CyberPower OR1500LCDRM1U (1500VA)",
                "wan_uplink": "1 Gbps Fiber ONT",
                "sentinel_host": "Sentinel Core Server (Rust + SQLite)"
            }),
            device_id: Some("dev_unifi_usw_core"),
        },
        SeedEq {
            asset_id: "ast_sec_cam_mech",
            node_id: "nd_sec_cam_mech",
            eq_class: "security_camera",
            domain: "security",
            name: "Utility Room UniFi Protect Camera",
            mfr: "Ubiquiti",
            model: "UVC-G5-Turret-Ultra",
            serial: "UI-G5TU-9910",
            install: "2024-02-01",
            warranty: "2026-02-01",
            lifespan: 8,
            center: [3.98, 0.25, 2.28],
            size: [0.11, 0.16, 0.10],
            yaw: -135.0,
            mount: "wall",
            specs: json!({
                "resolution": "2K (2688x1512)",
                "power": "802.3af PoE (Switch Port 14)",
                "hfov_deg": 102.4,
                "ir_night_vision_m": 30
            }),
            device_id: Some("dev_unifi_cam_mech"),
        },
        SeedEq {
            asset_id: "ast_pl_sump_main",
            node_id: "nd_pl_sump_main",
            eq_class: "sump_pump",
            domain: "plumbing",
            name: "Primary + Battery Backup Sump Pump",
            mfr: "Zoeller",
            model: "508-0005 Aquanot Fit 508 + M53",
            serial: "ZOE-CAL-508-31",
            install: "2021-11-03",
            warranty: "2026-11-03",
            lifespan: 10,
            center: [3.65, 3.00, 0.22],
            size: [0.54, 0.54, 0.44],
            yaw: 0.0,
            mount: "floor",
            specs: json!({
                "primary_hp": "1/3 HP Cast Iron M53",
                "backup_battery": "12V AGM Deep Cycle Group 27",
                "discharge_pipe": "1-1/2 PVC w/ Silent Check Valve",
                "alarm": "High-water float + Sentinel leak sensor"
            }),
            device_id: Some("dev_leak_sump_01"),
        },
    ];

    for it in &items {
        let elem_id = format!("el_{}", it.asset_id);
        let mdl_id = format!("mdl_{}", it.asset_id);
        let service_route = format!("/twin/assets/{}", it.asset_id);
        let glb_rel = format!("models/{}.glb", it.asset_id);

        let glb_bytes = generate_procedural_equipment_glb(
            [it.size[0] as f32, it.size[1] as f32, it.size[2] as f32],
            &EquipmentGlbMetadata {
                physical_asset_id: it.asset_id.to_string(),
                spatial_element_id: elem_id.clone(),
                equipment_class: it.eq_class.to_string(),
                domain: it.domain.to_string(),
                name: it.name.to_string(),
                service_route: service_route.clone(),
                verification_tier: "measured".to_string(),
            },
        );
        let glb_sha = sha256_hex(&glb_bytes);
        std::fs::write(out_dir.join(&glb_rel), &glb_bytes)
            .map_err(|e| format!("write equipment glb: {e}"))?;

        let elem = SpatialElement {
            id: elem_id.clone(),
            ifc_global_id: None,
            parent_id: Some(room_id.to_string()),
            element_type: "fixture".to_string(),
            layer: it.domain.to_string(),
            name: it.name.to_string(),
            description: Some(format!("{} {}", it.mfr, it.model)),
            lifecycle_status: "active".to_string(),
            valid_from: Some(it.install.to_string()),
            valid_to: None,
            origin_x: it.center[0],
            origin_y: it.center[1],
            origin_z: it.center[2],
            bbox_min_x: it.center[0] - it.size[0] * 0.5,
            bbox_max_x: it.center[0] + it.size[0] * 0.5,
            bbox_min_y: it.center[1] - it.size[1] * 0.5,
            bbox_max_y: it.center[1] + it.size[1] * 0.5,
            bbox_min_z: it.center[2] - it.size[2] * 0.5,
            bbox_max_z: it.center[2] + it.size[2] * 0.5,
            rtree_rowid: None,
            glb_chunk_key: Some(glb_rel.clone()),
            provenance_id: "prov_cal_measured".to_string(),
            attributes_json: json!({ "equipment_class": it.eq_class }).to_string(),
            created_at: ts.clone(),
            updated_at: ts.clone(),
        };
        diesel::insert_into(spatial_elements::table)
            .values(&elem)
            .execute(&mut conn)
            .map_err(|e| format!("seed elem: {e}"))?;

        let asset = PhysicalAsset {
            id: it.asset_id.to_string(),
            spatial_element_id: Some(elem_id.clone()),
            room_id: Some(room_id.to_string()),
            asset_category: it.domain.to_string(),
            name: it.name.to_string(),
            manufacturer: Some(it.mfr.to_string()),
            model_number: Some(it.model.to_string()),
            serial_number: Some(it.serial.to_string()),
            install_date: Some(it.install.to_string()),
            warranty_expires: Some(it.warranty.to_string()),
            expected_lifespan_years: Some(it.lifespan),
            status: "active".to_string(),
            provenance_id: "prov_cal_measured".to_string(),
            specs_json: it.specs.to_string(),
            created_at: ts.clone(),
            updated_at: ts.clone(),
        };
        diesel::insert_into(physical_assets::table)
            .values(&asset)
            .execute(&mut conn)
            .map_err(|e| format!("seed asset: {e}"))?;

        if let Some(dev_id) = it.device_id {
            let bind = DeviceSpatialBinding {
                sentinel_device_id: dev_id.to_string(),
                room_id: Some(room_id.to_string()),
                mount_element_id: Some(elem_id.clone()),
                physical_asset_id: Some(it.asset_id.to_string()),
                layer: it.domain.to_string(),
                anchor_x: it.center[0],
                anchor_y: it.center[1],
                anchor_z: it.center[2],
                yaw_deg: Some(it.yaw),
                pitch_deg: Some(0.0),
                roll_deg: Some(0.0),
                fov_horizontal_deg: if it.eq_class == "security_camera" { Some(102.4) } else { None },
                fov_vertical_deg: if it.eq_class == "security_camera" { Some(55.0) } else { None },
                fov_range_m: if it.eq_class == "security_camera" { Some(12.0) } else { None },
                provenance_id: "prov_cal_measured".to_string(),
                created_at: ts.clone(),
                updated_at: ts.clone(),
            };
            diesel::insert_into(device_spatial_bindings::table)
                .values(&bind)
                .execute(&mut conn)
                .map_err(|e| format!("seed binding: {e}"))?;
        }

        let node = SystemNode {
            id: it.node_id.to_string(),
            domain: it.domain.to_string(),
            node_type: it.eq_class.to_string(),
            label: it.name.to_string(),
            spatial_element_id: Some(elem_id.clone()),
            room_id: Some(room_id.to_string()),
            physical_asset_id: Some(it.asset_id.to_string()),
            sentinel_device_id: it.device_id.map(|s| s.to_string()),
            backup_power_protected: if it.asset_id == "ast_net_rack_core" || it.asset_id == "ast_pl_sump_main" { 1 } else { 0 },
            provenance_id: "prov_cal_measured".to_string(),
            properties_json: it.specs.to_string(),
            created_at: ts.clone(),
            updated_at: ts.clone(),
        };
        diesel::insert_into(system_nodes::table)
            .values(&node)
            .execute(&mut conn)
            .map_err(|e| format!("seed node: {e}"))?;

        let mdl = Equipment3DModel {
            id: mdl_id,
            physical_asset_id: it.asset_id.to_string(),
            spatial_element_id: Some(elem_id),
            equipment_class: it.eq_class.to_string(),
            model_tier: "parametric_procedural".to_string(),
            mount_type: it.mount.to_string(),
            glb_relative_path: glb_rel,
            glb_sha256: glb_sha,
            center_x: it.center[0],
            center_y: it.center[1],
            center_z: it.center[2],
            size_x: it.size[0],
            size_y: it.size[1],
            size_z: it.size[2],
            yaw_deg: it.yaw,
            pitch_deg: 0.0,
            roll_deg: 0.0,
            service_route,
            is_clickable: 1,
            provenance_id: "prov_cal_measured".to_string(),
            metadata_json: json!({ "synthetic_calibration": true }).to_string(),
            created_at: ts.clone(),
            updated_at: ts.clone(),
        };
        diesel::insert_into(equipment_3d_models::table)
            .values(&mdl)
            .execute(&mut conn)
            .map_err(|e| format!("seed model: {e}"))?;
    }

    // Seed 3D infrastructure system connections (Electrical, Plumbing, Networking)
    let edges = vec![
        SystemEdge {
            id: "edge_el_panel_to_wh".to_string(),
            domain: "electrical".to_string(),
            edge_type: "powers".to_string(),
            source_node_id: "nd_el_pnl_main".to_string(),
            target_node_id: "nd_pl_wh_main".to_string(),
            routing_polyline_json: Some(json!([[0.06, 2.35, 1.98], [0.06, 3.32, 2.35], [1.15, 3.32, 2.35], [1.15, 3.02, 1.60]]).to_string()),
            provenance_id: "prov_cal_measured".to_string(),
            properties_json: json!({ "breaker": "B5-7", "amps": 30, "volts": 240 }).to_string(),
            created_at: ts.clone(),
        },
        SystemEdge {
            id: "edge_el_panel_to_hvac".to_string(),
            domain: "electrical".to_string(),
            edge_type: "powers".to_string(),
            source_node_id: "nd_el_pnl_main".to_string(),
            target_node_id: "nd_hv_ahu_main".to_string(),
            routing_polyline_json: Some(json!([[0.06, 2.35, 1.98], [0.06, 3.30, 2.40], [2.55, 3.30, 2.40], [2.55, 2.98, 1.58]]).to_string()),
            provenance_id: "prov_cal_measured".to_string(),
            properties_json: json!({ "breaker": "B1-3", "amps": 60, "volts": 240 }).to_string(),
            created_at: ts.clone(),
        },
        SystemEdge {
            id: "edge_el_panel_to_rack".to_string(),
            domain: "electrical".to_string(),
            edge_type: "powers".to_string(),
            source_node_id: "nd_el_pnl_main".to_string(),
            target_node_id: "nd_net_rack_core".to_string(),
            routing_polyline_json: Some(json!([[0.06, 2.35, 1.98], [0.06, 2.05, 2.42], [4.10, 2.05, 2.42], [4.10, 2.05, 1.88]]).to_string()),
            provenance_id: "prov_cal_inferred".to_string(),
            properties_json: json!({ "breaker": "B12", "amps": 20, "volts": 120 }).to_string(),
            created_at: ts.clone(),
        },
        SystemEdge {
            id: "edge_el_panel_to_sump".to_string(),
            domain: "electrical".to_string(),
            edge_type: "powers".to_string(),
            source_node_id: "nd_el_pnl_main".to_string(),
            target_node_id: "nd_pl_sump_main".to_string(),
            routing_polyline_json: Some(json!([[0.06, 2.35, 1.98], [0.06, 3.30, 2.32], [3.65, 3.30, 2.32], [3.65, 3.00, 0.44]]).to_string()),
            provenance_id: "prov_cal_measured".to_string(),
            properties_json: json!({ "breaker": "B14", "amps": 20, "volts": 120 }).to_string(),
            created_at: ts.clone(),
        },
        SystemEdge {
            id: "edge_pl_shutoff_to_wh".to_string(),
            domain: "plumbing".to_string(),
            edge_type: "supplies_water".to_string(),
            source_node_id: "nd_pl_vlv_main".to_string(),
            target_node_id: "nd_pl_wh_main".to_string(),
            routing_polyline_json: Some(json!([[0.42, 3.30, 1.15], [0.42, 3.30, 1.85], [1.02, 3.30, 1.85], [1.02, 3.02, 1.62]]).to_string()),
            provenance_id: "prov_cal_measured".to_string(),
            properties_json: json!({ "pipe": "1-in Copper / PEX-A Cold" }).to_string(),
            created_at: ts.clone(),
        },
        SystemEdge {
            id: "edge_net_rack_to_cam".to_string(),
            domain: "networking".to_string(),
            edge_type: "uplinks_to".to_string(),
            source_node_id: "nd_net_rack_core".to_string(),
            target_node_id: "nd_sec_cam_mech".to_string(),
            routing_polyline_json: Some(json!([[4.10, 2.05, 1.88], [4.10, 2.05, 2.36], [4.10, 0.25, 2.36], [3.98, 0.25, 2.28]]).to_string()),
            provenance_id: "prov_cal_measured".to_string(),
            properties_json: json!({ "cable": "Cat6A", "switch_port": "Port 14 (PoE)" }).to_string(),
            created_at: ts.clone(),
        },
    ];
    diesel::insert_into(system_edges::table)
        .values(&edges)
        .execute(&mut conn)
        .map_err(|e| format!("seed edges: {e}"))?;

    // Seed consumables/parts & maintenance history
    let parts = vec![
        AssetPart {
            id: "part_hv_filter_01".to_string(),
            physical_asset_id: "ast_hv_ahu_main".to_string(),
            part_role: "air_filter".to_string(),
            part_name: "20x25x4 MERV 13 Pleated Media Filter".to_string(),
            part_number: Some("FIL-20254-M13".to_string()),
            manufacturer: Some("AprilAire / Honeywell".to_string()),
            quantity_required: 1,
            replacement_interval_days: Some(180),
            last_replaced_at: Some("2026-09-15".to_string()),
            next_due_at: Some("2027-03-14".to_string()),
            estimated_cost_usd: Some(38.0),
            notes: Some("Arrow pointing UP into blower cabinet".to_string()),
            created_at: ts.clone(),
            updated_at: ts.clone(),
        },
        AssetPart {
            id: "part_wh_anode_01".to_string(),
            physical_asset_id: "ast_pl_wh_main".to_string(),
            part_role: "anode_rod".to_string(),
            part_name: "3/4\" NPT Magnesium Anode Rod (44 in)".to_string(),
            part_number: Some("SP11309C".to_string()),
            manufacturer: Some("Rheem OEM".to_string()),
            quantity_required: 1,
            replacement_interval_days: Some(1095),
            last_replaced_at: Some("2025-08-10".to_string()),
            next_due_at: Some("2028-08-10".to_string()),
            estimated_cost_usd: Some(46.0),
            notes: Some("Inspect every 3 years when flushing tank sediment".to_string()),
            created_at: ts.clone(),
            updated_at: ts.clone(),
        },
        AssetPart {
            id: "part_sump_batt_01".to_string(),
            physical_asset_id: "ast_pl_sump_main".to_string(),
            part_role: "backup_battery".to_string(),
            part_name: "12V Deep-Cycle AGM Group 27 Battery".to_string(),
            part_number: Some("ZOE-10-1450".to_string()),
            manufacturer: Some("Zoeller / Interstate".to_string()),
            quantity_required: 1,
            replacement_interval_days: Some(1460),
            last_replaced_at: Some("2024-11-01".to_string()),
            next_due_at: Some("2028-11-01".to_string()),
            estimated_cost_usd: Some(215.0),
            notes: Some("Load-test annually before spring thaw".to_string()),
            created_at: ts.clone(),
            updated_at: ts.clone(),
        },
    ];
    diesel::insert_into(asset_consumables_and_parts::table)
        .values(&parts)
        .execute(&mut conn)
        .map_err(|e| format!("seed parts: {e}"))?;

    let maint = vec![
        MaintenanceRecord {
            id: "maint_hv_01".to_string(),
            physical_asset_id: "ast_hv_ahu_main".to_string(),
            performed_at: "2026-09-15".to_string(),
            maintenance_type: "preventive".to_string(),
            summary: "Replaced 20x25x4 MERV 13 filter & flushed condensate P-trap".to_string(),
            performed_by: Some("Homeowner".to_string()),
            cost_usd: Some(38.0),
            next_due_date: Some("2027-03-14".to_string()),
            document_id: None,
            notes: Some("Static pressure normal; SS2 float switch tested clean".to_string()),
            created_at: ts.clone(),
        },
        MaintenanceRecord {
            id: "maint_wh_01".to_string(),
            physical_asset_id: "ast_pl_wh_main".to_string(),
            performed_at: "2026-08-12".to_string(),
            maintenance_type: "preventive".to_string(),
            summary: "Annual tank flush, cleaned intake air filter screen, tested T&P relief valve".to_string(),
            performed_by: Some("Homeowner".to_string()),
            cost_usd: Some(0.0),
            next_due_date: Some("2027-08-12".to_string()),
            document_id: None,
            notes: Some("Minimal sediment; heat pump mode running at ~420W avg".to_string()),
            created_at: ts.clone(),
        },
    ];
    diesel::insert_into(maintenance_records::table)
        .values(&maint)
        .execute(&mut conn)
        .map_err(|e| format!("seed maintenance: {e}"))?;

    // Seed 2 pending AI detections so you can test 1-click Approval -> Live 3D Model Spawning!
    let pending_dets = vec![
        EquipmentDetection {
            id: "det_cal_transfer_01".to_string(),
            capture_session_id: None,
            source_package_id: Some("20261206T190000Z_fl00_caldemo".to_string()),
            source_frame_id: Some("0004".to_string()),
            source_image_path: Some("frames/0004/image.heic".to_string()),
            vision_backend: "gemini:gemini-2.5-flash".to_string(),
            equipment_class: "transfer_switch".to_string(),
            domain: "electrical".to_string(),
            suggested_name: "Reliance 10-Circuit Generator Transfer Switch".to_string(),
            room_hint: Some("mechanical-room".to_string()),
            confidence: 0.94,
            bbox_2d_json: Some("[0.24, 0.42, 0.62, 0.59]".to_string()),
            obb_3d_json: Some(
                serde_json::to_string(&Obb3D {
                    center: [0.06, 1.55, 1.48],
                    size: [0.34, 0.12, 0.48],
                    yaw_deg: 90.0,
                    valid_depth_points: 184,
                })
                .unwrap(),
            ),
            ocr_manufacturer: Some("Reliance Controls".to_string()),
            ocr_model_number: Some("A510C Pro/Tran 2".to_string()),
            ocr_serial_number: Some("REL-50A-8492".to_string()),
            ocr_specs_json: json!({
                "max_amps": 50,
                "circuits": 10,
                "inlet": "CS6375 50A Exterior Inlet"
            })
            .to_string(),
            review_status: "pending_review".to_string(),
            promoted_asset_id: None,
            review_notes: Some("Detected adjacent to Main 200A Panel — approve to mint clickable 3D model".to_string()),
            created_at: ts.clone(),
            reviewed_at: None,
        },
        EquipmentDetection {
            id: "det_cal_softener_02".to_string(),
            capture_session_id: None,
            source_package_id: Some("20261206T190000Z_fl00_caldemo".to_string()),
            source_frame_id: Some("0007".to_string()),
            source_image_path: Some("frames/0007/image.heic".to_string()),
            vision_backend: "ollama:qwen2.5vl:7b".to_string(),
            equipment_class: "water_softener".to_string(),
            domain: "plumbing".to_string(),
            suggested_name: "Whole-House Carbon & Softener Tank".to_string(),
            room_hint: Some("mechanical-room".to_string()),
            confidence: 0.89,
            bbox_2d_json: Some("[0.30, 0.18, 0.88, 0.34]".to_string()),
            obb_3d_json: Some(
                serde_json::to_string(&Obb3D {
                    center: [1.85, 3.12, 0.68],
                    size: [0.36, 0.36, 1.36],
                    yaw_deg: 0.0,
                    valid_depth_points: 242,
                })
                .unwrap(),
            ),
            ocr_manufacturer: Some("Fleck / Pentair".to_string()),
            ocr_model_number: Some("5600SXT 48,000 Grain".to_string()),
            ocr_serial_number: None,
            ocr_specs_json: json!({
                "media": "10% Crosslinked Resin",
                "bypass_valve": "1-in Stainless",
                "salt_type": "Solar Salt Crystals"
            })
            .to_string(),
            review_status: "pending_review".to_string(),
            promoted_asset_id: None,
            review_notes: Some("Local Ollama VLM detection — approve to spawn 3D model next to Water Heater".to_string()),
            created_at: ts,
            reviewed_at: None,
        },
    ];
    diesel::insert_into(equipment_detection_queue::table)
        .values(&pending_dets)
        .execute(&mut conn)
        .map_err(|e| format!("seed detections: {e}"))?;

    Ok(())
}
