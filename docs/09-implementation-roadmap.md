# 09 — Phased Implementation Roadmap, Risks & Decision Log

This roadmap translates the Phase 0 architecture into incremental, verifiable delivery milestones. Each phase delivers immediate operational value to Sentinel without waiting for 100% of physical data to be captured.

---

## 1. Phased Execution Plan

```mermaid
flowchart LR
    P0["Phase 0: Architecture & PoCs (Complete)"] --> P1["Phase 1: Pilot Room + Core Repo Binding"]
    P1 --> P2["Phase 2: Whole-House Architectural Shell (ML0->ML1)"]
    P2 --> P3["Phase 3: Sentinel Live 3D/2D Viewer + Device Integration"]
    P3 --> P4["Phase 4: Infrastructure Layers, Framing Docs & MCP (ML2->ML3)"]
    P4 --> P5["Phase 5: Exterior, Terrain, Property & Long-Term Ops (ML4)"]
```

### Phase 0 — Research, Architecture, Standards & PoCs *(Current — Complete)*
- **Deliverables:** Charter, tech evaluation, pipeline SOP, iPhone capture guide, inventory templates, canonical IFC+SQLite data model, coordinate/accuracy spec, NAS versioning strategy, Sentinel integration contracts, physical checklist, and 3 verified PoCs (Rust spatial core + GLB emitter, SQLite graph + R*Tree queries, manifest verifier).
- **Exit Criteria:** Homeowner reviews charter & confirms consequential decisions (`DEC-DT-01` through `DEC-DT-06`).

### Phase 1 — Spatial Foundations, Sentinel Capture iOS & Pilot Room *(1–2 weeks before full-house scanning)*
- **Goal:** Establish the 8-frame coordinate registration pipeline and validate **Sentinel Capture** + `.scpkg` ingest end-to-end on **one representative pilot room** so full-house scanning preserves maximum raw sensor data on the first pass!
- **Work Items:**
  1. Attach Sentinel core repository; reconcile exact Diesel migrations (`0001_digital_twin_core` + `0002_spatial_observations`), Device/House Registry foreign keys, Command API DTOs, LAN `.scpkg` ingest endpoint, and MCP server registration.
  2. Configure NAS share (`01_raw/` through `07_archive/`) and verify SHA-256 manifest + `.scpkg` checksum workflows.
  3. Build & deploy minimal **Sentinel Capture** iOS prototype (`ios/SentinelCapture/`) to iPhone 18 Pro via Xcode (with optional printed 150 mm AprilTag `36h11` control markers) and verify pose-synced 4K + `sceneDepth` + `ARWorldMap` LAN upload.
  4. Ingest architectural floor plan and execute **Blueprint-to-LiDAR / Control-Point alignment** (`Sim(2)` + `SE(3)` Kabsch SVD + LOOCV residual check).
  5. Capture pilot room (both `Sentinel Capture` `.scpkg` and RoomPlan USDZ + 4 manual laser measurements), save zone `ARWorldMap`, and test **cross-session relocalization** on a second visit.
  6. Run PDAL → CloudCompare → Blender/Bonsai IFC4.3 → `gltf-transform` (meshopt + KTX2) → SQLite sync on the pilot room.
- **Exit Criteria:** Pilot room passes dimensional verification (`RMSE ≤ 10 mm`, max span error `≤ 15 mm`), cross-session relocalization lands within `≤ 50 mm`, `.scpkg` LAN upload passes 100% SHA-256 verification, and pilot GLB compiles `< 1 MB` with 100% ID parity.

### Phase 2 — Whole-House Interior Architectural Shell (`ML0 → ML1`) *(2–4 weeks)*
- **Goal:** Establish the permanent canonical house datum and complete verified interior geometry for all floors.
- **Work Items:**
  1. Ingest original architectural floor plans & establish permanent physical origin `(0, 0, 0)` and `true_north_azimuth_deg`.
  2. Capture all interior rooms, hallway spines, and stairwell bridges systematically per floor.
  3. Register all floors in CloudCompare; verify multi-room closure against exterior laser spans (`±15 mm`).
  4. Author canonical `house_v1.0.0.ifc` in Blender + Bonsai (floors, rooms, walls, doors, windows, stairs, ceilings, permanent cabinetry/fixtures).
  5. Compile per-floor GLB chunks (`arch_floor_00..02.glb`) and populate `spatial_elements` + `spatial_bboxes_rtree`.
