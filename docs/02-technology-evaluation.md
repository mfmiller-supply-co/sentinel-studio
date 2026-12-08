# 02 — Technology Evaluation & Architecture Decisions

This document evaluates candidate technologies across the four pillars of the Sentinel Digital Twin:
1. **Physical Capture & Acquisition** (iPhone LiDAR, RoomPlan, Photogrammetry)
2. **Point Cloud Processing & Canonical BIM/CAD Authoring**
3. **Browser-Based 3D/2D Visualization & Runtime Assets**
4. **Backend Compute, Spatial Indexing, and Rust/WebAssembly**

All recommendations prioritize **local processing**, **open formats**, **dimensional honesty**, **no mandatory subscriptions**, and **alignment with Sentinel's Rust + SQLite/Diesel + React/TypeScript stack**.

---

## 1. Capture & Acquisition Technologies

### 1.1 Evaluation Matrix

| Technology | Primary Strength | Key Limitations | Local-Only? | Cost / Licensing | Verdict |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Apple RoomPlan** | Rapid semantic parametric capture (walls, doors, windows, cabinets) exported as clean USDZ; great room topology bootstrap | Single-floor focus; struggles across staircases/split-levels; ML "straightens" walls and can hallucinate occluded edges; ±1–2% error | Yes (on-device) | Free (iOS framework via apps) | **Adopt (Primary Interior Topology Bootstrap)** |
| **ARKit Scene Reconstruction (Raw LiDAR Mesh / Point Cloud)** | Captures raw geometry including irregular framing, sloped ceilings, pipes, panels, and alcoves that RoomPlan misses | Noisy surfaces; cumulative SLAM trajectory drift on spans >5–8 m ("double walls"); fails on mirrors/glass | Yes (on-device) | Free (iOS framework) | **Adopt (Primary Interior Dense Reference)** |
| **Scaniverse** (Niantic) | Completely free on-device LiDAR mesh & Gaussian Splatting; local export to OBJ, PLY, FBX, GLB, USDZ, LAS with zero paywall | Less CAD-oriented floor-plan tooling than paid AEC apps; needs desktop registration across rooms | Yes (Classic mode) | Free, no subscription | **Recommended Primary iPhone LiDAR App** |
| **3D Scanner App** (Laan Labs) | Strong local exports (USDZ, OBJ, PLY, LAS, DXF, RoomPlan USDZ, LiDAR raw point clouds); supports custom measurement & high-res modes | Some advanced features are one-time/pro, but core local mesh + point-cloud + RoomPlan exports are generous without cloud lock-in | Yes | Free / affordable | **Recommended Co-Primary App (RoomPlan + LAS Point Cloud)** |
| **Polycam** | Polished UI, multi-room stitching, decent RoomPlan integration | Free tier restricts exports heavily (typically glTF only); OBJ/FBX/LAS/DXF/IFC gated behind recurring subscription | Partial (photogrammetry is cloud) | Subscription | **Reject for Core Pipeline** (subscription lock-in) |
| **SiteScape** | Dense AEC-oriented point clouds (E57/PLY) | Enterprise-priced recurring subscription for full exports | Yes (capture) | Expensive subscription | **Reject** (unjustified subscription) |
| **Apple Object Capture** | High-quality local photogrammetry with LiDAR metric scale hints; excellent for mechanical equipment, furniture, fixtures | Requires Apple Silicon Mac (macOS) for full desktop detail, or on-device iOS guided capture for small objects | Yes | Free (Apple hardware) | **Adopt Conditionally** (for equipment/fixtures if Mac is available; iOS guided capture for standalone objects) |
| **RealityCapture / RealityScan** (Epic Games) | Industry-leading speed & reconstruction quality; handles hundreds/thousands of exterior & drone/pole photos; supports control points & scale bars | Windows + NVIDIA CUDA GPU required; closed-source (proprietary project file, though exports open OBJ/PLY/LAS) | Yes | Free (<$1M gross annual revenue) | **Recommended Primary Photogrammetry Engine (Windows + NVIDIA)** |
| **Meshroom (AliceVision)** | 100% open-source (GPLv3), node-graph reproducibility, full local control | Requires NVIDIA CUDA GPU for full pipeline; slower and more sensitive to difficult lighting than RealityCapture | Yes | Free / OSS | **Recommended Open-Source Photogrammetry Alternative** |
| **COLMAP + OpenMVS** | Academic gold-standard SfM + MVS; scriptable CLI; CPU fallback possible (slow) | Steep UX curve, CLI-heavy, slower than RealityCapture | Yes | Free / OSS (BSD/AGPL) | **Adopt as Scriptable / Non-NVIDIA Fallback** |

