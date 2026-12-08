// Diesel schema matching migrations:
//   - schemas/migrations/0001_digital_twin_core/up.sql
//   - schemas/migrations/0002_spatial_observations/up.sql
//   - schemas/migrations/0003_equipment_models_and_detections/up.sql

diesel::table! {
    provenance_records (id) {
        id -> Text,
        verification_tier -> Text,
        source_type -> Text,
        source_manifest_id -> Nullable<Text>,
        capture_date -> Nullable<Text>,
        revision -> Integer,
        verification_status -> Text,
        estimated_accuracy_mm -> Nullable<Double>,
        confidence -> Double,
        notes -> Nullable<Text>,
        created_at -> Text,
        updated_at -> Text,
    }
}

diesel::table! {
    spatial_elements (id) {
        id -> Text,
        ifc_global_id -> Nullable<Text>,
        parent_id -> Nullable<Text>,
        element_type -> Text,
        layer -> Text,
        name -> Text,
        description -> Nullable<Text>,
        lifecycle_status -> Text,
        valid_from -> Nullable<Text>,
        valid_to -> Nullable<Text>,
        origin_x -> Double,
        origin_y -> Double,
        origin_z -> Double,
        bbox_min_x -> Double,
        bbox_max_x -> Double,
        bbox_min_y -> Double,
        bbox_max_y -> Double,
        bbox_min_z -> Double,
        bbox_max_z -> Double,
        rtree_rowid -> Nullable<Integer>,
        glb_chunk_key -> Nullable<Text>,
        provenance_id -> Text,
        attributes_json -> Text,
        created_at -> Text,
        updated_at -> Text,
    }
}

diesel::table! {
    physical_assets (id) {
        id -> Text,
        spatial_element_id -> Nullable<Text>,
        room_id -> Nullable<Text>,
        asset_category -> Text,
        name -> Text,
        manufacturer -> Nullable<Text>,
        model_number -> Nullable<Text>,
        serial_number -> Nullable<Text>,
        install_date -> Nullable<Text>,
        warranty_expires -> Nullable<Text>,
        expected_lifespan_years -> Nullable<Integer>,
        status -> Text,
        provenance_id -> Text,
        specs_json -> Text,
        created_at -> Text,
        updated_at -> Text,
    }
}

diesel::table! {
    device_spatial_bindings (sentinel_device_id) {
        sentinel_device_id -> Text,
        room_id -> Nullable<Text>,
        mount_element_id -> Nullable<Text>,
        physical_asset_id -> Nullable<Text>,
        layer -> Text,
        anchor_x -> Double,
        anchor_y -> Double,
        anchor_z -> Double,
        yaw_deg -> Nullable<Double>,
        pitch_deg -> Nullable<Double>,
        roll_deg -> Nullable<Double>,
        fov_horizontal_deg -> Nullable<Double>,
        fov_vertical_deg -> Nullable<Double>,
        fov_range_m -> Nullable<Double>,
        provenance_id -> Text,
        created_at -> Text,
        updated_at -> Text,
    }
}

diesel::table! {
    system_nodes (id) {
        id -> Text,
        domain -> Text,
        node_type -> Text,
        label -> Text,
        spatial_element_id -> Nullable<Text>,
        room_id -> Nullable<Text>,
        physical_asset_id -> Nullable<Text>,
        sentinel_device_id -> Nullable<Text>,
        backup_power_protected -> Integer,
        provenance_id -> Text,
        properties_json -> Text,
        created_at -> Text,
        updated_at -> Text,
    }
}

diesel::table! {
    system_edges (id) {
        id -> Text,
        domain -> Text,
        edge_type -> Text,
        source_node_id -> Text,
        target_node_id -> Text,
        routing_polyline_json -> Nullable<Text>,
        provenance_id -> Text,
        properties_json -> Text,
        created_at -> Text,
    }
}

diesel::table! {
    media_documents (id) {
        id -> Text,
        doc_category -> Text,
        title -> Text,
        nas_relative_path -> Text,
        sha256 -> Text,
        mime_type -> Text,
        capture_date -> Nullable<Text>,
        camera_x -> Nullable<Double>,
        camera_y -> Nullable<Double>,
        camera_z -> Nullable<Double>,
        look_dir_x -> Nullable<Double>,
        look_dir_y -> Nullable<Double>,
        look_dir_z -> Nullable<Double>,
        notes -> Nullable<Text>,
        created_at -> Text,
    }
}

