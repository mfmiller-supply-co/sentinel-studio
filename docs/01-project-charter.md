# 01 — Project Charter: Sentinel Residential Digital Twin

| Field | Value |
| :--- | :--- |
| **Project Name** | Sentinel Residential Digital Twin (`sentinel-digital-twin`) |
| **Phase** | Phase 0 — Research, Architecture, and Planning |
| **Date** | 2026-12-06 |
| **Owner** | Homeowner / Sentinel Architect |
| **Ecosystem** | Sentinel Home Operating System (Rust / Tokio / SQLite+Diesel / React+TS+TanStack+Tailwind / WebSockets / MCP) |
| **Lifecycle Horizon** | Multi-decade (20+ years, evolving alongside physical renovations and infrastructure upgrades) |

---

## 1. Mission Statement

Establish a durable, accurate, interactive, locally owned 3D and semantic digital twin of the residence and surrounding property that serves as the **spatial operating layer of Sentinel**.

Unlike a static architectural render or consumer smart-home floor plan widget, this system connects the physical building envelope, hidden structural and MEP (mechanical, electrical, plumbing) infrastructure, networking topology, physical equipment, historical construction records, connected devices, and live operational telemetry into a single queryable, inspectable spatial foundation.

---

## 2. Core Design Principles

1. **Accuracy Over Photorealism:** This is an engineering and home-operations interface, not a video game. Dimensional fidelity, clear structural legibility, and truthful uncertainty labeling always outrank cinematic rendering effects.
2. **Mesh Is Not Truth:** The 3D glTF/GLB mesh is a *compiled runtime view*. Semantic topology, room membership, circuits, plumbing valves, network runs, and asset records live in canonical open data (IFC4.3 + SQLite/Diesel).
3. **Explicit Epistemic Provenance:** Every element carries a verification tier (`measured`, `documented`, `inferred`, `unknown`), estimated accuracy (`±mm`), source reference, and capture date. Inferred hidden infrastructure (e.g., an electrical run reconstructed between two framing photos) must never be rendered or queried as verified fact.
4. **Progressive Refinement Without Churn:** Physical source material arrives incrementally over months or years. Stable canonical identifiers (`sentinel_element_id` + IFC `GlobalId`) must survive geometry edits, re-scans, and model revisions.
5. **Local Ownership & Open Standards:** All processing, storage, and runtime serving run locally (workstation + NAS + Sentinel host). Zero mandatory cloud services, zero proprietary lock-in, zero recurring subscriptions required to view, edit, or export our own home's data.
6. **Single Source of Operational Truth:** Sentinel's existing Device Registry remains authoritative for device capabilities, state, and control commands. The digital twin stores *where* devices live and *what infrastructure feeds them*, never duplicating operational state.
7. **Multi-Device Ergonomics:** The interactive 3D and 2D operational interface must run smoothly on desktop workstations, mobile browsers, and Sentinel's future wall-mounted tablet interface.

---

## 3. Scope

### In Scope (Phases 0–5)
- **Phase 0 (Current):** Repository structure, architecture & technology decisions, capture SOP, source inventory templates, canonical spatial/semantic data model, coordinate & accuracy spec, NAS asset storage strategy, Sentinel integration contracts, roadmap, physical collection checklist, and isolated technical PoCs.
- **Building & Site Representation:** Property boundary, terrain/grading, foundation, framing/structure, floors/elevations, rooms/spaces, walls, doors, windows, stairs, ceilings, roof, permanent fixtures, major appliances, and optional non-structural furniture.
- **10 Toggleable Infrastructure & Context Layers:** Architectural, Electrical, Networking, Plumbing, HVAC, Security (UniFi Protect FOVs/sensors), Environmental (including the Sentinel PoE Weather Station), Energy, Property, and Documentation.
- **Spatial & Graph Querying:** Deterministic SQL/Rust queries over containment (`room -> floor -> building`), connectivity (`outlet -> circuit -> breaker -> panel`, `jack -> cable -> patch -> switch`), impact analysis (power outage / water shutoff), documentation lookup, and maintenance history.
- **Spatial Registration & Sentinel Capture:** 8-frame coordinate transformation graph (`WGS84` ↔ `Property` ↔ `Building` ↔ `Floor` ↔ `Blueprint` ↔ `ARKit` ↔ `Camera` ↔ `glTF`), native Swift/SwiftUI/ARKit/RoomPlan **Sentinel Capture** companion app emitting open `.scpkg` bundles over LAN, persistent raw-vs-derived spatial observations, historical framing photo localization (`COLMAP` / `hloc` / `LightGlue` / `RoMa` / manual PnP), and the **Spatial Photograph Browser** (floor-plan FOV wedges, 3D frustums, projective X-ray wall overlays, and coverage-gap analysis).
- **Sentinel Integration:** Live device overlays via WebSocket, device control via existing Command API, camera feed launch, command palette search, and MCP spatial tools for AI-assisted diagnostics.

