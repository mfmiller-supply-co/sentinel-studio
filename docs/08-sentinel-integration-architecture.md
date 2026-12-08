# 08 — Sentinel Integration Architecture

The digital twin is an integral subsystem of **Sentinel**, never a parallel home management application. This document defines exact integration boundaries across Sentinel's backend (Rust/Tokio/SQLite+Diesel), real-time transport (WebSockets), Command API, Command Palette, MCP server, and React/TypeScript/TanStack/Tailwind frontend.

> **Adapter Note:** Because Sentinel's core server repository was not mounted in this workspace during Phase 0, all integration points are specified as clean, trait-based Rust boundaries and typed JSON/REST/WS/MCP contracts ready to drop directly into the Sentinel workspace in Phase 1.

---

## 1. System Integration Topology

```mermaid
flowchart LR
    subgraph Core["Existing Sentinel Core (Authoritative Operational Layer)"]
        DR["Device Registry"]
        HR["House Registry"]
        CMD["Command API"]
        WS["WebSocket Telemetry Hub"]
        CP["Command Palette Search"]
        MCP["Sentinel MCP Server"]
        CAM["UniFi Protect / Camera Stream Proxy"]
    end

    subgraph Twin["New Sentinel Digital Twin Module (Spatial & Infrastructure Layer)"]
        DB["SQLite + Diesel (spatial_elements, R*Tree, system_nodes/edges, assets, docs)"]
        SVC["Rust Spatial Query & Graph Service (Tokio)"]
        STATIC["Local Asset Server (HTTP Range + ETag for chunked .glb & docs)"]
    end

    subgraph UI["Sentinel Web UI (React + TypeScript + TanStack + Tailwind)"]
        R3F["React Three Fiber Viewport (WebGPU / WebGL2, frameloop=demand)"]
        INSPECT["Inspector Drawer (Device Controls, Circuits, Maintenance, Docs)"]
        LAYERS["Layer & View-Mode Toolbar"]
    end

    SVC --> DB
    SVC -. "reads device state by sentinel_device_id" .-> DR
    SVC -. "aligns rooms/floors" .-> HR
    MCP --> SVC
    CP --> SVC

    R3F -- "TanStack Query: manifest, spatial metadata, graph queries" --> SVC
    R3F -- "Streams chunked GLB (meshopt+KTX2)" --> STATIC
    R3F -- "Live state updates (temps, switches, power, alerts)" --> WS
    INSPECT -- "Dispatches control actions" --> CMD
    INSPECT -- "Opens live RTSP/WebRTC feed" --> CAM
    INSPECT -- "Opens framing photos / manuals" --> STATIC
```

---

## 2. Authoritative Ownership Boundaries

| Data Concern | Authoritative Owner | Digital Twin's Relationship |
| :--- | :--- | :--- |
| Device capabilities, online status, live state, control commands | **Sentinel Device Registry & Command API** | Stores ONLY `device_spatial_bindings(sentinel_device_id, room_id, anchor_xyz, mount_element_id, fov)`. Never caches mutable device state in SQLite. |
| Canonical floor/room names & House Registry metadata | **House Registry ↔ `spatial_elements`** | 1:1 link between Sentinel House Registry room IDs and `spatial_elements(id)` (`element_type = 'room'`). |
| Physical geometry, coordinates, walls, circuits, cables, pipes, valves, ducts, framing photos, maintenance history | **Digital Twin Module (`sentinel-spatial`)** | Owns IFC pipeline, GLB chunks, SQLite spatial/infrastructure tables, and NAS manifest resolution. |
| Live sensor values (temperature, watts, motion, door contact) | **Sentinel WebSocket Hub / Telemetry** | Pushed to browser via existing WS subscription; React maps `device_id` → 3D anchor / room tint in memory. |

---

## 3. Rust Backend Crate & HTTP/WS API Contract

Add a workspace crate `crates/sentinel-twin` (or module `spatial/`) exposing:

### 3.1 Core Rust Trait Boundary
```rust
#[async_trait]
pub trait SpatialService: Send + Sync {
    async fn get_runtime_manifest(&self) -> Result<RuntimeManifest, TwinError>;
    async fn get_element(&self, element_id: &str) -> Result<SpatialElementDetail, TwinError>;
    async fn devices_in_room(&self, room_id: &str) -> Result<Vec<RoomDeviceBinding>, TwinError>;
    async fn circuit_outlets(&self, circuit_id: &str) -> Result<CircuitTopology, TwinError>;
    async fn trace_network_jack(&self, jack_id: &str) -> Result<NetworkTrace, TwinError>;
    async fn locate_water_shutoff(&self, target_room_or_fixture: Option<&str>) -> Result<ShutoffResult, TwinError>;
    async fn hvac_zone_for_room(&self, room_id: &str) -> Result<HvacZoneDetail, TwinError>;
    async fn power_outage_impact(&self, include_backup_generator: bool) -> Result<OutageImpactReport, TwinError>;
    async fn wall_documents(&self, element_id: &str, category: Option<&str>) -> Result<Vec<MediaDocument>, TwinError>;
    async fn asset_maintenance(&self, asset_id: &str) -> Result<Vec<MaintenanceRecord>, TwinError>;
    async fn search_spatial(&self, query: &str, layer: Option<&str>, limit: usize) -> Result<Vec<SearchHit>, TwinError>;
    async fn elements_in_bbox(&self, min: [f64; 3], max: [f64; 3]) -> Result<Vec<SpatialElementSummary>, TwinError>;
}
```

