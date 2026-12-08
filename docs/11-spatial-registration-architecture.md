# 11 — Spatial Registration Architecture & Historical Photo Localization

This document specifies how **every** spatial observation—existing construction/household photographs, architectural blueprints, iPhone LiDAR scans, `Sentinel Capture` ARKit sessions, and physical measurements—resolves cleanly into Sentinel's permanent, metric, building-relative coordinate system with rigorous, auditable uncertainty tracking.

---

## 1. Eight-Frame Coordinate System & Transform Graph

Every spatial observation originates in its native sensor or document frame and transforms through explicit, versioned rigid/similarity/geodetic transforms ($SE(3)$, $Sim(3)$, or ellipsoidal WGS84 ↔ ENU) into **Frame 3 (`building`)**:

```mermaid
flowchart LR
    F1["1. Global Geographic (WGS84)\n(lat, lon, h_ellip)"] <-->|"Ellipsoidal <-> Local ENU\n(origin lat0, lon0, h0)"| F2["2. Local Property Frame\n(Metric ENU: +E, +N, +U)"]
    F2 <-->|"SE(3): Building Origin +\ntrue_north_azimuth_deg"| F3["3. Canonical Building Frame\n(Permanent Z-up meters:\n+X East, +Y North, +Z Up)"]
    F3 <-->|"Translation Z = -floor_ffl_z"| F4["4. Individual Floor Frame\n(Local floor Z_local = 0 at FFL)"]
    F4 <-->|"2D Similarity Sim(2):\nscale (m/px) + rot + offset"| F5["5. Architectural Blueprint\n(2D PDF/CAD pixel/pt u,v)"]
    F3 <-->|"SE(3) / Sim(3) via\nControl Points + ICP"| F6["6. ARKit Session Frame\n(Ephemeral gravity-aligned Y-up)"]
    F6 <-->|"ARFrame.camera.transform\n(6-DoF pose at capture t)"| F7A["7a. Camera Frame (ARKit)\n(+X right, +Y up, -Z fwd)"]
    F7A <-->|"diag(1, -1, -1)\n(180 deg rot around X)"| F7B["7b. Camera Frame (OpenCV/COLMAP)\n(+X right, +Y down, +Z fwd)"]
    F3 <-->|"Fixed -90 deg X rotation\n(x, y, z) -> (x, z, -y)"| F8["8. Runtime 3D Rendering\n(glTF / Three.js Y-up)"]
```

### Frame Specifications

| # | Frame Key | Units & Convention | Persistence | Purpose |
| :--- | :--- | :--- | :--- | :--- |
| 1 | `wgs84` | Degrees `(lat, lon)` + ellipsoidal height `m` | Permanent | GPS EXIF, property survey parcels, solar/weather azimuths, GIS overlays |
| 2 | `property` | Metric Right-Handed **ENU** (`+X` True East, `+Y` True North, `+Z` Up) | Permanent | Lot boundaries, terrain grading, well/septic, driveway, outbuildings |
| 3 | `building` | Metric Right-Handed **Z-up** (`+X` Project East, `+Y` Project North, `+Z` Up), origin at SW foundation corner at Ground FFL | **Canonical Master** | Single common frame for IFC4.3, SQLite `spatial_elements`, `R*Tree`, and registered observations |
| 4 | `floor:<id>` | Metric Z-up, shifted by `z_local = z_building - floor.ffl_z_m` | Permanent per floor | Floor-plan authoring, room-height checks, 2D floor-plan photo pins |
| 5 | `blueprint:<doc_id>` | 2D pixels `(u, v)` (top-left origin, `+u` right, `+v` down) or CAD units | Per drawing sheet | Georeferencing architectural floor plans & framing drawings to `floor:<id>` |
| 6 | `arkit:<session_id>` | Metric Right-Handed **Y-up** (`+Y` gravity up, arbitrary yaw/origin at session start) | Ephemeral per session | Native frame of `ARFrame.camera.transform`, `ARMeshAnchor`, `ARWorldMap` |
| 7 | `camera_arkit` / `camera_cv` | Metric 3D camera-local (`+X right, +Y up, -Z fwd` in ARKit; `+X right, +Y down, +Z fwd` in OpenCV/COLMAP/Pinhole) | Per frame | Exact pinhole projection `u = K * [R|t] * X`, depth unprojection, FOV frustum rendering |
| 8 | `gltf` | Metric Right-Handed **Y-up** (`+X` right, `+Y` up, `+Z` South) | Runtime compiled | Browser Three.js / R3F / WebGPU scene graph |