### Out of Scope (Explicit Non-Goals)
- Building a custom CAD/BIM authoring engine from scratch (we use mature open tools: Blender + Bonsai / FreeCAD + CloudCompare).
- Survey-grade legal property boundary certification (GIS/plat/survey data is imported as `documented` reference, not a replacement for a licensed land surveyor).
- Photorealistic ray-traced real-time interior rendering on low-power tablets.
- Premature implementation of future planning modules (solar simulation, AR overlays, renovation structural FEA) during initial phases—though foundational data structures must keep them cleanly unblocked.

---

## 4. Workspace Context & Explicit Assumptions

During Phase 0 repository inspection (`c:\Users\mattm\Projects\sentinel`), the active workspace contained the **Sentinel Modular PoE Weather Station** CAD/engineering package (`specifications/`, `cad/`, `references/`, `tests/`), not the Sentinel core server/frontend repository.

Accordingly, Phase 0 documents the following **explicit, reversible assumptions** until the Sentinel core repository is connected:
- **A-01 (Sentinel Core Stack):** Backend is Rust + Tokio + SQLite + Diesel; frontend is React + TypeScript + TanStack (Router/Query) + Tailwind CSS; live updates flow over WebSockets; control flows through a typed Command API; AI context is exposed via an MCP server.
- **A-02 (Device & House Registries):** Sentinel maintains canonical string/UUID identifiers (`device_id`, `room_id`/`zone_id`) in SQLite. Our spatial schema references these via nullable foreign keys / external binding tables so integration requires zero destructive changes to existing tables.
- **A-03 (Local Hardware):** Workstation runs Windows (confirmed: Windows OS, Rust 1.98, Python 3.12); user captures with an iPhone 18 Pro; a local NAS is available (or planned) for large binary asset storage.
- **A-04 (Climate & Region):** Consistent with the Sentinel Weather Station spec, the residence is a four-season single-family property in Pennsylvania, USA (relevant to exterior seasonal capture timing, leaf-off terrain photography, and mechanical systems like well/septic/heat pump/generator).

---

## 5. Consequential Decisions Requiring Homeowner Input

Reversible technical defaults have been chosen autonomously and recorded throughout `docs/`. The following **consequential decisions** benefit from homeowner confirmation before Phase 1 ingest begins:

