use diesel::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::schema::*;

#[derive(Debug, Clone, Queryable, Selectable, Insertable, Serialize, Deserialize)]
#[diesel(table_name = provenance_records)]
pub struct ProvenanceRecord {
    pub id: String,
    pub verification_tier: String,
    pub source_type: String,
    pub source_manifest_id: Option<String>,
    pub capture_date: Option<String>,
    pub revision: i32,
    pub verification_status: String,
    pub estimated_accuracy_mm: Option<f64>,
    pub confidence: f64,
    pub notes: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, Serialize, Deserialize)]
#[diesel(table_name = spatial_elements)]
pub struct SpatialElement {
    pub id: String,
    pub ifc_global_id: Option<String>,
    pub parent_id: Option<String>,
    pub element_type: String,
    pub layer: String,
    pub name: String,
    pub description: Option<String>,
    pub lifecycle_status: String,
    pub valid_from: Option<String>,
    pub valid_to: Option<String>,
    pub origin_x: f64,
    pub origin_y: f64,
    pub origin_z: f64,
    pub bbox_min_x: f64,
    pub bbox_max_x: f64,
    pub bbox_min_y: f64,
    pub bbox_max_y: f64,
    pub bbox_min_z: f64,
    pub bbox_max_z: f64,
    pub rtree_rowid: Option<i32>,
    pub glb_chunk_key: Option<String>,
    pub provenance_id: String,
    pub attributes_json: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, Serialize, Deserialize)]
#[diesel(table_name = physical_assets)]
pub struct PhysicalAsset {
    pub id: String,
    pub spatial_element_id: Option<String>,
    pub room_id: Option<String>,
    pub asset_category: String,
    pub name: String,
    pub manufacturer: Option<String>,
    pub model_number: Option<String>,
    pub serial_number: Option<String>,
    pub install_date: Option<String>,
    pub warranty_expires: Option<String>,
    pub expected_lifespan_years: Option<i32>,
    pub status: String,
    pub provenance_id: String,
    pub specs_json: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, Serialize, Deserialize)]
#[diesel(table_name = device_spatial_bindings)]
pub struct DeviceSpatialBinding {
    pub sentinel_device_id: String,
    pub room_id: Option<String>,
    pub mount_element_id: Option<String>,
    pub physical_asset_id: Option<String>,
    pub layer: String,
    pub anchor_x: f64,
    pub anchor_y: f64,
    pub anchor_z: f64,
    pub yaw_deg: Option<f64>,
    pub pitch_deg: Option<f64>,
    pub roll_deg: Option<f64>,
    pub fov_horizontal_deg: Option<f64>,
    pub fov_vertical_deg: Option<f64>,
    pub fov_range_m: Option<f64>,
    pub provenance_id: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, Serialize, Deserialize)]
#[diesel(table_name = system_nodes)]
pub struct SystemNode {
    pub id: String,
    pub domain: String,
    pub node_type: String,
    pub label: String,
    pub spatial_element_id: Option<String>,
    pub room_id: Option<String>,
    pub physical_asset_id: Option<String>,
    pub sentinel_device_id: Option<String>,
    pub backup_power_protected: i32,
    pub provenance_id: String,
    pub properties_json: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, Serialize, Deserialize)]
#[diesel(table_name = system_edges)]
pub struct SystemEdge {
    pub id: String,
    pub domain: String,
    pub edge_type: String,
    pub source_node_id: String,
    pub target_node_id: String,
    pub routing_polyline_json: Option<String>,
    pub provenance_id: String,
    pub properties_json: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, Serialize, Deserialize)]
#[diesel(table_name = media_documents)]
pub struct MediaDocument {
    pub id: String,
    pub doc_category: String,
    pub title: String,
    pub nas_relative_path: String,
    pub sha256: String,
    pub mime_type: String,
    pub capture_date: Option<String>,
    pub camera_x: Option<f64>,
    pub camera_y: Option<f64>,
    pub camera_z: Option<f64>,
    pub look_dir_x: Option<f64>,
    pub look_dir_y: Option<f64>,
    pub look_dir_z: Option<f64>,
    pub notes: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, Serialize, Deserialize)]
#[diesel(table_name = maintenance_records)]
pub struct MaintenanceRecord {
    pub id: String,
    pub physical_asset_id: String,
    pub performed_at: String,
    pub maintenance_type: String,
    pub summary: String,
    pub performed_by: Option<String>,
    pub cost_usd: Option<f64>,
    pub next_due_date: Option<String>,
    pub document_id: Option<String>,
    pub notes: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, Serialize, Deserialize)]
