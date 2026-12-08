export interface SpatialElement {
  id: string;
  parent_id: string | null;
  element_type: string;
  layer: string;
  name: string;
  description: string | null;
  origin_x: number;
  origin_y: number;
  origin_z: number;
  glb_chunk_key: string | null;
}

export interface PhysicalAsset {
  id: string;
  spatial_element_id: string | null;
  room_id: string | null;
  asset_category: string;
  name: string;
  manufacturer: string | null;
  model_number: string | null;
  serial_number: string | null;
  install_date: string | null;
  warranty_expires: string | null;
  expected_lifespan_years: number | null;
  status: string;
  provenance_id: string;
  specs_json: string;
}

export interface Equipment3DModel {
  id: string;
  physical_asset_id: string;
  spatial_element_id: string | null;
  equipment_class: string;
  model_tier: string;
  mount_type: string;
  glb_relative_path: string;
  glb_sha256: string;
  center_x: number;
  center_y: number;
  center_z: number;
  size_x: number;
  size_y: number;
  size_z: number;
  yaw_deg: number;
  pitch_deg: number;
  roll_deg: number;
  service_route: string;
  is_clickable: number;
}

export interface SceneEquipmentItem {
  model: Equipment3DModel;
  asset: PhysicalAsset;
  verification_tier: string;
  room_name: string | null;
  sentinel_device_id: string | null;
}

export interface SceneConnectionPolyline {
  edge_id: string;
  domain: string;
  edge_type: string;
  source_node_id: string;
  source_label: string;
  source_asset_id: string | null;
  target_node_id: string;
  target_label: string;
  target_asset_id: string | null;
  verification_tier: string;
  points_bldg_z_up: [number, number, number][];
}

export interface RoomShellDescriptor {
  room_id: string;
  floor_id: string | null;
  name: string;
  glb_url: string;
}

export interface TwinSceneResponse {
  floors: SpatialElement[];
  rooms: SpatialElement[];
  room_shells: RoomShellDescriptor[];
  equipment: SceneEquipmentItem[];
  connections: SceneConnectionPolyline[];
  pending_detections_count: number;
}

export interface ProvenanceRecord {
  id: string;
  verification_tier: string;
  source_type: string;
  capture_date: string | null;
  verification_status: string;
  estimated_accuracy_mm: number | null;
  confidence: number;
  notes: string | null;
}

export interface DeviceSpatialBinding {
  sentinel_device_id: string;
  layer: string;
  anchor_x: number;
  anchor_y: number;
  anchor_z: number;
  fov_horizontal_deg: number | null;
}

export interface SystemConnectionDetail {
  edge_id: string;
  direction: 'upstream' | 'downstream';
  domain: string;
  edge_type: string;
  peer_node_id: string;
  peer_node_type: string;
  peer_label: string;
  peer_asset_id: string | null;
  verification_tier: string;
}

export interface AssetPart {
  id: string;
  physical_asset_id: string;
  part_role: string;
  part_name: string;
  part_number: string | null;
  manufacturer: string | null;
  quantity_required: number;
  replacement_interval_days: number | null;
  last_replaced_at: string | null;
  next_due_at: string | null;
  estimated_cost_usd: number | null;
  notes: string | null;
}

export interface MaintenanceRecord {
  id: string;
  physical_asset_id: string;
  performed_at: string;
  maintenance_type: string;
  summary: string;
  performed_by: string | null;
  cost_usd: number | null;
  next_due_date: string | null;
  notes: string | null;
}

export interface MediaDocument {
  id: string;
  doc_category: string;
  title: string;
  nas_relative_path: string;
  mime_type: string;
  capture_date: string | null;
  notes: string | null;
}

export interface AssetServicePageResponse {
  asset: PhysicalAsset;
  specs: Record<string, unknown>;
  provenance: ProvenanceRecord;
  room: SpatialElement | null;
  model_3d: Equipment3DModel | null;
  device_binding: DeviceSpatialBinding | null;
  connections: SystemConnectionDetail[];
  parts: AssetPart[];
  maintenance: MaintenanceRecord[];
  documents: MediaDocument[];
}

export interface EquipmentDetection {
  id: string;
  source_package_id: string | null;
  source_frame_id: string | null;
  vision_backend: string;
  equipment_class: string;
  domain: string;
  suggested_name: string;
  room_hint: string | null;
  confidence: number;
  obb_3d_json: string | null;
  ocr_manufacturer: string | null;
  ocr_model_number: string | null;
  ocr_serial_number: string | null;
  ocr_specs_json: string;
  review_status: 'pending_review' | 'approved' | 'merged' | 'rejected';
  promoted_asset_id: string | null;
  review_notes: string | null;
  created_at: string;
}

export const DOMAIN_COLORS: Record<string, string> = {
  electrical: '#fabd2f',
  plumbing: '#83a598',
  hvac: '#8ec07c',
  networking: '#d3869b',
  security: '#fb4934',
  environmental: '#b8bb26',
  site: '#b8bb26',
  appliance: '#fe8019',
};
