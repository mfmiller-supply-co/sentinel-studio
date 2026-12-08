pub mod asset_library;
pub mod db;
pub mod demo;
pub mod export;
pub mod glb_builder;
pub mod graph;
pub mod houses;
pub mod ingest;
pub mod lidar_lift;
pub mod lot_context;
pub mod mcp;
pub mod models;
pub mod panel_ocr;
pub mod registration;
pub mod rig_plan;
pub mod schema;
pub mod server;
pub mod shell_builder;
pub mod taxonomy;
pub mod theme;
pub mod tree_catalog;
pub mod vision;

#[cfg(test)]
mod tests {
    use crate::db::{crop_equipment_glb_from_obj, open_and_migrate, swap_equipment_glb_file};
    use crate::demo::seed_synthetic_calibration_workbench;
    use crate::glb_builder::{crop_obj_to_equipment_glb, EquipmentGlbMetadata};
    use crate::graph::{
        create_orthogonal_system_route, simulate_power_outage, trace_shutoff_valve_blast_radius,
        CreateSystemRouteInput,
    };
    use crate::registration::{fit_blueprint_sim2, fit_session_se3_kabsch};

    #[test]
    fn test_blueprint_sim2_umeyama_and_loocv() {
        // Known similarity transform: scale = 0.01 m/px, rotation = 90 deg, translation = (1.5, -0.5)
        let scale = 0.01_f64;
        let angle = 90.0_f64.to_radians();
        let (s, c) = angle.sin_cos();
        let tx = 1.5_f64;
        let ty = -0.5_f64;

        let src_px = vec![
            [0.0, 0.0],
            [400.0, 0.0],
            [400.0, 300.0],
            [0.0, 300.0],
            [200.0, 150.0],
        ];
        let dst_m: Vec<[f64; 2]> = src_px
            .iter()
            .map(|p| {
                [
                    scale * (c * p[0] - s * p[1]) + tx,
                    scale * (s * p[0] + c * p[1]) + ty,
                ]
            })
            .collect();

        let res = fit_blueprint_sim2(&src_px, &dst_m).expect("sim2 should solve");
        assert!((res.scale_m_per_px - scale).abs() < 1e-6);
        assert!((res.rotation_deg - 90.0).abs() < 1e-4);
        assert!(res.fit_rmse_mm < 1e-3);
        assert!(res.loocv_rmse_mm.unwrap() < 1e-3);
        assert!(res.passes_25mm_gate);
    }

    #[test]
    fn test_session_se3_kabsch_svd_and_scale_drift() {
        // Exact rigid rotation (90 deg around Z) + translation (2.0, -1.0, 0.4)
        let src = vec![
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 1.5, 0.0],
            [0.0, 1.5, 1.2],
        ];
        let dst: Vec<[f64; 3]> = src
            .iter()
            .map(|p| [-p[1] + 2.0, p[0] - 1.0, p[2] + 0.4])
            .collect();

