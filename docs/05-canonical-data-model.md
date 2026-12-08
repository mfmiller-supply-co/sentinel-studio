# 05 — Canonical Spatial & Semantic Data Model

## 1. Core Architectural Principle: The 3D Mesh Is Never the Source of Truth

A rendering mesh (`.glb`) is an optimized visual projection, not a database. Sentinel separates the residential digital twin into **seven strictly decoupled domains**:

| # | Domain | Authoritative Store | Role |
| :--- | :--- | :--- | :--- |
| 1 | **Architectural Geometry** | Canonical **IFC4.3** (`.ifc`) → compiled to chunked `.glb` | Physical shape, dimensions, openings, structural envelope, terrain |
| 2 | **Semantic Building Information** | IFC4.3 spatial hierarchy synced into SQLite (`spatial_elements`) | Property → Site → Building → Floor → Room → Wall/Opening/Fixture hierarchy with stable IDs |
| 3 | **Infrastructure Systems** | SQLite (`system_nodes`, `system_edges`, `electrical_circuits`, `network_runs`, `hvac_zones`, `plumbing_zones`) | Directed operational graphs for Electrical, Networking, Plumbing, HVAC, Security, Energy |
| 4 | **Physical Assets & Equipment** | SQLite (`physical_assets`, `maintenance_records`) | Make, model, serial number, warranty, install date, service history, manuals (whether smart or non-smart!) |
| 5 | **Connected Devices** | **Sentinel Device Registry (Authoritative)** linked via `device_spatial_bindings` | Maps Sentinel's existing `sentinel_device_id` to a room, physical element, 3D anchor `(x,y,z)`, and infrastructure upstream feeds—*zero duplication of device state* |
| 6 | **Live Telemetry** | **Sentinel WebSocket / Time-Series Store (Authoritative)** | Real-time states (on/off, temperature, watts, door open, camera motion) projected onto 3D anchors on demand |
| 7 | **Documentation & Historical Records** | NAS Content-Addressed Store + SQLite (`media_documents`, `element_documents`) | Framing photos anchored to specific walls, floor plans, panel photos, invoices, warranties, inspection PDFs |

---

## 2. BIM Standard Evaluation: Why Hybrid IFC4.3 + SQLite/Diesel?

Before designing custom schemas, we evaluated adopting **IFC4.3 (ISO 16739-1:2024)** directly vs. a custom relational/graph database:

- **Where IFC4.3 excels (Adopt for Authoring & Archival):**
  - Open ISO standard readable for decades across Blender/Bonsai, FreeCAD, Revit, Archicad, IfcOpenShell.
  - Native spatial containment hierarchy: `IfcSite` → `IfcBuilding` → `IfcBuildingStorey` → `IfcSpace` → `IfcElement`.
  - Native MEP entity taxonomy: `IfcElectricDistributionBoard`, `IfcProtectiveDevice`, `IfcOutlet`, `IfcCableSegment`, `IfcPipeSegment`, `IfcValve`, `IfcDuctSegment`, `IfcAirTerminal`, `IfcCommunicationsAppliance`, `IfcSensor`.
  - Native globally unique `GlobalId` (22-char base64 UUID) and custom property sets (`Pset_SentinelProvenance`).
- **Where raw IFC falls short for Sentinel Runtime:**
  - STEP ASCII `.ifc` files are slow to query ad-hoc for real-time home operations (e.g., "what loses power if generator transfer switch is active?").
  - IFC does not natively store Sentinel live device bindings, maintenance schedules, photo camera frustums, or fast SQLite spatial indexing.

**Hybrid Architecture (Best of Both Worlds):**
1. **IFC4.3 (`.ifc`)** is the canonical geometry and architectural semantics master.
2. **SQLite + Diesel** (extending Sentinel's existing database, using SQLite's built-in **`R*Tree`** virtual table for 3D AABB spatial indexing) is the live operational query database, synchronized deterministically from IFC + infrastructure manifests.
3. Every entity carries a **dual stable identifier**:
   - `id` (`sentinel_element_id`): Human-meaningful, permanent, URL/MCP-safe slug or ULID (e.g., `rm_fl01_kitchen`, `wl_fl01_kitchen_north`, `el_pnl_main`, `el_ckt_main_14`, `pl_vlv_main_shutoff`).
   - `ifc_global_id` (nullable `TEXT UNIQUE`): Exact 22-character IFC `GlobalId` when backed by an IFC element.
   - **Immutability Rule:** Once assigned, a `sentinel_element_id` is **never reused**. If a wall is demolished during a future renovation, its `lifecycle_status` transitions from `active` → `demolished` (`valid_to` timestamp recorded), preserving decades of historical photos and maintenance records!

