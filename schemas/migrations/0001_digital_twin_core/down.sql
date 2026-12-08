PRAGMA foreign_keys = OFF;

DROP TABLE IF EXISTS maintenance_records;
DROP TABLE IF EXISTS element_documents;
DROP TABLE IF EXISTS media_documents;
DROP TABLE IF EXISTS hvac_zone_rooms;
DROP TABLE IF EXISTS system_edges;
DROP TABLE IF EXISTS system_nodes;
DROP TABLE IF EXISTS device_spatial_bindings;
DROP TABLE IF EXISTS physical_assets;
DROP TABLE IF EXISTS spatial_bboxes_rtree;
DROP TABLE IF EXISTS spatial_elements;
DROP TABLE IF EXISTS provenance_records;

PRAGMA foreign_keys = ON;
