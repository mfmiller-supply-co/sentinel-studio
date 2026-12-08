# 03 — End-to-End Asset Acquisition & Processing Pipeline

This document specifies the reproducible, 100% local pipeline that converts heterogeneous, incrementally arriving physical source material into versioned canonical BIM models, SQLite semantic records, and optimized web-ready GLB runtime chunks.

---

## 1. Pipeline Architecture Overview

```mermaid
flowchart TD
    subgraph S0["Stage 0: Immutable Raw Intake (NAS /01_raw)"]
        R1["Architectural Plans & Surveys (PDF/DWG)"]
        R2["iPhone 18 Pro RoomPlan + LiDAR (USDZ/LAS/PLY)"]
        R3["Exterior & Object Photos (HEIC/DNG)"]
        R4["Framing / Construction & Panel Photos (JPG/HEIC)"]
        R5["Manual Reference Measurements (TOML/CSV)"]
        R6["Manuals, Specs, Maintenance Docs (PDF)"]
    end

    subgraph S1["Stage 1: Verification & Registration (NAS /02_processed)"]
        P1["SHA-256 Intake Hash & Inventory Manifest"]
        P2["PDAL Batch Clean (Voxel + SOR + Ground Filter)"]
        P3["Local Photogrammetry (RealityCapture / Meshroom / Object Capture)"]
        P4["CloudCompare Multi-Room & Multi-Floor Registration + Scale QA"]
        P5["2D Plan Georeferencing & Scale Calibration"]
    end

    subgraph S2["Stage 2: Canonical Authoring (NAS /03_canonical + Git)"]
        C1["Blender + Bonsai: Canonical IFC4.3 House Model (.ifc)"]
        C2["Stable Element ID Assignment (sentinel_element_id <-> IFC GlobalId)"]
        C3["Provenance & Accuracy Tagging (Pset_SentinelProvenance)"]
        C4["Infrastructure Topology Authoring (SQLite/TOML Seed Manifests)"]
    end

    subgraph S3["Stage 3: Runtime Compilation & QA (NAS /04_runtime)"]
        B1["IFC -> Chunked GLB Export (Floor + Infrastructure Layers, Z-up -> Y-up)"]
        B2["gltf-transform Optimization (meshopt + KTX2 + LOD0/1/2)"]
        B3["sentinel-twin-cli Audit (ID Parity, Bounding Boxes, Triangle/VRAM Budgets)"]
        B4["SQLite Metadata + R*Tree Index Sync"]
    end

    subgraph S4["Stage 4: Sentinel Runtime Serving"]
        RT1["Sentinel Rust Backend (HTTP Static GLB + Spatial API + MCP)"]
        RT2["React Three Fiber Viewer + Live WebSocket Overlays"]
    end

    R1 & R2 & R3 & R4 & R5 & R6 --> P1
    P1 --> P2 & P3 & P5
    P2 & P3 & P5 --> P4
    P4 --> C1
    R4 & R6 --> C4
    C1 --> C2 --> C3
    C3 & C4 --> B1
    B1 --> B2 --> B3 --> B4
    B3 & B4 --> RT1 --> RT2
```

---

## 2. Progressive Refinement Principle (Incremental Source Arrival)

Source material will not arrive all at once. Every stage supports **non-destructive progressive refinement** using five Maturity Levels (ML0–ML4):

| Maturity Level | Required Inputs | What Sentinel Can Deliver | What Remains Marked `unknown` / `inferred` |
| :--- | :--- | :--- | :--- |
| **ML0 — Footprint & Rooms** | Floor plan PDFs OR RoomPlan USDZ + key reference tape measurements | Orthographic 2D/3D floor plans, room containment queries, device-to-room placement | Wall thicknesses if unmeasured, hidden MEP, exterior roofline/terrain |
| **ML1 — Verified Interior Shell** | Room-by-room raw LiDAR scans + CloudCompare registration + manual laser measurements | Dimensionally verified interior walls, doors, windows, stairs, ceilings, accurate room volumes & cameras | Concealed framing, hidden cables/pipes, exterior site grading |
| **ML2 — Systems & Panels** | Electrical panel photos, breaker schedules, network patch mapping, HVAC/plumbing visual trace, equipment manuals | Electrical circuit/outage tracing, Ethernet jack-to-switch tracing, water shutoff tracing, HVAC zone queries, maintenance records | Exact behind-drywall routing paths (marked `inferred` unless framing photos exist) |
| **ML3 — Concealed As-Built** | Construction/framing photos georeferenced to walls/joists + photo-to-wall anchoring | Accurate framing bays, photo-verified hidden wire/pipe/duct runs (`documented`), wall-linked construction photo gallery | Unphotographed cavities (explicitly stay `inferred`/`unknown`) |
| **ML4 — Full Exterior & Property** | Exterior photogrammetry, lot survey/plat, terrain grading, septic/well/drainage maps, outbuildings, weather station | Full exterior orbit, camera outdoor FOVs, solar/roof geometry, septic/well/drainage layers, property maintenance | Sub-surface depths not trench-photographed (`inferred`) |