### Critical Camera Convention Conversion (ARKit ↔ OpenCV/COLMAP)
A classic source of 180°-flipped cameras is mixing ARKit's OpenGL-style camera frame (`+Y` up, `-Z` forward) with OpenCV/COLMAP's vision frame (`+Y` down, `+Z` forward). Given camera-to-world pose $T_{\text{world}\leftarrow\text{cam}}^{\text{ARKit}}$, converting to OpenCV camera-to-world is exact:

$$
T_{\text{world}\leftarrow\text{cam}}^{\text{CV}} = T_{\text{world}\leftarrow\text{cam}}^{\text{ARKit}} \cdot \text{diag}(1, -1, -1, 1)
$$

And the world-to-camera extrinsic matrix $[R \mid t]$ used in $x_{\text{px}} \sim K [R \mid t] X_{\text{world}}$ is simply $(T_{\text{world}\leftarrow\text{cam}}^{\text{CV}})^{-1}$. Both conversions are verified in `pocs/spatial-registration-poc/`.

---

## 2. Surveyed Control Points & Architectural Landmarks

Aligning disparate coordinate frames (blueprints, LiDAR sessions, ARKit captures, historical framing photos, and exterior surveys) relies on a persistent table of **Control Points** (`spatial_control_points`):

| Control Point Tier | Physical Examples | Stability Over Decades | Typical Accuracy |
| :--- | :--- | :--- | :--- |
| **Tier 1 — Permanent Structural Landmarks** | Exterior foundation corners, stair stringer/landing corners, chimney/masonry corners, load-bearing column bases, window/door rough-opening corners | **Very High** (survives paint, flooring, and drywall!) | ±5–10 mm |
| **Tier 2 — Permanent Interior Architectural Corners** | Room wall-to-floor-to-wall trihedral corners, interior door jamb head corners, electrical panel enclosure corners | **High** (survives furniture/decor changes) | ±5–15 mm |
| **Tier 3 — Surveyed Property Monuments** | Iron property pins/monuments, surveyed driveway/well casing coordinates | **Very High** | ±20–100 mm |
| **Tier 4 — Temporary Capture Fiducials (Optional)** | Printed **AprilTag 36h11** markers (e.g., 150 mm × 150 mm) taped temporarily to doorway jambs or mechanical rooms during multi-session scanning | Temporary (session-scoped) | **±2–5 mm** (enables automatic sub-centimeter cross-session ARKit & photogrammetry alignment!) |

**Alignment Math:**
- **Blueprint 2D → Floor 2D (`Sim(2)`):** Fit scale, rotation, and translation from ≥3 (recommended 6+) distributed exterior/structural corners via 2D Umeyama least-squares, validating Leave-One-Out Cross-Validation (LOOCV) residual ≤ 25 mm.
- **ARKit Session / LiDAR Cloud → Building 3D (`SE(3)`):** Because iPhone LiDAR is metric (`scale ≈ 1.0`) and ARKit gravity aligns `+Y` to vertical (`roll/pitch` accurate to ~0.3°), solve a **4-DoF gravity-constrained rigid alignment (yaw + translation)** or full **6-DoF Kabsch SVD** on ≥3 non-collinear control points, then refine with **Point-to-Plane ICP** against the canonical IFC wall geometry. Allow isotropic scale (`Sim(3)`) *only* as a diagnostic to detect >0.5% SLAM scale drift (never silently stretch bad scans).

---

## 3. Historical Photograph Registration Pipeline

Existing construction (framing/rough-in) and household photographs have **no ARKit poses**, inconsistent camera models, and often show bare studs, insulation, or pre-renovation surfaces that no longer exist.

### 3.1 Stage 1 — Lossless Metadata & EXIF Preservation
Every ingested historical photo is hashed (SHA-256) and parsed **before** any image transformation using **`nom-exif`** (Rust runtime) and **`exiftool -json -a -u -g1`** (archival dump stored alongside the raw asset):
- **Extracted & Indexed Fields:** `GPSLatitude`, `GPSLongitude`, `GPSAltitude`, `GPSHPositioningError` (crucial horizontal accuracy radius in meters!), `GPSImgDirection` & `GPSImgDirectionRef` (magnetic vs. true heading), `DateTimeOriginal` + `SubSecTimeOriginal` + `OffsetTimeOriginal`, `Make`, `Model`, `LensModel`, `FocalLength`, `FocalLengthIn35mmFormat`, `ExifImageWidth/Height`, `Orientation`, and full raw JSON blob.
- **Intrinsic Estimation from EXIF:** When factory calibration is absent, initialize the pinhole focal length in pixels from 35 mm equivalent focal length $f_{35}$:
  $$f_x = f_y \approx \frac{f_{35}}{36.0} \cdot \max(W, H), \quad c_x = \frac{W}{2}, \quad c_y = \frac{H}{2}$$
  *(Marked as estimated intrinsics with higher uncertainty until refined by PnP / Bundle Adjustment.)*
