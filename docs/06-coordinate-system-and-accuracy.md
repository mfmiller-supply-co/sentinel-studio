# 06 — Coordinate System, Transforms & Dimensional Accuracy Specification

A multi-decade digital twin fails if different floors, scans, CAD assemblies, and web renderers disagree on origin, axes, units, or tolerances. This document establishes the permanent spatial datum and verification contract.

---

## 1. Canonical Coordinate System (Permanent House Frame)

> **Multi-Frame Integration:** This Building Frame is Frame #3 in Sentinel's complete **8-Frame Coordinate System & Transform Graph** (`WGS84` ↔ `Property ENU` ↔ `Building` ↔ `Floor` ↔ `Blueprint 2D` ↔ `ARKit Session` ↔ `Camera ARKit/OpenCV` ↔ `glTF`). See [11-spatial-registration-architecture.md](11-spatial-registration-architecture.md) for full inter-frame transformation matrices, surveyed control points, and observation registration accuracy states (`geographically_estimated` through `physically_verified`).

| Parameter | Canonical Specification | Rationale |
| :--- | :--- | :--- |
| **Handedness** | **Right-Handed Cartesian** | Standard across IFC, Blender, FreeCAD, OpenCascade, PDAL, CloudCompare, and Sentinel's Weather Station spec |
| **Units (Internal / Canonical)** | **SI Meters (`m`)** in IFC, SQLite, glTF, and point clouds; **Millimeters (`mm`)** for tolerances and detailed component specs | Native unit of IFC4.3, glTF 2.0, LiDAR LAS/PLY, and Three.js; eliminates imperial fractional drift. Dual imperial (`ft-in`) formatting is a UI display concern only. |
| **Axes (Canonical / BIM / DB)** | **`+X` = Project East**, **`+Y` = Project North**, **`+Z` = Up (Elevation)** | Matches IFC4.3, Blender, FreeCAD, CloudCompare, and GIS/survey conventions (`Easting, Northing, Elevation`). |
| **Origin `(0.0, 0.0, 0.0)`** | **Southwest exterior corner of the main house foundation wall** at **Ground Floor (Floor 1) Finished Floor Level (FFL)** *(subject to DEC-DT-05 confirmation once plans arrive)* | Keeps the entire main building footprint in the positive `(+X, +Y)` quadrant; basement sits at negative `Z` (`~ -2.4 m` to `-2.7 m`), main floor at `Z = 0.0 m`, upper floor at `Z ≈ +2.7 m` to `+3.0 m`. |
| **Project North vs. True North** | **Project North (`+Y`)** is aligned orthogonally to the primary front/rear wall axis of the house so walls stay cleanly axis-aligned (`0° / 90°`). **True North Offset (`true_north_azimuth_deg`)** is stored as a single scalar angle in `IfcSite` and SQLite metadata (`0°–360°` clockwise from Project North to geographic True North). | Makes architectural modeling, section slicing, and floor-plan grids razor-clean while preserving exact sun-path, solar panel azimuth, and weather-station wind-direction calculations! |
| **Geodetic Anchor (Optional)** | Store `(latitude_deg, longitude_deg, ellipsoidal_elevation_m, crs_epsg)` of the canonical origin `(0,0,0)` in `IfcMapConversion` / SQLite site metadata | Enables future GIS parcel overlay, NOAA/sun-position modeling, and outdoor AR alignment without introducing float32 jitter into local coordinates. |

---

## 2. Exact Coordinate Transform: Canonical Z-Up ↔ glTF / Three.js Y-Up

glTF 2.0 and Three.js use a **Right-Handed Y-Up** convention (`+X` right, `+Y` up, `+Z` out of screen/South). Because both systems are right-handed, converting between Canonical `(x, y, z)` and glTF `(x', y', z')` is a pure **$-90^\circ$ rotation around the X axis** (orthogonal, determinant = $+1$, zero mirroring, preserves triangle winding order!):

$$
\begin{bmatrix} x_{\text{gltf}} \\ y_{\text{gltf}} \\ z_{\text{gltf}} \end{bmatrix}
=
\begin{bmatrix} 1 & 0 & 0 \\ 0 & 0 & 1 \\ 0 & -1 & 0 \end{bmatrix}
\begin{bmatrix} x_{\text{canon}} \\ y_{\text{canon}} \\ z_{\text{canon}} \end{bmatrix}
=
\begin{bmatrix} x_{\text{canon}} \\ z_{\text{canon}} \\ -y_{\text{canon}} \end{bmatrix}
$$

And the exact inverse (glTF raycast hit → Canonical DB coordinates):

$$
\begin{bmatrix} x_{\text{canon}} \\ y_{\text{canon}} \\ z_{\text{canon}} \end{bmatrix}
=
\begin{bmatrix} 1 & 0 & 0 \\ 0 & 0 & -1 \\ 0 & 1 & 0 \end{bmatrix}
\begin{bmatrix} x_{\text{gltf}} \\ y_{\text{gltf}} \\ z_{\text{gltf}} \end{bmatrix}
=
\begin{bmatrix} x_{\text{gltf}} \\ -z_{\text{gltf}} \\ y_{\text{gltf}} \end{bmatrix}
$$

**Verification:** Verified automatically by unit tests and round-trip GLB export checks in `pocs/spatial-core-poc/`.