### 1.2 Why Hybrid Capture Beats Any Single Tool

No single consumer capture method solves all residential domains:
- **Architectural Floor Plans + Laser Tape Measurements** provide the **global dimensional truth** (wall-to-wall spans, exterior footprint, floor-to-floor heights) immune to LiDAR SLAM drift.
- **RoomPlan (via 3D Scanner App)** provides fast semantic room/opening rough-ins per room.
- **Raw ARKit LiDAR Point Clouds & Meshes (Scaniverse / 3D Scanner App)** capture as-built reality—alcoves, soffits, exposed basement joists, electrical panels, plumbing manifolds, HVAC trunks—where plans often deviate from construction reality.
- **Local Photogrammetry (RealityCapture / Meshroom / Object Capture)** provides crisp exterior geometry (siding, rooflines, decks, grading) and surface textures where iPhone LiDAR fails (sunlight washes out IR LiDAR, and range drops sharply past 5–10 m).
- **Framing & Construction Photos** are the *only* non-destructive evidence for concealed structural framing, wiring runs, plumbing stacks, and ductwork inside closed drywall.

---

## 2. Point Cloud Processing & Canonical BIM/CAD Modeling

### 2.1 Point Cloud Tools

| Tool | Role | Pros | Cons | Verdict |
| :--- | :--- | :--- | :--- | :--- |
| **CloudCompare** | Interactive registration (point-pair picking + ICP), Cloud-to-Cloud deviation heatmaps, cross-section slicing, outlier cleanup | Free, OSS, Windows/macOS/Linux native, handles tens of millions of points smoothly, Eye Dome Lighting (EDL) makes architectural edges pop | Manual GUI steps for alignment (good for QC, less ideal for headless CI) | **Adopt (Primary Interactive Registration & QA Tool)** |
| **PDAL** (Point Data Abstraction Library) | Automated JSON-pipeline batch cleaning (voxel downsampling, SOR outlier removal, CSF ground classification, E57/LAS/PLY conversion) | Scriptable, reproducible, fast C++ engine, open-source | Learning curve; installation easiest via Conda/OSGeo4W | **Adopt (Automated Preprocessing & Terrain Ground Filtering)** |
| **Open3D** | Python library for scripted ICP registration, plane fitting, and mesh utilities | Clean Python API, integrates with validation scripts | Heavy wheel, less intuitive visual inspection than CloudCompare | **Optional (Scripted Registration Helpers)** |

### 2.2 Canonical House Authoring: Blender + Bonsai (IFC) vs. FreeCAD BIM vs. Raw Meshes

This is one of the highest-leverage architectural choices in the project.