diesel::table! {
    element_documents (document_id, relation_type) {
        document_id -> Text,
        spatial_element_id -> Nullable<Text>,
        physical_asset_id -> Nullable<Text>,
        relation_type -> Text,
    }
}

diesel::table! {
    maintenance_records (id) {
        id -> Text,
        physical_asset_id -> Text,
        performed_at -> Text,
        maintenance_type -> Text,
        summary -> Text,
        performed_by -> Nullable<Text>,
        cost_usd -> Nullable<Double>,
        next_due_date -> Nullable<Text>,
        document_id -> Nullable<Text>,
        notes -> Nullable<Text>,
        created_at -> Text,
    }
}

diesel::table! {
    capture_sessions (id) {
        id -> Text,
        capture_mode -> Text,
        zone_hint -> Nullable<Text>,
        space_hint -> Nullable<Text>,
        device_model -> Nullable<Text>,
        os_version -> Nullable<Text>,
        app_version -> Nullable<Text>,
        source_frame_id -> Nullable<Text>,
        relocalized_from_worldmap_id -> Nullable<Text>,
        nas_package_path -> Text,
        package_manifest_sha256 -> Text,
        started_at -> Text,
        ended_at -> Nullable<Text>,
        notes -> Nullable<Text>,
        created_at -> Text,
    }
}

diesel::table! {
    equipment_3d_models (id) {
        id -> Text,
        physical_asset_id -> Text,
        spatial_element_id -> Nullable<Text>,
        equipment_class -> Text,
        model_tier -> Text,
        mount_type -> Text,
        glb_relative_path -> Text,
        glb_sha256 -> Text,
        center_x -> Double,
        center_y -> Double,
        center_z -> Double,
        size_x -> Double,
        size_y -> Double,
        size_z -> Double,
        yaw_deg -> Double,
        pitch_deg -> Double,
        roll_deg -> Double,
        service_route -> Text,
        is_clickable -> Integer,
        provenance_id -> Text,
        metadata_json -> Text,
        created_at -> Text,
        updated_at -> Text,
    }
}

diesel::table! {
    equipment_detection_queue (id) {
        id -> Text,
        capture_session_id -> Nullable<Text>,
        source_package_id -> Nullable<Text>,
        source_frame_id -> Nullable<Text>,
        source_image_path -> Nullable<Text>,
        vision_backend -> Text,
        equipment_class -> Text,
        domain -> Text,
        suggested_name -> Text,
        room_hint -> Nullable<Text>,
        confidence -> Double,
        bbox_2d_json -> Nullable<Text>,
        obb_3d_json -> Nullable<Text>,
        ocr_manufacturer -> Nullable<Text>,
        ocr_model_number -> Nullable<Text>,
        ocr_serial_number -> Nullable<Text>,
        ocr_specs_json -> Text,
        review_status -> Text,
        promoted_asset_id -> Nullable<Text>,
        review_notes -> Nullable<Text>,
        created_at -> Text,
        reviewed_at -> Nullable<Text>,
    }
}

diesel::table! {
    asset_consumables_and_parts (id) {
        id -> Text,
        physical_asset_id -> Text,
        part_role -> Text,
        part_name -> Text,
        part_number -> Nullable<Text>,
        manufacturer -> Nullable<Text>,
        quantity_required -> Integer,
        replacement_interval_days -> Nullable<Integer>,
        last_replaced_at -> Nullable<Text>,
        next_due_at -> Nullable<Text>,
        estimated_cost_usd -> Nullable<Double>,
        notes -> Nullable<Text>,
        created_at -> Text,
        updated_at -> Text,
    }
}

diesel::allow_tables_to_appear_in_same_query!(
    provenance_records,
    spatial_elements,
    physical_assets,
    device_spatial_bindings,
    system_nodes,
    system_edges,
    media_documents,
    element_documents,
    maintenance_records,
    capture_sessions,
    equipment_3d_models,
    equipment_detection_queue,
    asset_consumables_and_parts,
);