---

## 3. Entity-Relationship Model

```mermaid
erDiagram
    spatial_elements ||--o{ spatial_elements : "parent_id (Site->Bldg->Floor->Room->Wall)"
    spatial_elements ||--|| spatial_bboxes_rtree : "3D AABB index (x,y,z)"
    spatial_elements ||--o{ provenance_records : "has epistemic provenance"
    spatial_elements ||--o{ physical_assets : "located_in / mounted_on"
    spatial_elements ||--o{ device_spatial_bindings : "room_id / mount_element_id"
    spatial_elements ||--o{ element_documents : "wall/room/asset docs & photos"
    media_documents ||--o{ element_documents : "referenced by"
    physical_assets ||--o{ maintenance_records : "service history"
    physical_assets ||--o{ device_spatial_bindings : "optional smart twin"
    system_nodes ||--o{ system_edges : "source_node_id -> target_node_id"
    spatial_elements ||--o| system_nodes : "represents physical node"
    physical_assets ||--o| system_nodes : "represents equipment node"
```

---

## 4. Toggleable Infrastructure Layers (All 10 Domains)

Every `spatial_elements` row and `system_nodes` row belongs to a primary `layer` matching the 10 independently toggleable layers:

| Layer Key | Representative Entities & Nodes |
| :--- | :--- |
| `architectural` | Site, building, floors, rooms (`IfcSpace`), exterior/interior walls, framing, doors, windows, stairs, ceilings, roofs, foundation, permanent fixtures, optional furniture |
| `electrical` | Utility meter, main panel, subpanels, transfer switch, generator inlet, breakers, circuits (`120V/240V`, amperage, AFCI/GFCI), outlets, switches, hardwired fixtures, cable runs, future solar/battery inverter |
| `networking` | WAN demarc/ONT, router/gateway, switches, PoE budget, patch panel ports, structured Ethernet cables (Cat6/Cat6A, label, length), wall jacks, Wi-Fi APs, rack equipment |
| `plumbing` | Well/municipal main, pressure tank, main & branch shutoff valves, water heater, manifolds, hot/cold supply runs, DWV drain stacks, fixtures, septic tank & leach field |
| `hvac` | Heat pump condenser, air handler/furnace, plenum, zone dampers, supply/return trunks & branches, floor/wall registers, thermostats, remote temp sensors, HVAC zones |
| `security` | UniFi Protect cameras (with 3D mount pose + horizontal/vertical FOV cone & IR range), door/window contact sensors, motion/glass-break sensors, smart locks |
| `environmental` | Sentinel Modular PoE Weather Station (exterior mast mount), indoor temp/RH/CO₂/PM2.5/radon sensors, leak sensors |
| `energy` | CT clamps / circuit power monitors, battery storage, solar arrays/microinverters, backup power transfer groups (`backup_backed` flag on circuits/subpanels) |
| `property` | Lot boundaries, terrain contours, decks, patios, walkways, driveway, trees, drainage swales/French drains, septic field, well head, outbuildings |
| `documentation` | Anchored construction/framing photo stations (with 3D camera position + viewing direction vector), architectural sheets, manuals, warranties, inspection records |

---

## 5. Provenance & Uncertainty Taxonomy (First-Class Requirement)

Every spatial element and infrastructure edge links to a `provenance_records` row enforcing truthful engineering representation:

| Field | Type / Values | Purpose |
| :--- | :--- | :--- |
| `verification_tier` | `measured` \| `documented` \| `inferred` \| `unknown` | Distinguishes laser/LiDAR-verified facts from plan-only or estimated hidden runs |
| `source_type` | `laser_tape`, `lidar_scan`, `roomplan`, `photogrammetry`, `arch_plan`, `framing_photo`, `panel_directory`, `tone_tracer`, `visual_inspection`, `manual_estimate` | Exact evidence modality |
| `source_manifest_id` | `TEXT` (references raw NAS asset manifest / SHA-256) | End-to-end traceability back to immutable raw file |
| `capture_date` | ISO-8601 `YYYY-MM-DD` | When physical state was observed |
| `revision` | Integer (`1, 2, ...`) | Tracks progressive refinement (e.g., rev 1 `documented` from plan → rev 2 `measured` by laser) |
| `verification_status` | `unverified` \| `spot_checked` \| `verified` \| `disputed` \| `superseded` | QA sign-off state |
| `estimated_accuracy_mm` | `REAL` (nullable for `unknown`) | Quantified spatial uncertainty (e.g., `±3 mm`, `±20 mm`, `±150 mm`) |
| `confidence` | `REAL` (`0.0` to `1.0`) | Confidence score (e.g., `0.98` measured, `0.85` framing photo, `0.40` inferred cable path) |