| Criterion | Raw Scans / Blender Mesh Only | Blender + **Bonsai** (formerly BlenderBIM, IfcOpenShell) | **FreeCAD** (BIM Workbench + NativeIFC) |
| :--- | :--- | :--- | :--- |
| **Open Standard Compliance** | Poor (proprietary `.blend` or dumb triangles) | **Excellent** — native **IFC4.3** read/write; the IFC file *is* the BIM database | **Strong** — parametric OpenCascade solids with NativeIFC bridge |
| **Stable Semantic IDs** | Fragile (object names break on mesh edits/re-exports) | **Built-in** — every wall, door, space, panel, pipe gets a permanent IFC `GlobalId` | **Built-in** via NativeIFC / object GUIDs |
| **Dimensional Precision** | Manual; easy to drift off-axis | Good — parametric wall/slab/opening tools + numeric input + snap to reference point clouds & CAD plans | **Excellent** — constraint-driven sketches and mechanical precision |
| **Handling As-Built Irregularities & Point Clouds** | Easy to overlay scans | **Excellent** — native point-cloud overlay addons, fast mesh inspection, clean handling of sloped/irregular existing houses | Clunkier with large point clouds and irregular as-built geometry |
| **glTF / GLB Web Delivery Pipeline** | Good (Blender native glTF exporter) | **Outstanding** — direct Blender glTF 2.0 export + `IfcConvert` headless CLI + PBR materials + baked ambient occlusion | Weak — requires intermediate export to Blender for web material/LOD/glTF optimization anyway |
| **2D Floor Plans & Section Drawings** | Hard | Built-in SVG/CSS orthographic drawing & section generation | Built-in TechDraw workbench |
| **Ecosystem Alignment** | Partial | **Matches Sentinel** — already listed in Sentinel's Weather Station toolchain (`Blender` + `FreeCAD`) | Also in Sentinel toolchain (better for mechanical sub-assemblies like the Weather Station) |

**Decision:**
- **Canonical Authoring Standard:** **IFC4.3** (STEP `.ifc` text file — diffable, open ISO 16739 standard, multi-decade longevity).
- **Primary Authoring Environment:** **Blender + Bonsai (IfcOpenShell)** for the house architectural model, interior spaces, and MEP routing, traced cleanly against calibrated floor plans and CloudCompare-registered LiDAR cross-sections.
- **Secondary Mechanical CAD Tool:** **FreeCAD / `build123d`** remains ideal for precision fabricated hardware (like the Sentinel PoE Weather Station assembly) which can be exported to STEP/GLB and placed as an `IfcSensor` / `IfcDistributionElement` inside the house model.
- **Automated Geometry Reconstruction vs. Manual Dimensional Correction:** **Never trust fully automated scan-to-BIM meshes as the canonical model.** Automated tools (RoomPlan, Poisson meshing) produce organic, wavy, non-orthogonal triangles with hidden drift and zero wall-thickness accuracy. Instead, use **scan-assisted manual BIM modeling**: register scans + floor plans to verified reference measurements, slice horizontal sections at +1.2 m above Finished Floor Level (FFL), and model clean, orthogonal, dimensionally verified IFC solids over the reference slices.

---

## 3. Browser Rendering & Visualization Stack

### 3.1 Rendering Engine Evaluation

| Criterion | **Three.js + React Three Fiber (R3F)** | **Babylon.js** | Raw WebGPU / Custom Engine |
| :--- | :--- | :--- | :--- |
| **Sentinel Stack Fit** | **Seamless** — declarative React components, direct TanStack Query / Zustand / Tailwind integration, shared TypeScript state | Imperative OO engine wrapped in React `useEffect` bridges; higher state-sync friction | Massive engineering burden; violates "use mature tools" |
| **WebGPU Support (2026)** | **Production-ready** via Three.js `WebGPURenderer` + automatic WebGL2 fallback + TSL (Three Shading Language) | **Production-mature** via `WebGPUEngine`, native WGSL shaders, Render Bundles | Direct, but no ecosystem |
| **Mobile & Wall-Tablet Ergonomics** | Excellent with on-demand rendering (`frameloop="demand"`), instancing, and low-VRAM KTX2 textures — **huge battery/heat win for wall-mounted tablets!** | Good, though default continuous render loop requires careful throttling on always-on tablets | N/A |
| **CAD / Engineering UI Features** | `@react-three/drei` provides `<OrbitControls>`, `<CameraControls>`, `<Html>` pins, `<Edges>`, `<Bounds>`, `<Bvh>` (via `three-mesh-bvh`), clipping planes, orthographic camera switching | Strong built-in gizmos, Inspector, clipping planes, picking | Build from scratch |
| **Ecosystem Longevity & Talent** | Dominant web 3D ecosystem; massive library support (`three-mesh-bvh`, `gltf-transform`, `web-ifc`) | Strong Microsoft-backed enterprise engine | High maintenance risk |