**Key Guarantee:** Advancing from ML0 → ML4 *refines* geometry and upgrades provenance (`documented` → `measured`, `inferred` → `documented`) without ever changing existing `sentinel_element_id` values or breaking bound Sentinel devices!

---

## 3. Stage-by-Stage Processing Specification

### Stage 0 — Raw Intake (Immutable)
- **Rule:** Raw files are **never edited in place**. Copy from iPhone/camera/scanner into `NAS:/sentinel-twin/01_raw/<capture_session_id>/`.
- Run `asset-manifest-cli ingest` (see PoC 3) to:
  1. Validate naming conventions (`inventory/naming_conventions.md`).
  2. Compute SHA-256 hashes of every raw artifact.
  3. Record EXIF timestamps, capture device, source category, and target floor/room in a Git-tracked manifest (`manifests/raw/<session_id>.manifest.json`).
  4. Mark raw directory read-only on NAS (and include in immutable ZFS/Btrfs snapshot schedule).

### Stage 1 — Preprocessing, Photogrammetry & Registration
1. **2D Floor Plans & Surveys:**
   - Rasterize architectural PDFs at 300 DPI (or extract vector DXF if CAD-exported).
   - Scale-calibrate against at least two orthogonal verified manual dimensions (or plan scale bar if manual check confirms ≤0.5% agreement).
   - Align to the canonical origin & north orientation (`docs/06-coordinate-system-and-accuracy.md`).
2. **Interior LiDAR Point Clouds (`*.las` / `*.ply`):**
   - Run **PDAL** batch script:
     - Convert to standardized `.laz` (meters, right-handed Z-up).
     - Remove statistical outliers (`filters.outlier`, `mean_k=12`, `multiplier=2.0`) to scrub window/mirror ghost rays.
     - Generate a 1 cm voxel-downsampled working cloud for fast authoring while keeping the full cloud archived.
3. **Exterior & Object Photogrammetry:**
   - Curate images (discard motion-blurred shots, verify EXIF focal length consistency, strip accidental glare frames).
   - Reconstruct locally in **RealityCapture** (Windows + NVIDIA) or **Meshroom** (OSS) or **Apple Object Capture** (Apple Silicon Mac).
   - **Mandatory Scale Calibration:** Assign at least **3 physical scale bars / measured baseline distances** (e.g., garage door width, foundation wall length, siding corner-to-corner) inside the photogrammetry project so real-world scale error is ≤0.5%.
   - Export dense point cloud (`.laz`/`.ply`) and textured reference mesh (`.obj` + PNG).
4. **Multi-Room & Multi-Floor Registration (CloudCompare):**
   - Import the calibrated floor plan (or anchor corridor/stairwell scan) as the fixed **Reference**.
   - Register adjacent room clouds via doorway overlap (minimum 2 m shared corridor/threshold geometry) using 4-point manual coarse alignment followed by **Fine ICP** (overlap 30–60%, fixed scale = 1.0 unless known drift check flags scaling).
   - Align upper/lower floors vertically via continuous **stairwell bridge scans** + **floor-to-floor vertical elevation measurements** (finished floor → ceiling + floor assembly thickness verified at stair opening).
   - Run **Cloud-to-Cloud (C2C) distance check** and verify registered wall-to-wall dimensions against manual laser measurements (`docs/06-coordinate-system-and-accuracy.md`).
   - Export horizontal cross-section slices at `+1.20 m` (mid-wall/windows) and `+0.30 m` (baseboards/outlets) above each floor's FFL as `.dxf` / `.ply` overlays for BIM authoring.

### Stage 2 — Canonical BIM Authoring (Blender + Bonsai / IFC4.3)
1. Load registered point cloud slices + calibrated floor plan underlay into **Blender + Bonsai**.
2. Create the IFC spatial hierarchy:
   - `IfcProject` → `IfcSite` (property + terrain) → `IfcBuilding` (main house, optional outbuildings) → `IfcBuildingStorey` (basement, main floor, upper floor, attic) → `IfcSpace` (every room/hall/closet/zone).
3. Model clean, orthogonal, manifold architectural elements (`IfcWall`, `IfcSlab`, `IfcDoor`, `IfcWindow`, `IfcStair`, `IfcRoof`, `IfcBeam`/`IfcColumn`) snapped to verified dimensions—**never** export raw scan triangles as structural walls!
4. Model permanent fixtures, major appliances, and infrastructure components (`IfcElectricDistributionBoard`, `IfcOutlet`, `IfcSwitch`, `IfcPipeSegment`, `IfcValve`, `IfcDuctSegment`, `IfcAirTerminal`, `IfcCommunicationsAppliance`, `IfcSensor`).
5. Attach custom property set `Pset_SentinelProvenance` to every authored element:
   - `SentinelId` (permanent semantic ID, e.g., `rm_fl1_kitchen`, `wl_fl1_north_ext_01`, `el_pnl_main`)
   - `VerificationTier` (`measured` | `documented` | `inferred` | `unknown`)
   - `AccuracyMm` (integer tolerance, e.g., `5`, `15`, `50`)
   - `SourceManifestId` (links back to raw intake hash)