- **Exit Criteria:** Every room exists with stable `sentinel_element_id`, verified laser control checks logged, and all floors aligned vertically within `±10 mm`.

### Phase 3 — Sentinel Operational Viewer & Device Integration *(2–3 weeks)*
- **Goal:** Make the digital twin a daily operational interface inside Sentinel across desktop, mobile, and wall-tablet targets.
- **Work Items:**
  1. Build Sentinel `TwinViewport` (React Three Fiber + WebGPU/WebGL2 + `frameloop="demand"` + `three-mesh-bvh`).
  2. Implement core viewing modes: Orthographic Floor Plan, Floor-by-Floor, Dollhouse, Room Inspection, Device Inspection, Section Cutaway.
  3. Bind existing Sentinel Device Registry entries to 3D room/wall anchors (`device_spatial_bindings`).
  4. Connect live WebSocket state overlays (lights, switches, room temperatures, door sensors) and existing Command API controls.
  5. Wire UniFi Protect camera 3D FOV frustums + click-to-open live video feeds.
  6. Implement **Spatial Photograph Browser v1**: 2D floor-plan camera pins + FOV wedges, 3D camera frustums, "Enter Camera View" perspective match, and room/wall photo gallery.
  7. Integrate spatial search into Sentinel's Command Palette (`Cmd/Ctrl+K`).
- **Exit Criteria:** Wall-tablet profile runs idle at 0% GPU, interactive picking responds in `< 16 ms`, device commands flow 100% through existing Sentinel Command API without state duplication.

### Phase 4 — Infrastructure Layers, Framing Photos & MCP Spatial Reasoning (`ML2 → ML3`) *(3–5 weeks, incremental)*
- **Goal:** Transform the visual shell into a full engineering/infrastructure operating system.
- **Work Items:**
  1. Ingest electrical panel photos & circuit mapping → author `electrical` layer + backup generator transfer switch graph → enable circuit highlighting & outage-impact simulation.
  2. Ingest network rack/patch/jack mapping → author `networking` layer + Ethernet trace UI.
  3. Ingest plumbing shutoffs, well/water heater/septic docs & HVAC zone/duct docs → author `plumbing` & `hvac` layers.
  4. Ingest historical construction/framing photo archives (`nom-exif` + `exiftool` lossless metadata preservation) → run batch `COLMAP` burst SfM + `hloc`/`LightGlue`/`RoMa` cross-domain localization → finish isolated cavities in the **Manual 2D↔3D PnP Registration Workbench** → enable **Projective Photo-on-Wall ("X-Ray Framing") Overlay** and **Photographic Coverage Gap Heatmap**.
  5. Register physical assets, equipment manuals, warranties, and maintenance log entries.
  6. Deploy all 11 MCP spatial & observation tools (`schemas/mcp_spatial_tools.json`) in Sentinel's MCP Server.
- **Exit Criteria:** All 8 core spatial/infrastructure queries work via UI and MCP; inferred hidden paths render unmistakably dashed/translucent with provenance badges.

### Phase 5 — Exterior, Terrain, Property & Long-Term Capabilities (`ML4`) *(Ongoing / Seasonal)*
- **Goal:** Complete exterior envelope, lot topography, outdoor infrastructure, and future-ready extensibility.
- **Work Items:**
  1. Capture overcast, leaf-off exterior 3-ring photogrammetry + exterior scale spans; reconstruct locally (RealityCapture / Meshroom / Object Capture).
  2. Integrate property plat/survey, terrain grading, decks, driveway, drainage, well head, septic field, and outdoor cameras.
  3. Place the **Sentinel Modular PoE Weather Station** (`sentinel-weather-station`) CAD model at its verified exterior mast mount in the `environmental` layer.
  4. Enable Exploded Floor View, Exterior Orbit, and seasonal/historical revision snapshots.