**Recommendation:** **React Three Fiber (R3F) + Three.js (`WebGPURenderer` with automatic WebGL2 fallback)** + `@react-three/drei` + `three-mesh-bvh`.
- **Why R3F wins for Sentinel:** Sentinel's UI is already React + TypeScript + TanStack + Tailwind. An operational home dashboard needs tight bidirectional binding between 3D picks, React side panels, command palette search, WebSocket live device state badges, and Tailwind overlays. Crucially, R3F's **`frameloop="demand"`** mode means a wall-mounted tablet displaying the digital twin renders at **0% GPU when idle** and only re-renders when the camera moves or a WebSocket telemetry event updates a visible layer!
- **Tradeoff Accepted:** Babylon.js has slightly more polished out-of-the-box Render Bundles and built-in CAD inspector tooling, but the React integration ergonomics and `three-mesh-bvh` + `gltf-transform` ecosystem make R3F + Three.js the superior long-term choice for Sentinel.

### 3.2 Runtime 3D Format, Compression, Loading & Picking

| Concern | Recommendation | Rationale |
| :--- | :--- | :--- |
| **Runtime Asset Format** | **glTF 2.0 Binary (`.glb`)** | Universal Khronos open standard, zero-copy GPU buffer upload, preserves node hierarchy and custom `extras` (`sentinel_element_id`, `ifc_guid`, `layer`) |
| **Geometry Compression** | **`EXT_meshopt_compression` (`meshoptimizer`)** over Draco | Meshopt decodes 3–5× faster in WASM than Draco, preserves vertex cache locality and exact quantized positions without introducing T-junction cracks on architectural wall seams, and streams better on mobile/tablet CPUs |
| **Texture Compression** | **KTX2 + Basis Universal (UASTC / ETC1S)** | Transcodes natively to GPU hardware formats (BC7 desktop, ASTC mobile/iOS/tablet), cutting GPU VRAM by 4–8× compared to PNG/JPEG (critical for wall tablets!) |
| **Progressive Loading & Chunking** | **Spatial Chunking by Floor + Layer + Exterior** | Never ship a single monolithic 80 MB `.glb`. Split into: `site_terrain.glb`, `exterior_shell.glb`, `floor_00_basement.glb`, `floor_01_main.glb`, `floor_02_upper.glb`, `layer_electrical.glb`, `layer_plumbing.glb`, `layer_hvac.glb`, `layer_network.glb`, `furniture_optional.glb`. Load active floor/exterior shell first (<5 MB), stream infrastructure layers on toggle. |
| **Level of Detail (LOD)** | **3-Tier Authoring LOD** (LOD0: Massing/Exterior shell ~5–15k tris; LOD1: Architectural rooms/openings/fixtures ~50–150k tris; LOD2: Detailed equipment/MEP/framing loaded per inspected room) | Keeps steady 60 FPS on desktop and responsive 30–60 FPS on mobile/tablet within a strict **≤250k visible triangles / ≤150 MB VRAM** tablet budget |
| **Spatial Indexing** | **Backend:** SQLite `R*Tree` virtual table (3D AABB queries). **Frontend:** `three-mesh-bvh` (Bounding Volume Hierarchy) | Sub-millisecond raycasting & frustum culling in browser; sub-millisecond containment/proximity queries on Sentinel's Rust backend |
| **Object Picking** | **Hybrid:** `three-mesh-bvh` accelerated raycasting against clean semantic proxy/architectural meshes, with fallback GPU ID-buffer picking only if dense point clouds are rendered | Exact hit point `(x, y, z)`, normal, and instant `extras.sentinel_element_id` resolution without frame-readback stalls |

