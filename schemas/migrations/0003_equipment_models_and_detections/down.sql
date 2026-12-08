-- Rollback for migration 0003_equipment_models_and_detections
PRAGMA foreign_keys = ON;

DROP TABLE IF EXISTS asset_consumables_and_parts;
DROP TABLE IF EXISTS equipment_detection_queue;
DROP TABLE IF EXISTS equipment_3d_models;