### 3.2 REST Endpoints (Mounted under `/api/v1/twin/...`)
- `GET /api/v1/twin/manifest` — Active release `runtime-manifest.json` (chunk URLs, bounds, layers, floors, SHA-256 ETags).
- `GET /api/v1/twin/assets/{release}/{chunk}.glb` — Immutable static GLB serving with `Cache-Control: public, max-age=31536000, immutable` and `ETag`.
- `GET /api/v1/twin/media/{document_id}` — Authenticated local streaming of framing photos, manuals, and invoices from NAS.
- `GET /api/v1/twin/elements/{id}` — Full element detail, provenance badge, linked docs, assets, and system connections.
- `GET /api/v1/twin/rooms/{room_id}/summary` — Room dimensions, devices (joined with live Device Registry summary), HVAC zone, temperature sensors, electrical circuits.
- `GET /api/v1/twin/systems/electrical/circuits/{id}` — Full panel → breaker → circuit → outlets/fixtures graph + highlight IDs.
- `GET /api/v1/twin/systems/electrical/outage-impact?backup_active=true|false` — Power outage simulation report.
- `GET /api/v1/twin/systems/networking/jacks/{id}/trace` — Wall jack → Ethernet cable → patch port → switch port trace.
- `GET /api/v1/twin/systems/plumbing/shutoffs` — All shutoff valves + affected downstream fixtures.
- `GET /api/v1/twin/systems/hvac/rooms/{room_id}` — HVAC zone, thermostat, registers, air handler.
- `GET /api/v1/twin/assets/{asset_id}/maintenance` — Service history + upcoming maintenance schedule.
- `GET /api/v1/twin/search?q=...` — Fast SQLite FTS5/LIKE search federated directly into Sentinel's **Command Palette** (`Cmd/Ctrl+K` → jump camera directly to any room, breaker, valve, camera, cable, or appliance!).
- `POST /api/v1/capture/packages/{package_id}/files` — Local LAN ingest endpoint for **Sentinel Capture** `.scpkg` bundles with SHA-256 verification.
- `GET /api/v1/twin/observations` / `POST /api/v1/twin/observations/{id}/correspondences/solve` / `GET /api/v1/twin/coverage/gaps` / `GET /api/v1/twin/worldmaps/{zone}` — Spatial Photograph Browser, manual 2D↔3D PnP correction workbench, coverage gap detection, and cross-session `ARWorldMap` sync (see [14-spatial-photograph-browser.md](14-spatial-photograph-browser.md)).

### 3.3 Live Operational Control & WebSocket Integration
- **Selecting a Device in 3D:** Picking a device mesh/pin returns `sentinel_device_id` → opens Sentinel's existing Device Inspector Drawer → renders existing Sentinel device controls → clicking "Toggle / Set Dimmer / Set Setpoint" sends the standard **existing Sentinel Command API** mutation (`POST /api/v1/commands` or equivalent). Zero duplicate command paths!
- **WebSocket Delta Projection:** Existing Sentinel WS events (`device.state_changed`, `sensor.reading`, `camera.motion`, `energy.circuit_load`) update a lightweight Zustand/TanStack store keyed by `sentinel_device_id`. The R3F scene subscribes selectively and calls `invalidate()` (`frameloop="demand"`) only when a visible pin, room thermal heatmap, or circuit load color actually changes.
- **UniFi Protect Camera Feeds:** Clicking a camera icon or its 3D FOV frustum opens Sentinel's existing camera live-view modal/drawer directly anchored to that physical location.

---

## 4. MCP Server Spatial Context Contract

Exposing the digital twin through Sentinel's existing **MCP Server** unlocks spatial reasoning and AI-assisted home diagnostics (e.g., *"Which breaker feeds the kitchen island outlets, and show me the framing photo behind that wall?"* or *"If grid power fails while the generator is running, does my network rack stay online?"*).