---

## 4. Backend Compute & Rust / WebAssembly Evaluation

### 4.1 Where Rust Shines (Backend — Adopt Now)
- **Spatial & Graph Query Service:** Runs inside Sentinel's existing Rust/Tokio backend using Diesel + SQLite (`R*Tree` + recursive CTEs for electrical/network/plumbing/HVAC graph traversal).
- **Asset Pipeline & Validation CLI (`sentinel-twin-cli`):** Fast SHA-256 content-addressed hashing, manifest verification, coordinate transformation (`Z-up` ↔ `Y-up`), dimensional tolerance verification, and GLB metadata auditing (verifying every named GLB node maps to a valid `sentinel_element_id`).
- **Live Telemetry & State Projection:** Joins authoritative Device Registry state and WebSocket telemetry onto spatial anchor IDs with zero extra database round-trips.

### 4.2 Where WebAssembly (Rust → WASM) Is — and Is Not — Justified

| Workload | Recommendation | Reasoning |
| :--- | :--- | :--- |
| **Meshopt / KTX2 Decoding** | Use existing battle-tested WASM decoders (`meshopt_decoder`, `basis_transcoder`) | Already C++/WASM optimized; no reason to rewrite |
| **Client-Side IFC Parsing (`web-ifc`)** | **Do NOT parse raw IFC in the browser at runtime** | Parsing STEP/IFC in browser WASM is heavy for tablets and unnecessary when Sentinel pre-compiles IFC → lightweight GLB chunks + SQLite metadata at build time. Reserve `web-ifc` only for optional desktop engineering inspection. |
| **Custom Rust→WASM Geometry Processing** | **Defer until Phase 4+** | For Phases 1–3, all heavy geometry processing (point cloud registration, IFC tessellation, meshopt/KTX2 optimization) happens offline in the build pipeline, and spatial queries happen on the local LAN Rust backend (<2 ms latency). Revisit Rust→WASM only if future interactive renovation tools need client-side CSG cuts, dynamic solar shadow/irradiance simulation, or real-time cable-length routing at 60 FPS without server round-trips. |

---

## 5. Summary of Recommended Baseline Stack

```text
Capture (iPhone 18 Pro)
  ├── RoomPlan + Raw LAS/PLY  ──► 3D Scanner App (Laan Labs)
  ├── Dense LiDAR Mesh/Splat  ──► Scaniverse (Free, on-device)
  ├── Exterior / Object Photos──► iPhone ProRAW/HEIC (manual/locked exposure)
  └── Ground Truth Control    ──► Laser Distance Meter (Bosch/Leica) + Tape

Local Processing & Authoring (Workstation)
  ├── Point Cloud Cleaning    ──► PDAL (batch) + CloudCompare (registration & C2C QA)
  ├── Photogrammetry          ──► RealityCapture (Windows+NVIDIA) / Meshroom / Object Capture (Mac)
  ├── Canonical BIM Model     ──► Blender + Bonsai (native IFC4.3)
  └── Runtime Compilation     ──► IfcConvert / Blender GLB + gltf-transform (meshopt + KTX2) + sentinel-twin-cli

Storage & Persistence (NAS + Sentinel Host)
  ├── Raw & Binary Assets     ──► Content-Addressed NAS Store (SHA-256) + Git-tracked JSON/TOML Manifests
  └── Semantic & Spatial DB   ──► Sentinel SQLite + Diesel + R*Tree Virtual Tables

Runtime & UI (Sentinel)
  ├── Backend / MCP / WS      ──► Rust + Tokio + Existing Sentinel Command API & MCP Server
  └── Interactive 3D / 2D UI  ──► React + TypeScript + TanStack + Tailwind + React Three Fiber (WebGPU/WebGL2)
```