| ID | Decision | Proposed Default | Why Input Matters |
| :--- | :--- | :--- | :--- |
| **DEC-DT-01** | **Repository placement** | Keep `digital-twin/` as a workspace crate/module inside the Sentinel core monorepo once linked (currently staged cleanly inside `sentinel/digital-twin/`) | Determines CI, Diesel migration directory, and shared TypeScript package imports |
| **DEC-DT-02** | **Workstation GPU & OS for local photogrammetry** | Windows PC with NVIDIA CUDA GPU → RealityScan/RealityCapture (free <$1M revenue) or Meshroom; if Apple Silicon Mac is available → Apple Object Capture; if AMD/CPU-only → COLMAP/OpenMVS or LiDAR-first | Determines which local photogrammetry engine to install for Phase 1 exterior/object capture |
| **DEC-DT-03** | **NAS protocol & backup topology** | SMB/NFS mount (e.g., `\\nas\sentinel-twin\`) + SHA-256 content-addressed store + 3-2-1 backup (NAS snapshots + offline/encrypted offsite backup) | Determines asset sync tooling (`dvc` vs lightweight Rust/Python manifest sync CLI) |
| **DEC-DT-04** | **Primary BIM authoring tool** | **Blender + Bonsai (IfcOpenShell)** as primary IFC4.3 authoring & GLB export environment, with FreeCAD optional for mechanical/CAD assemblies | Sets the human workflow for dimensional cleanup and wall/MEP modeling |
| **DEC-DT-05** | **Coordinate system physical origin** | Southwest exterior foundation corner at Finished Floor Level (FFL) of Ground Floor = `(0, 0, 0)` | Permanent physical datum; changing it later requires transforming all coordinates |
| **DEC-DT-06** | **Sentinel core repo path & live schema** | Mount or provide Sentinel core repo in Phase 1 | Required to bind exact Diesel table names, Command API DTOs, and MCP server registration |
| **DEC-DT-07** | **macOS / Xcode availability for Sentinel Capture iOS** | **APPROVED (2026-12-06):** Mac with Xcode available — build and deploy native `Sentinel Capture` iOS app before full-house scanning so initial captures emit `.scpkg` pose-synced 4K+depth bundles on Day 1 | Unlocks full raw sensor preservation & `ARWorldMap` relocalization (plus Apple Object Capture if Apple Silicon) |
| **DEC-DT-08** | **Temporary AprilTag fiducials during initial scan** | **APPROVED (2026-12-06):** Print 10 reusable 150 mm AprilTag `36h11` fiducial cards (`IDs 0–9`) from `docs/fiducials/sentinel_apriltag_36h11_150mm_ids_00_09.pdf` for doorway/stair/panel landmarks | Enables automated ±3 mm cross-session & floor-to-floor alignment |

---

## 6. Phase 0 Acceptance Criteria

Phase 0 is complete when all of the following are satisfied:
- [x] Dedicated, collision-free project directory (`digital-twin/`) and documentation hierarchy created.
- [x] Comprehensive technology evaluation with justified recommendations and tradeoffs documented.
- [x] Reproducible local-first capture and processing pipeline specified from raw capture to runtime GLB.
- [x] Actionable, field-ready iPhone 18 Pro capture guide authored (interior, multi-floor, exterior, lighting, glass, QC).
- [x] Source material inventory templates (TOML + CSV) and naming conventions established.
- [x] Canonical spatial/semantic data model (IFC4.3 aligned + Diesel-ready SQLite schema with R*Tree) designed, separating all 7 architectural/operational concerns and supporting all 10 infrastructure layers and 8 core spatial queries.
- [x] Permanent coordinate system, transform specification, and dimensional verification protocol defined.
- [x] NAS-backed asset storage, immutability, and versioning strategy specified.
- [x] Sentinel integration architecture (Registries, Command API, WebSockets, Command Palette, MCP, React/R3F UI) contracted.
- [x] Phased roadmap with milestones, exit criteria, risk register, and unresolved questions published.
- [x] Isolated technical proofs of concept built and passing automated tests (Rust spatial core + GLB emitter, SQLite semantic graph + R*Tree queries, asset manifest integrity verifier).
- [x] Prioritized physical data collection checklist ready for immediate field use.

---

## 7. Known Limitations & Unresolved Questions

1. **Sentinel Core Schema Inspection Pending:** Actual Rust crate layout, Diesel `schema.rs`, WebSocket event envelope, and MCP tool registration macros were not present in this workspace and must be reconciled at the start of Phase 1.
2. **Unknown House Complexity & Square Footage:** Story count, split levels, attic/basement access, outbuildings, and lot acreage are not yet known; runtime triangle/VRAM budgets in `docs/08` use conservative mid-to-large single-family residential baselines (2,500–4,500 sq ft + 1–5 acre lot) and will be tuned once floor plans arrive.
3. **iPhone 18 Pro Sensor Specs & Local App Compatibility:** While Apple's RoomPlan and ARKit LiDAR pipelines remain backward-compatible across Pro generations, exact maximum LiDAR range and third-party app export behavior on iOS should be smoke-tested on a single room (Phase 1 pilot) before scanning the entire house.
4. **Workstation Hardware Profile:** GPU vendor (NVIDIA vs AMD vs Apple Silicon) and RAM capacity determine feasible local photogrammetry resolution and mesh decimation speed.
5. **Hidden Infrastructure Completeness:** Framing photos rarely cover 100% of concealed walls/ceilings; areas lacking photo/plan evidence must remain explicitly marked `inferred` or `unknown` until verified (e.g., via stud/wire tracer, thermal camera, or future renovation access).