#[diesel(table_name = equipment_3d_models)]
pub struct Equipment3DModel {
    pub id: String,
    pub physical_asset_id: String,
    pub spatial_element_id: Option<String>,
    pub equipment_class: String,
    pub model_tier: String,
    pub mount_type: String,
    pub glb_relative_path: String,
    pub glb_sha256: String,
    pub center_x: f64,
    pub center_y: f64,
    pub center_z: f64,
    pub size_x: f64,
    pub size_y: f64,
    pub size_z: f64,
    pub yaw_deg: f64,
    pub pitch_deg: f64,
    pub roll_deg: f64,
    pub service_route: String,
    pub is_clickable: i32,
    pub provenance_id: String,
    pub metadata_json: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, Serialize, Deserialize)]
#[diesel(table_name = equipment_detection_queue)]
pub struct EquipmentDetection {
    pub id: String,
    pub capture_session_id: Option<String>,
    pub source_package_id: Option<String>,
    pub source_frame_id: Option<String>,
    pub source_image_path: Option<String>,
    pub vision_backend: String,
    pub equipment_class: String,
    pub domain: String,
    pub suggested_name: String,
    pub room_hint: Option<String>,
    pub confidence: f64,
    pub bbox_2d_json: Option<String>,
    pub obb_3d_json: Option<String>,
    pub ocr_manufacturer: Option<String>,
    pub ocr_model_number: Option<String>,
    pub ocr_serial_number: Option<String>,
    pub ocr_specs_json: String,
    pub review_status: String,
    pub promoted_asset_id: Option<String>,
    pub review_notes: Option<String>,
    pub created_at: String,
    pub reviewed_at: Option<String>,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, Serialize, Deserialize)]
#[diesel(table_name = asset_consumables_and_parts)]
pub struct AssetPart {
    pub id: String,
    pub physical_asset_id: String,
    pub part_role: String,
    pub part_name: String,
    pub part_number: Option<String>,
    pub manufacturer: Option<String>,
    pub quantity_required: i32,
    pub replacement_interval_days: Option<i32>,
    pub last_replaced_at: Option<String>,
    pub next_due_at: Option<String>,
    pub estimated_cost_usd: Option<f64>,
    pub notes: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

// --- API Response DTOs for the 3D Workbench & Sentinel Equipment Service Pages ---

#[derive(Debug, Clone, Serialize)]
pub struct SceneEquipmentItem {
    pub model: Equipment3DModel,
    pub asset: PhysicalAsset,
    pub verification_tier: String,
    pub room_name: Option<String>,
    pub sentinel_device_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SceneConnectionPolyline {
    pub edge_id: String,
    pub domain: String,
    pub edge_type: String,
    pub label: Option<String>,
    pub breaker_slot: Option<String>,
    pub cable_type: Option<String>,
    pub amperage: Option<u32>,
    pub source_node_id: String,
    pub source_label: String,
    pub source_asset_id: Option<String>,
    pub target_node_id: String,
    pub target_label: String,
    pub target_asset_id: Option<String>,
    pub verification_tier: String,
    pub points_bldg_z_up: Vec<[f64; 3]>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TwinSceneResponse {
    pub floors: Vec<SpatialElement>,
    pub rooms: Vec<SpatialElement>,
    pub room_shells: Vec<RoomShellDescriptor>,
    pub equipment: Vec<SceneEquipmentItem>,
    pub connections: Vec<SceneConnectionPolyline>,
    pub pending_detections_count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct RoomShellDescriptor {
    pub room_id: String,
    pub floor_id: Option<String>,
    pub name: String,
    pub glb_url: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemConnectionDetail {
    pub edge_id: String,
    pub direction: String, // "upstream" or "downstream"
    pub domain: String,
    pub edge_type: String,
    pub peer_node_id: String,
    pub peer_node_type: String,
    pub peer_label: String,
    pub peer_asset_id: Option<String>,
    pub verification_tier: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AssetServicePageResponse {
    pub asset: PhysicalAsset,
    pub specs: Value,
    pub provenance: ProvenanceRecord,
    pub room: Option<SpatialElement>,
    pub model_3d: Option<Equipment3DModel>,
    pub device_binding: Option<DeviceSpatialBinding>,
    pub connections: Vec<SystemConnectionDetail>,
    pub parts: Vec<AssetPart>,
    pub maintenance: Vec<MaintenanceRecord>,
    pub documents: Vec<MediaDocument>,
}