- **Exit Criteria:** Full property twin operational; 3-2-1 backup & monthly SHA-256 manifest scrub automated.

---

## 2. Risk Register & Mitigations

| Risk | Severity | Likelihood | Mitigation |
| :--- | :--- | :--- | :--- |
| **LiDAR SLAM drift across long spans / multi-floor stairs** | High | High | Split scans into `<35 m²` loop-closed rooms + stairwell bridges; anchor every room with independent laser measurements; snap IFC walls to verified spans. |
| **False precision on concealed behind-drywall utilities** | High | Medium | Strict schema check (`verification_tier` mandatory on every node/edge) + visual dashed/translucent rendering for `inferred` runs + mandatory provenance field in MCP responses. |
| **3D asset bloat breaking wall-tablet performance** | High | Medium | Automated CI/CLI triangle & VRAM budgets (`≤150k tris / ≤120 MB VRAM` tablet tier), floor/layer GLB chunking, meshopt + KTX2, `frameloop="demand"`. |
| **ID churn breaking device bindings & historical photos** | High | Low | Immutable `sentinel_element_id` policy; deprecated/demolished elements marked `lifecycle_status='demolished'` rather than deleted; automated GLB-to-SQLite ID parity gate. |
| **Sentinel core repo schema divergence** | Medium | Medium | Decoupled trait/table adapter design; zero destructive edits to existing Device/House tables; reconcile cleanly in Phase 1 before writing production Rust code. |
| **NAS bit-rot or loss of irreplaceable framing/raw scans** | High | Low | Read-only `01_raw/` snapshots + SHA-256 manifest verification CLI + encrypted offsite 3-2-1 backup (`restic`/`borg`). |

---

## 3. Architecture Decision Log (Phase 0)

| ADR | Decision | Status | Reversible? |
| :--- | :--- | :--- | :--- |
| **ADR-001** | Separate 7 domains; 3D mesh is a compiled projection, never source of truth | Adopted | Foundational |
| **ADR-002** | Canonical BIM format = **IFC4.3** authored in **Blender + Bonsai** | Proposed Default (DEC-DT-04) | Moderately (IFC is portable to FreeCAD) |
| **ADR-003** | Runtime spatial & graph DB = **SQLite + Diesel + R*Tree** (same DB as Sentinel) | Adopted | High |
| **ADR-004** | Browser renderer = **React Three Fiber + Three.js (`WebGPURenderer`/WebGL2)** with `frameloop="demand"` | Adopted | Moderately |
| **ADR-005** | Runtime geometry = **chunked glTF 2.0 `.glb`** with **`EXT_meshopt_compression`** + **KTX2** | Adopted | High (recompilable from IFC) |
| **ADR-006** | Coordinate frame = **Right-handed Z-up meters** internally; `-90° X` transform to Y-up glTF | Proposed Default (DEC-DT-05) | Low once coordinates recorded |
| **ADR-007** | Binary asset storage = **Content-addressed NAS + Git-tracked SHA-256 manifests** (no Git LFS) | Proposed Default (DEC-DT-03) | High |
| **ADR-008** | Defer custom Rust→WASM browser geometry until Phase 4+ (use Rust backend + existing codec WASMs) | Adopted | High |
| **ADR-009** | Standardize on open `.scpkg` Spatial Capture Packages & build native SwiftUI/ARKit **Sentinel Capture** companion app with dual ARKit/RoomPlan modes | **Approved (DEC-DT-07)** | High (third-party apps remain valid fallback) |
| **ADR-010** | Separate immutable raw sensor observations (`spatial_observations`) from versioned derived registrations (`observation_registrations`) with 6-state uncertainty taxonomy | Adopted | Foundational |
| **ADR-011** | Hybrid CV stack: Rust (`nalgebra`, `nom-exif`) in Sentinel backend for transforms/ingest/manual PnP + isolated Python worker for batch `COLMAP`/`hloc`/`LightGlue`/`RoMa` | Adopted | High |
| **ADR-012** | Use 150.0 mm AprilTag `36h11` removable fiducial cards (`IDs 0–9`) at doorway/stair/panel control landmarks during initial scanning | **Approved (DEC-DT-08)** | High (removable cards) |