- **Strict GPS Rule:** Consumer smartphone GPS indoors has **5–30 m horizontal error** and unusable altitude. GPS + compass heading may ONLY initialize a coarse **`geographically_estimated`** record (e.g., to cluster exterior vs. interior shots or suggest a rough wall heading)—it must **never** be promoted to a precise room or wall position without visual, sensor, or manual registration.

### 3.2 Stage 2 — Automated Visual Localization (Evaluated Methods)

| Method / Tool | Role in Sentinel | Works Across Framing ↔ Finished Drywall? | Local / OSS? | Verdict |
| :--- | :--- | :--- | :--- | :--- |
| **COLMAP / `pycolmap`** | Batch Structure-from-Motion (SfM) + Bundle Adjustment across photo bursts taken on the *same* construction day | Excellent **within** a framing session (reconstructs a mini-3D framing cloud of 10–50 photos, which then registers cleanly as a rigid block to the canonical BIM!) | Yes (BSD) | **Adopt (Primary Multi-Photo SfM & BA Engine)** |
| **`hloc` + `SuperPoint` / `ALIKED` + `LightGlue`** | Cross-session visual localization of current/recent household photos against Sentinel Capture keyframes | Moderate across renovations; **Excellent** for current/multi-season interior & exterior photos | Yes (Apache-2.0) | **Adopt (Primary Automated Cross-Session Localizer)** |
| **`RoMa` (Robust Dense Matcher)** | Dense foundation-model correspondence across severe lighting/surface changes (framing ↔ rendered BIM / current photos) | **Best automated option** for cross-domain framing-to-BIM registration, especially when paired with synthetic BIM depth/edge renders | Yes (MIT) | **Adopt (Phase 4 Cross-Domain Framing Research/Auto-Pass)** |
| **OpenCV (`solvePnPRansac` SQPnP + LM refinement)** | Fast, deterministic 6-DoF pose solver from 2D↔3D correspondences (both automated matches and manual clicks!) | Yes (geometry-driven) | Yes (Apache-2.0) | **Adopt (Core PnP & Reprojection Solver)** |
| **Open3D** | Point cloud ICP/FPFH registration (aligning a COLMAP framing sub-cloud to the canonical BIM/LiDAR cloud) | **Strong** when framing burst captures walls, window openings, and floor/ceiling planes | Yes (MIT) | **Adopt (Sub-Cloud Alignment)** |
| **Architectural Landmark & Line Matching (Vanishing Points / Semantic Window-Door Detection)** | Constrains camera roll/pitch via Manhattan vertical/horizontal lines and matches window/door rough openings that survive drywall | **Very Strong** structurally (openings, ceiling heights, and framing corners do not move!) | Yes | **Adopt (Geometric Prior & Validation)** |
| **Manual 2D↔3D Correspondence Workbench** | User clicks ≥4–6 recognizable structural corners (window corners, door jambs, wall/floor/ceiling corners, stud intersections) on photo + 3D BIM model | **100% Reliable** even on single close-up wall cavity photos with zero overlap! | Built into Sentinel UI | **Mandatory First-Class Path (Never an Afterthought!)** |

### 3.3 Rust CV & Spatial Libraries Evaluation

| Rust Crate | Role in Sentinel | Maturity | Verdict |
| :--- | :--- | :--- | :--- |
| **`nalgebra`** | Core $SE(3)$ / $Sim(3)$ transforms, SVD (Kabsch/Umeyama), Gauss-Newton PnP, covariance propagation | Production-grade | **Adopt (Core Sentinel Spatial Math Crate)** |
| **`nom-exif`** | Zero-copy pure-Rust EXIF/XMP/GPS/heading extraction for JPEG, HEIC, DNG, MOV | Mature | **Adopt (Rust Ingest Service)** |
| **`image` (v0.25+)** | Decoding + EXIF orientation normalization (`apply_orientation`) | Production-grade | **Adopt** |
| **`rstar`** | In-memory 3D R*-tree if fast Rust frustum/spatial indexing is needed alongside SQLite `R*Tree` | Production-grade | **Adopt as Needed** |
| **`rerun`** | Offline Rust (`wgpu`) 3D spatial debugger for inspecting ARKit trajectories, point clouds, camera frustums, and registration residuals | Production-grade | **Adopt (Developer QA & Debugging Tool)** |
| **`cv` / `kornia-rs` / `opencv-rust`** | Full SfM / deep neural feature matching (`LightGlue`/`RoMa`) | Ecosystem still heavily Python/PyTorch/C++ led for learned matchers | **Hybrid Split:** Use **Rust (`nalgebra`, `nom-exif`)** inside Sentinel backend for ingest, transforms, manual PnP solving, and DB queries; run heavy offline batch SfM / `hloc` / `LightGlue` / `RoMa` / `COLMAP` as an **isolated local Python worker** invoked on demand! |