Complete JSON Schema definitions for all 9 MCP tools live in [schemas/mcp_spatial_tools.json](../schemas/mcp_spatial_tools.json):
1. `twin_search` — Find any room, wall, device, breaker, valve, cable, or physical asset by name/label.
2. `twin_get_room_context` — Return room geometry, devices, HVAC zone, circuits, and linked docs.
3. `twin_trace_electrical_circuit` — Trace panel/breaker/circuit to every outlet, switch, and fixture.
4. `twin_analyze_power_outage` — Compute exact list of rooms, assets, and Sentinel devices losing power (with or without backup transfer).
5. `twin_trace_network_path` — Trace Ethernet wall jack ↔ cable ↔ patch panel ↔ switch port (including PoE status).
6. `twin_locate_plumbing_shutoff` — Locate main/branch shutoff valves and downstream affected fixtures.
7. `twin_get_hvac_zone` — Identify HVAC zone, thermostat, sensors, and conditioning equipment for a room.
8. `twin_find_documentation` — Retrieve framing/construction photos, plans, and manuals anchored to a wall, room, or asset.
9. `twin_get_asset_maintenance` — Fetch maintenance history, warranty status, and next due service for physical equipment.
10. `twin_find_spatial_observations` — Query registered photographs by room, wall, asset, date range, and registration status, returning camera pose, FOV, uncertainty (`pos_uncertainty_m`, `rot_uncertainty_deg`), and raw media path.
11. `twin_get_photo_coverage_gaps` — Identify rooms, walls, or physical assets lacking verified or framing photographic coverage.

Every MCP tool response **MUST** include each element's `verification_tier` (`measured` | `documented` | `inferred` | `unknown`) and `estimated_accuracy_mm` so AI diagnostics never present inferred behind-wall routing as verified truth!

---

## 5. Frontend Visualization Architecture (React + TanStack + Tailwind + R3F)

### 5.1 Supported Viewing Modes

| Viewing Mode | Camera / Scene Implementation | Primary Use Case |
| :--- | :--- | :--- |
| **Exterior Orbit** | Perspective camera orbiting `site_terrain.glb` + `exterior_shell.glb` with sun/azimuth indicator | Overall property awareness, outdoor cameras, weather station, roof/solar |
| **Floor-by-Floor View** | Active `arch_floor_XX.glb` visible; upper floors hidden cleanly (no jagged cuts) | Daily home operations & device control |
| **Orthographic Floor Plan** | Top-down `OrthographicCamera` + crisp architectural edge lines (`<Edges>`) + room labels & temperature badges | Fast wall-tablet dashboard & mobile overview |
| **Dollhouse View** | Perspective 45° isometric-like orbit with exterior walls back-face culled or clipped at `Z = floor_top` | Intuitive multi-room spatial navigation |
| **Exploded Floor View** | Smoothly animates vertical `Y` offset between floor groups (`+2.5 m` per story) | Inspecting stacked plumbing risers, stairwells, and multi-floor wiring |
| **Interior Walkthrough** | First-person / click-to-teleport camera locked to eye height (`FFL + 1.60 m`) inside rooms | Verifying line-of-sight, camera placement, furniture/renovation checks |
| **Infrastructure Isolation** | Architectural shell switches to 15% translucent wireframe/ghost shader; toggled infrastructure layers (`electrical`, `plumbing`, `hvac`, `networking`) render solid/color-coded (inferred runs dashed!) | Emergency valve/breaker location, circuit highlighting, cable tracing |
| **Room Inspection** | Smooth `<CameraControls>` fly-to room bounding box + open Room Inspector Drawer | Checking room devices, temperature, HVAC zone, and outlets |
| **Device Inspection** | Fly-to device 3D anchor + highlight upstream electrical circuit & network cable + open Device Control Drawer | Controlling/diagnosing a specific device or opening camera feed |
| **Section & Cutaway Views** | Interactive X/Y/Z WebGPU/WebGL clipping planes (`gl.localClippingEnabled = true`) with slider | Inspecting stair framing, basement-to-main-floor penetrations, wall cavities |

### 5.2 Multi-Device Performance Budgets (Desktop / Mobile / Wall Tablet)

| Target Device | Renderer Profile | Max Visible Triangles | Max GPU VRAM | Frame Strategy |
| :--- | :--- | :--- | :--- | :--- |
| **Desktop Workstation** | WebGPU (fallback WebGL2), 2048px KTX2, soft shadows, MSAA | ≤ 500k | ≤ 400 MB | `frameloop="demand"` (60 FPS on interaction) |
| **Mobile Phone (iOS/Android)** | WebGPU/WebGL2, 1024px KTX2, baked AO (no real-time shadow maps) | ≤ 200k | ≤ 150 MB | `frameloop="demand"`, default to Orthographic Floor Plan or Single-Floor Dollhouse |
| **Wall-Mounted Tablet (Always-On)** | WebGPU/WebGL2, 1024px KTX2, flat/unlit architectural + AO shading, `dpr={[1, 1.5]}` | ≤ 150k | ≤ 120 MB | **`frameloop="demand"`** (0% GPU idle, redraw only on touch or WS delta), instant fallback to 2D SVG Floor Plan if needed |