**Visual Rendering Rule:** In the 3D/2D interface, `measured` infrastructure renders as solid geometry; `documented` renders with subtle hatching/badge; `inferred` renders as **dashed/translucent geometry with an explicit "Inferred" badge**; `unknown` renders only as an explicit uncertainty marker—never as false solid truth.

---

## 6. How the 8 Core Spatial & Infrastructure Queries Execute

All 8 required operational queries execute cleanly in **standard SQLite (Diesel)** with zero graph-database daemon required (proven in `pocs/semantic-graph-poc/`):

1. **Find all devices in a room:**
   Join `device_spatial_bindings` → `spatial_elements` (`room_id = :room_id`), returning `sentinel_device_id`, 3D anchor `(x, y, z)`, mount element, and provenance (live operational state merged in Rust from Device Registry).
2. **Find every outlet connected to an electrical circuit:**
   Traverse `system_edges` (`edge_type = 'powers'`) from the circuit node (`el_ckt_*`) down to all terminal `outlet` nodes, joining `spatial_elements` for room names & 3D coordinates.
3. **Identify the Ethernet cable serving a particular wall jack:**
   Recursive CTE walking `system_edges` (`edge_type IN ('terminates_at', 'patches_to', 'uplinks_to')`) from wall jack → cable (`net_cbl_*`) → patch panel port → switch port (with PoE capability).
4. **Locate the water shutoff valve (and blast radius):**
   Query `system_nodes` (`node_type = 'shutoff_valve'`) joined to `spatial_elements` for exact room/coordinates/access notes, PLUS recursive downstream traversal (`edge_type = 'supplies_water'`) to list every fixture fed by that valve.
5. **Identify the HVAC zone serving a room:**
   Join `hvac_zone_rooms` → `hvac_zones` → `system_nodes` to retrieve the zone's thermostat, temperature sensors, damper, registers, and air handler/heat pump.
6. **Determine which equipment/devices lose power during an outage:**
   Recursive CTE starting at the utility grid feed (`el_src_grid`), walking `powers` edges while **excluding** subtrees protected by a backup transfer switch/generator/battery (`backup_capable = 1` when backup mode is simulated), returning every affected `physical_asset`, `sentinel_device_id`, circuit, and room!
7. **Locate construction photographs associated with a particular wall:**
   Query `element_documents` joined to `media_documents` where `element_id = :wall_id` and `doc_category = 'framing_photo'`, returning NAS URI, SHA-256, capture date, camera 3D position, and viewing direction vector.
8. **Find maintenance records for a physical asset:**
   Query `maintenance_records` joined to `physical_assets` and `spatial_elements` ordered by `performed_at DESC`, including next scheduled due date and linked invoice/manual document IDs.

---

## 7. Diesel-Ready SQLite Schema

The complete, runnable SQLite migrations (including `spatial_bboxes_rtree` 3D spatial indexing, foreign key enforcement, and the persistent spatial observation / registration schema separating immutable raw sensor captures from versioned derived poses) live at:
- **Core Spatial, Infrastructure, Assets & Provenance (`0001`):**
  - [schemas/migrations/0001_digital_twin_core/up.sql](../schemas/migrations/0001_digital_twin_core/up.sql)
  - [schemas/migrations/0001_digital_twin_core/down.sql](../schemas/migrations/0001_digital_twin_core/down.sql)
- **8-Frame Coordinate Transforms, Control Points, `ARWorldMap`s & Persistent Spatial Observations (`0002`):**
  - [schemas/migrations/0002_spatial_observations/up.sql](../schemas/migrations/0002_spatial_observations/up.sql)
  - [schemas/migrations/0002_spatial_observations/down.sql](../schemas/migrations/0002_spatial_observations/down.sql)

See [11-spatial-registration-architecture.md](11-spatial-registration-architecture.md) for the 6-state observation registration accuracy taxonomy (`geographically_estimated`, `visually_registered`, `sensor_tracked`, `manually_registered`, `physically_verified`, `unresolved`).