### 3.4 Recommended Multi-Tier Historical Registration Strategy
1. **Tier A (Group Framing Bursts First):** Cluster historical photos by timestamp (`±2 hours`) and run **COLMAP** within each burst. Even if single framing photos can't match finished drywall, a 15-photo burst from framing day reconstructs a rigid 3D room shell whose window openings and corners align cleanly to the canonical BIM via 4+ control points (`Open3D` / Kabsch)!
2. **Tier B (Cross-Session Visual Localization):** For finished-house photos or framing photos with clear architectural openings, run `hloc` (`LightGlue` / `RoMa`) against registered `Sentinel Capture` keyframes and rendered BIM views → `SQPnP + RANSAC`.
3. **Tier C (Manual Correspondence PnP):** For isolated close-up framing photos (e.g., inside a plumbing chase or single wall bay), the homeowner tags 4–6 structural points in Sentinel's **Spatial Photo Registration Workbench** → Rust/OpenCV solves `SQPnP + LM`, verifies reprojection error (`≤ 6 px`), projects the photo live onto the BIM wall for visual confirmation, and saves a `manually_registered` revision.

---

## 4. Registration Accuracy Taxonomy & Validation

Every `observation_registrations` row carries an explicit **Registration Status** (never silently promoting uncertain poses):

| Registration Status | Meaning | Typical Position Uncertainty ($\sigma_p$) | Typical Angular Uncertainty ($\sigma_\theta$) | Visual Treatment in Sentinel UI |
| :--- | :--- | :--- | :--- | :--- |
| **`unresolved`** | Ingested raw media only; no valid spatial placement yet | `NULL` | `NULL` | Shown in "Needs Registration" inbox only (never plotted on floor plan!) |
| **`geographically_estimated`** | Derived solely from EXIF GPS + compass heading | **5.0 – 30.0 m** | **10° – 30°** | Wide translucent uncertainty circle on Site/Property map only; **never** shown as an exact indoor pin |
| **`visually_registered`** | Solved via automated SfM / `hloc` / `LightGlue` / `RoMa` + PnP (`reproj_rmse_px ≤ 4.0`) | **0.03 – 0.25 m** | **0.5° – 3.0°** | Standard camera frustum pin with "Auto-Registered" badge & reprojection score |
| **`sensor_tracked`** | Captured with **Sentinel Capture** (`ARWorldTracking` normal state + relocalized `ARWorldMap` / registered session) | **0.02 – 0.10 m** | **0.3° – 1.5°** | Crisp camera frustum + depth-projected coverage indicator |
| **`manually_registered`** | User-supplied 2D↔3D correspondences solved via PnP (`≥4` points, `reproj_rmse_px ≤ 8.0`) or manually placed camera pose | **0.05 – 0.30 m** | **1.0° – 5.0°** | Camera frustum with "Manually Registered" badge |
| **`physically_verified`** | Confirmed against surveyed control points, laser measurements, or visually verified photo-to-wall edge alignment (`reproj_rmse_px ≤ 3.0`) | **≤ 0.03 m** | **≤ 1.0°** | Verified checkmark badge; eligible to serve as a reference keyframe for future relocalization! |

### Validation Gate (Automated Registration Accuracy Tests)
1. **Reprojection Error Check:** For every PnP-registered photo, compute pixel RMSE across all correspondences and verify **cheirality** (all 3D points strictly in front of camera, $Z_{\text{cam}} > 0$).
2. **Leave-One-Out Cross-Validation (LOOCV):** When ≥5 control points are present for blueprint or ARKit session alignment, hold out each control point in turn and verify max holdout error stays within tier budget (≤ 25 mm blueprint, ≤ 30 mm ARKit room).
3. **Visual Edge-Overlay Sanity Check:** Project the registered photo onto the canonical 3D BIM wireframe—window jambs, wall corners, and ceiling lines must visually snap onto BIM edges before upgrading status to `physically_verified`.