6. Save canonical `.ifc` file (open STEP text format) and commit lightweight semantic diff / export manifest to Git (full `.ifc` stored in Git if <20 MB text or NAS + manifest if larger).

### Stage 3 — Runtime Compilation & Automated QA
A single repeatable build command (`sentinel-twin build --release <semver>`) produces immutable, versioned runtime artifacts:
1. **Semantic Extraction (`IfcOpenShell` / Python → SQLite):**
   - Parse `.ifc` spatial tree, element bounding boxes (in canonical Z-up meters), `SentinelId`, `IfcGlobalId`, `Pset_SentinelProvenance`, and layer classifications.
   - Merge human-curated infrastructure topology manifests (`TOML` files for electrical circuits, Ethernet cable runs, plumbing shutoff graphs, HVAC zones, construction photo wall anchors, maintenance logs).
   - Populate/migrate Sentinel's SQLite spatial tables + `R*Tree` virtual spatial index.
2. **Runtime Mesh Compilation (Chunked GLB):**
   - Export separate `.glb` bundles by floor and infrastructure layer (with automatic **Z-up → Y-up** coordinate conversion):
     - `site_terrain.glb`
     - `exterior_shell.glb`
     - `arch_floor_00_basement.glb`, `arch_floor_01_main.glb`, `arch_floor_02_upper.glb`, `arch_attic_roof.glb`
     - `infra_electrical.glb`, `infra_networking.glb`, `infra_plumbing.glb`, `infra_hvac.glb`, `infra_security.glb`
     - `optional_furniture.glb`
   - Embed `extras: { sentinel_id, ifc_guid, layer, verification_tier }` on every pickable glTF node.
   - Run `gltf-transform` optimization pass:
     - Weld & deduplicate vertices/accessors
     - Compress geometry with `EXT_meshopt_compression`
     - Transcode textures to **KTX2** (UASTC for normal/detail maps, ETC1S for diffuse textures, max 1024×1024 on mobile/tablet profile, 2048×2048 on desktop profile)
     - Generate LOD0/LOD1/LOD2 variants where needed.
3. **Automated Quality Gate (`sentinel-twin-cli audit`):**
   - Fail the build if:
     - Any pickable GLB node lacks a valid `sentinel_id` present in SQLite (0 orphaned IDs).
     - Any `measured` element deviates from its verified reference measurement beyond its declared `accuracy_mm` budget.
     - Any GLB chunk exceeds size/triangle/texture budgets (e.g., >5 MB compressed per floor chunk, >250k triangles total active view).
     - Any `inferred` element is accidentally flagged `measured`.
4. **Release Manifest Generation:**
   - Emit `runtime-manifest.json` with SHA-256 hashes, chunk URLs, bounding boxes, and build metadata; deploy atomically to Sentinel's local asset directory.

---

## 4. Tooling Summary by Task

| Task | Primary Tool | Backup / Alternative | Runs On |
| :--- | :--- | :--- | :--- |
| Interior parametric scan | **3D Scanner App** (RoomPlan mode) | Scaniverse | iPhone 18 Pro |
| Interior dense LiDAR scan | **Scaniverse** (Classic LiDAR) + **3D Scanner App** (LAS point cloud) | ARKit custom capture | iPhone 18 Pro |
| Exterior & object photos | Native iPhone Camera (ProRAW / High-Efficiency HEIC, locked exposure) | DSLR/Mirrorless | iPhone 18 Pro |
| Point cloud batch cleaning | **PDAL** | Open3D | Workstation (local) |
| Point cloud alignment & QA | **CloudCompare** | Open3D | Workstation (local) |
| Exterior photogrammetry | **RealityCapture** (Windows + NVIDIA) | Meshroom / COLMAP+OpenMVS / Apple Object Capture (Mac) | Workstation (local) |
| Canonical BIM authoring | **Blender + Bonsai (IfcOpenShell)** | FreeCAD BIM Workbench | Workstation (local) |
| Mechanical device CAD | **FreeCAD / `build123d`** (already in Sentinel!) | Blender | Workstation (local) |
| Runtime GLB optimization | **`gltf-transform`** CLI (`meshopt` + `ktx2`) | Blender glTF exporter | Workstation (local) |
| Manifest / QA / DB sync | **`sentinel-twin-cli`** (Rust) + IfcOpenShell Python extractor | — | Workstation / Sentinel Host |