        let res = fit_session_se3_kabsch(&src, &dst).expect("se3 should solve");
        assert!(res.fit_rmse_mm < 1e-3);
        assert!(res.scale_drift_pct < 0.01);
        assert!(res.passes_30mm_gate);
    }

    #[test]
    fn test_operational_graph_outage_valve_and_route_creation() {
        let tmp = std::env::temp_dir().join(format!("sentinel_graph_test_{}", uuid::Uuid::new_v4()));
        seed_synthetic_calibration_workbench(&tmp).expect("seed demo");
        let mut conn = open_and_migrate(&tmp.join("sentinel_twin_demo.sqlite")).expect("open db");

        // 1. Outage with UPS/battery backup active
        let rep_backup = simulate_power_outage(&mut conn, true).expect("outage backup=true");
        let protected_assets: Vec<String> = rep_backup
            .protected_nodes
            .iter()
            .filter_map(|n| n.physical_asset_id.clone())
            .collect();
        assert!(protected_assets.contains(&"ast_net_rack_core".to_string()));
        assert!(protected_assets.contains(&"ast_sec_cam_mech".to_string()));
        assert!(protected_assets.contains(&"ast_pl_sump_main".to_string()));

        // 2. Outage with backup disabled -> everything goes offline
        let rep_nobackup = simulate_power_outage(&mut conn, false).expect("outage backup=false");
        assert!(rep_nobackup.protected_nodes.is_empty());
        assert!(rep_nobackup.offline_nodes.len() >= 5);

        // 3. Shutoff valve blast radius
        let valve = trace_shutoff_valve_blast_radius(&mut conn, "ast_pl_vlv_main")
            .expect("valve trace");
        assert!(valve
            .isolated_downstream
            .iter()
            .any(|n| n.physical_asset_id.as_deref() == Some("ast_pl_wh_main")));

        // 4. Orthogonal 3D system route builder
        let edge = create_orthogonal_system_route(
            &mut conn,
            CreateSystemRouteInput {
                source_asset_id: "ast_net_rack_core".into(),
                target_asset_id: "ast_hv_ahu_main".into(),
                domain: "networking".into(),
                edge_type: "monitors".into(),
                label_notes: Some("Modbus / Thermostat telemetry".into()),
                route_ceiling_z: Some(2.40),
                waypoints: None,
            },
        )
        .expect("create route");
        assert!(edge.routing_polyline_json.as_deref().unwrap().contains("2.4"));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_tier2_scan_crop_and_tier3_oem_swap() {
        let tmp = std::env::temp_dir().join(format!("sentinel_tier_test_{}", uuid::Uuid::new_v4()));
        seed_synthetic_calibration_workbench(&tmp).expect("seed demo");
        let mut conn = open_and_migrate(&tmp.join("sentinel_twin_demo.sqlite")).expect("open db");

        // Build a tiny OBJ in ARKit Y-up centered on ast_pl_wh_main (bldg center [1.15, 3.02, 0.80]
        // -> arkit (x, y, z) = (1.15, 0.80, -3.02)) plus one far-away outlier triangle.
        let obj = "\
v 1.05 0.70 -3.02
v 1.25 0.70 -3.02
v 1.15 0.95 -3.02
v 9.00 0.50 -9.00
v 9.20 0.50 -9.00
v 9.10 0.80 -9.00
f 1 2 3
f 4 5 6
";
        let meta = EquipmentGlbMetadata {
            physical_asset_id: "ast_pl_wh_main".into(),
            spatial_element_id: "el_ast_pl_wh_main".into(),
            equipment_class: "water_heater".into(),
            domain: "plumbing".into(),
            name: "Hybrid Heat Pump Water Heater".into(),
            service_route: "/twin/assets/ast_pl_wh_main".into(),
            verification_tier: "measured".into(),
        };
        let (glb, tris) = crop_obj_to_equipment_glb(
            obj,
            None,
            [1.15, 3.02, 0.80],
            [0.62, 0.62, 1.60],
            0.0,
            0.05,
            &meta,
        )
        .expect("crop should keep 1 triangle");
        assert_eq!(tris, 1);
        assert_eq!(&glb[0..4], b"glTF");

        // Test DB Tier 2 upgrade
        let obj_path = tmp.join("scan.obj");
        std::fs::write(&obj_path, obj).unwrap();
        let (mdl2, kept) =
            crop_equipment_glb_from_obj(&mut conn, &tmp, "ast_pl_wh_main", &obj_path, None, 0.05)
                .expect("tier 2 db upgrade");
        assert_eq!(kept, 1);
        assert_eq!(mdl2.model_tier, "scan_cropped");

        // Test DB Tier 3 OEM swap
        let oem_path = tmp.join("oem_rheem.glb");
        std::fs::write(&oem_path, &glb).unwrap();
        let mdl3 = swap_equipment_glb_file(&mut conn, &tmp, "ast_pl_wh_main", &oem_path)
            .expect("tier 3 oem swap");
        assert_eq!(mdl3.model_tier, "manufacturer_cad");
        assert!(tmp.join(&mdl3.glb_relative_path).is_file());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_real_house_scpkg_ingest_and_blender_room_import() {
        use crate::db::{
            delete_equipment_asset, import_room_glb_file, init_real_house_workspace,
            load_twin_scene, mint_manual_equipment, sha256_hex,
        };
        use crate::glb_builder::generate_room_shell_glb;
        use crate::ingest::ingest_scpkg;
        use crate::vision::VisionConfig;

        let tmp = std::env::temp_dir().join(format!("sentinel_realhouse_test_{}", uuid::Uuid::new_v4()));
        let db_path = init_real_house_workspace(&tmp).expect("init real house");
        let mut conn = open_and_migrate(&db_path).expect("open house db");

        // 1. Simulate a real iPhone Sentinel Capture .scpkg bundle with OBJ mesh + AprilTag + annotation
        let pkg = tmp.join("incoming_packages/20261207_fl00_utility.scpkg");
        std::fs::create_dir_all(pkg.join("mesh")).unwrap();
        let obj_bytes = b"v 0 0 0\nv 3 0 0\nv 3 0 -3\nv 0 2.4 -3\nf 1 2 3\nf 1 3 4\n";
        std::fs::write(pkg.join("mesh/scene_mesh.obj"), obj_bytes).unwrap();
        let obj_sha = sha256_hex(obj_bytes);

        let manifest = serde_json::json!({
            "schema_version": "1.0.0",
            "package_id": "20261207_fl00_utility",
            "capture_session_id": "sess_001",
            "capture_mode": "arkit_spatial",
            "zone_hint": "fl00",
            "space_hint": "Basement Mechanical Room",
            "frames": [],
            "anchors": [{"anchor_id": "cp_tag_00"}],
            "annotations": [{
                "label": "Main 200A Breaker Panel",
                "layer": "electrical",
                "position_session": [0.5, 1.5, -1.2],
                "notes": "Square D QO"
            }],
            "artifacts": [{
                "relative_path": "mesh/scene_mesh.obj",
                "sha256": obj_sha
            }]
        });
        std::fs::write(pkg.join("manifest.json"), manifest.to_string()).unwrap();

        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let rep = rt
            .block_on(ingest_scpkg(
                &mut conn,
                &pkg,
                &tmp,
                &VisionConfig::from_env("annotations", None),
                4,
            ))
            .expect("ingest real .scpkg");

        assert_eq!(rep.room_name, "Basement Mechanical Room");
        assert_eq!(rep.apriltag_anchors, 1);
        assert_eq!(rep.queued_detections, 1);
        assert!(rep.converted_mesh_glb.is_some());

        // 2. Verify scanned room immediately shows up in load_twin_scene().room_shells!
        let scene = load_twin_scene(&mut conn, &tmp).expect("load scene");
        assert_eq!(scene.room_shells.len(), 1);
        assert_eq!(scene.pending_detections_count, 1);

        // 3. Test Blender Room .glb import + manual equipment placement + delete
        let blender_glb_path = tmp.join("my_blender_garage.glb");
        std::fs::write(&blender_glb_path, generate_room_shell_glb("garage", 6.0, 5.5, 2.8)).unwrap();
        let imported_room =
            import_room_glb_file(&mut conn, &tmp, &blender_glb_path, Some("Attached Garage"), None)
                .expect("import blender glb");
        assert_eq!(imported_room.name, "Attached Garage");

        let manual = mint_manual_equipment(
            &mut conn,
            &tmp,
            "water_heater",
            Some("Rheem 65G"),
            [1.5, 1.5, 0.8],
            Some(imported_room.id),
        )
        .expect("mint manual eq");
        delete_equipment_asset(&mut conn, &manual.asset.id).expect("delete eq");

        let scene2 = load_twin_scene(&mut conn, &tmp).expect("reload scene");
        assert_eq!(scene2.room_shells.len(), 2);
        assert!(scene2.equipment.is_empty());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_ai_rig_plan_idempotent_apply_and_validation() {
        use crate::db::init_real_house_workspace;
        use crate::glb_builder::generate_room_shell_glb;
        use crate::rig_plan::{
            apply_rig_plan, inspect_twin_workspace, rig_asset_internal, validate_twin_scene,
            PlanAsset, PlanFloor, PlanPart, PlanRoom, PlanRoute, RigAssetPatch, RigPlan,
        };

        let tmp = std::env::temp_dir().join(format!("sentinel_rigplan_test_{}", uuid::Uuid::new_v4()));
        let db_path = init_real_house_workspace(&tmp).expect("init house");
        let mut conn = open_and_migrate(&db_path).expect("open db");

        let src_room_glb = tmp.join("source_mech_room.glb");
        std::fs::write(&src_room_glb, generate_room_shell_glb("mech", 4.2, 3.4, 2.5)).expect("write glb");

        let plan = RigPlan {
            floors: vec![PlanFloor {
                id: "fl_basement".into(),
                name: "Basement".into(),
                elevation_z: 0.0,
                layer: None,
                description: Some("Lower mechanical floor".into()),
            }],
            rooms: vec![PlanRoom {
                id: "rm_mech".into(),
                name: "Mechanical Room".into(),
                floor_id: Some("fl_basement".into()),
                layer: None,
                glb_path: Some("source_mech_room.glb".into()),
                bounds_min: Some([0.0, 0.0, 0.0]),
                bounds_max: Some([4.2, 3.4, 2.5]),
                description: Some("Blender room shell".into()),
            }],
            assets: vec![
                PlanAsset {
                    id: "ast_panel_1".into(),
                    equipment_class: "electrical_panel".into(),
                    name: "Main 200A Panel".into(),
                    room_id: Some("rm_mech".into()),
                    center: [0.15, 1.2, 1.45],
                    size: Some([0.16, 0.42, 0.88]),
                    yaw_deg: 0.0,
                    pitch_deg: 0.0,
                    roll_deg: 0.0,
                    mount_type: Some("wall".into()),
                    manufacturer: Some("Square D".into()),
                    model_number: Some("QO140M200P".into()),
                    serial_number: Some("SQD-123".into()),
                    install_date: Some("2023-05-01".into()),
                    warranty_expires: Some("2033-05-01".into()),
                    backup_power_protected: Some(false),
                    glb_path: None,
                    specs: Some(serde_json::json!({"amps": 200})),
                    parts: vec![PlanPart {
                        part_role: "breaker".into(),
                        part_name: "QO 20A AFCI".into(),
                        part_number: Some("QO120PCAFI".into()),
                        manufacturer: Some("Square D".into()),
                        quantity_required: Some(1),
                        replacement_interval_days: None,
                        estimated_cost_usd: Some(54.0),
                        notes: None,
                    }],
                    maintenance: vec![],
                },
                PlanAsset {
                    id: "ast_wh_1".into(),
                    equipment_class: "water_heater".into(),
                    name: "Hybrid Water Heater".into(),
                    room_id: Some("rm_mech".into()),
                    center: [1.6, 2.4, 0.80],
                    size: Some([0.62, 0.62, 1.60]),
                    yaw_deg: 90.0,
                    pitch_deg: 0.0,
                    roll_deg: 0.0,
                    mount_type: Some("floor".into()),
                    manufacturer: Some("Rheem".into()),
                    model_number: Some("XE50T10H45U0".into()),
                    serial_number: None,
                    install_date: None,
                    warranty_expires: None,
                    backup_power_protected: Some(false),
                    glb_path: None,
                    specs: None,
                    parts: vec![],
                    maintenance: vec![],
                },
            ],
            routes: vec![PlanRoute {
                from_asset_id: "ast_panel_1".into(),
                to_asset_id: "ast_wh_1".into(),
                domain: "electrical".into(),
                edge_type: "powers".into(),
                label: Some("240V 30A Feed".into()),
                breaker_slot: Some("3/5".into()),
                waypoints: None,
            }],
        };

        let rep1 = apply_rig_plan(&mut conn, &tmp, &plan, Some(&tmp)).expect("apply plan 1");
        assert_eq!(rep1.rooms_upserted, 1);
        assert_eq!(rep1.assets_created, 2);
        assert_eq!(rep1.routes_created, 1);
        assert_eq!(rep1.parts_added, 1);
        assert!(rep1.validation.ok);
        assert_eq!(rep1.validation.warning_count, 0);

        let rep2 = apply_rig_plan(&mut conn, &tmp, &plan, Some(&tmp)).expect("apply plan 2");
        assert_eq!(rep2.assets_created, 0);
        assert_eq!(rep2.assets_updated, 2);
        assert_eq!(rep2.routes_created, 0);
        assert_eq!(rep2.routes_skipped_existing, 1);
        assert_eq!(rep2.parts_added, 0);

        rig_asset_internal(
            &mut conn,
            "ast_wh_1",
            RigAssetPatch {
                center_x: Some(0.18),
                center_y: Some(1.22),
                center_z: Some(1.30),
                ..Default::default()
            },
        )
        .expect("rig asset overlap");
        let val = validate_twin_scene(&mut conn, &tmp).expect("validate");
        assert!(val.issues.iter().any(|i| i.code == "asset_overlap"));
        assert!(val.issues.iter().any(|i| i.code == "floating_floor_asset"));

        let insp = inspect_twin_workspace(&mut conn, &tmp).expect("inspect");
        assert_eq!(insp.scene.equipment.len(), 2);
        assert_eq!(insp.scene.connections.len(), 1);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