---

## 3. Empirical Accuracy Limits of Consumer Capture

Published geomatics studies and field benchmarks establish realistic physical expectations—preventing false confidence:

| Modality | Typical Local Precision (1–3 m) | Whole-Room / Long-Span Error (5–10 m+) | Primary Error Mechanisms |
| :--- | :--- | :--- | :--- |
| **Laser Distance Meter (e.g., Bosch/Leica)** | **±1.5 – 2.0 mm** | **±2 – 3 mm** | User alignment tilt (negligible if held square to wall) |
| **iPhone Pro Raw LiDAR (Short loop-closed room)** | **±10 – 20 mm** | **±15 – 30 mm** | ARKit SLAM trajectory drift, specular/glass multipathing |
| **iPhone Pro Raw LiDAR (Long unclosed corridor >8 m)** | ±15 mm | **±50 – 150+ mm** (unacceptable!) | Cumulative IMU drift causing bowed walls or "double walls" |
| **Apple RoomPlan USDZ** | ±15 – 25 mm | **±25 – 60 mm** (1–2%) | ML plane straightening, missed jogs/alcoves, wall thickness assumptions |
| **Exterior Photogrammetry (Scale-Bar Calibrated)** | ±10 – 20 mm | **±20 – 40 mm** | Uncalibrated scale drift if scale bars omitted; foliage/shadow noise |
| **Architectural Construction Drawings** | Nominal exact | **±15 – 50 mm** vs. as-built | Field framing substitutions, drywall/mud thickness, undocumented change orders |
| **Pre-Drywall Framing Photos (Rectified)** | N/A | **±30 – 100 mm** | Perspective distortion unless tied to known stud spacing (16 in / 406.4 mm OC) |

---

## 4. Target Accuracy Budgets by Element Tier

Every element in the canonical model must meet the tolerance budget for its tier before receiving `verification_status = 'verified'`:

| Tier | Applies To | Target Tolerance (`±mm`) | Required Verification Method |
| :--- | :--- | :--- | :--- |
| **Tier A — Primary Datum & Control** | Exterior footprint, floor-to-floor elevations, stair total rise, major structural spans | **≤ ±10 mm** | Laser distance meter / steel tape reconciliation |
| **Tier B — Interior Architectural Shell** | Room lengths/widths, ceiling heights, door/window jamb openings, wall thicknesses | **≤ ±15 mm** | Registered LiDAR reconciled against room laser anchor sheet (2 orthogonal spans + height per room) |
| **Tier C — Exposed Equipment & Fixtures** | Electrical panels, outlets, switches, network jacks, cameras, valves, HVAC units, major appliances | **≤ ±25 mm** | LiDAR position + visual verification against nearby corner/floor datum |
| **Tier D — Concealed Infrastructure (Photo-Documented)** | Behind-drywall studs, cables, supply pipes, drains, ducts visible in framing photos | **≤ ±75 mm** | Referenced to stud bays (`16 in` / `24 in` OC) and adjacent verified outlets/framing landmarks; tagged `documented` |
| **Tier E — Concealed Infrastructure (Inferred)** | Unphotographed hidden runs interpolated between verified endpoints (e.g., breaker → outlet) | **±150 – 500 mm** | **MUST** be tagged `inferred` with low confidence (`≤ 0.5`) and rendered dashed/translucent |
| **Tier F — Exterior Site & Terrain** | Property grading, decks, trees, driveway, septic field, well location | **±50 – 300 mm** (survey corners per plat) | Calibrated exterior photogrammetry + property survey/plat overlay |

---

## 5. Dimensional Verification Protocol (QC Gate)

Before any room or floor advances from `unverified` → `verified`:

1. **Collect Independent Ground Truth:** Record at least **3 independent laser measurements per room** (X span, Y span, Z ceiling height) plus doorway wall thickness—never derive ground truth from the same scan being checked.
2. **Compute Scale & Drift Residuals (`sentinel-twin-cli verify`):**
   - For every control span $i$, compute signed error $e_i = d_{\text{model},i} - d_{\text{ref},i}$ (in mm) and relative error $\varepsilon_i = |e_i| / d_{\text{ref},i}$.
   - Compute overall room RMSE: $\text{RMSE} = \sqrt{\frac{1}{N} \sum_{i=1}^{N} e_i^2}$.
3. **Pass / Warn / Fail Thresholds:**
   - **PASS:** Every span $|e_i| \le 15\text{ mm}$ AND $\text{RMSE} \le 10\text{ mm}$ AND relative error $\le 0.5\%$.
   - **WARN (Inspect & Correct in BIM):** Any span $15\text{ mm} < |e_i| \le 30\text{ mm}$ — snap canonical IFC walls to the laser-verified span rather than the drifted LiDAR cloud.
   - **FAIL (Re-Scan Required):** Any span $|e_i| > 30\text{ mm}$, or visible double-wall / >1.5° corner skew in CloudCompare — reject scan, mark `superseded`, and re-capture per `docs/04-iphone-capture-guide.md`.
4. **Closure Check Across Rooms:** Confirm that `Sum(interior room widths + interior wall thicknesses)` equals the **measured exterior building length** within **±15 mm**. Any discrepancy immediately reveals a mismeasured wall thickness or framing chase!
