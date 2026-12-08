# 14 — Spatial Photograph Browser & Registration Workbench Design

This document specifies the future Sentinel frontend interface for exploring, inspecting, comparing, projecting, and manually correcting spatially registered photographs across both 2D floor plans and the 3D digital twin.

---

## 1. Core User Workflows & Views

### 1.1 Floor-Plan Camera Overlay (2D Orthographic Mode)
- Every registered observation on the active floor renders as a clean **directional camera glyph** showing:
  - Camera origin `(x, y)` in canonical floor coordinates.
  - Translucent **horizontal Field-of-View (FOV) wedge** computed directly from stored intrinsics ($\text{HFOV} = 2 \arctan(W / 2 f_x)$) and clipped to its observed depth range or wall hit.
  - Color-coding by **Registration Status** (`physically_verified` green, `sensor_tracked` cyan, `visually_registered` blue, `manually_registered` amber; `geographically_estimated` shown *only* on Site view as a translucent GPS accuracy circle).
- Clicking a wedge selects the photo, highlights the wall/room/assets intersected by its frustum, and opens the **Photo Inspector Drawer**.

### 1.2 3D Camera Frustums & "Recreate Photographer's Perspective"
- Toggle the **`documentation`** layer in 3D to display lightweight wireframe camera pyramids (instanced geometry—minimal draw calls) positioned at each observation's `T_building_from_cam`.
- **"Enter Camera View" (1-Click Perspective Match):**
  - Smoothly animates the Three.js `PerspectiveCamera` to exact camera position, orientation quaternion, and vertical FOV ($\text{VFOV} = 2 \arctan(H / 2 f_y)$).
  - Displays a synchronized translucent photo overlay locked to the viewport with an **Opacity / Swipe Split Slider (0%–100%)** so you can visually blink-compare the original photo against the 3D BIM model and verify sub-centimeter alignment!

### 1.3 Projective Photo-on-Geometry Overlay ("X-Ray Framing Mode")
- Select any wall or room and activate **"Project Historical Photos onto Wall"**:
  - Uses a Three.js / WebGPU TSL projective texture shader (`docs/12-sentinel-capture-ios.md`, Section 5) to drape registered pre-drywall framing photographs directly onto the finished BIM wall mesh!
  - Includes a **Framing Opacity Slider** and **Layer Isolation Toggle** so you can inspect exact stud bays, Romex wire runs, PEX water lines, and vent stacks behind finished drywall—even while orbiting freely around the room from *different* viewing angles!
  - Always displays an explicit banner noting the photo's **capture date**, **registration status**, and **positional uncertainty (`±mm`)**.

### 1.4 Multi-Dimensional Browsing & Temporal Comparison
- **Faceted Filter Bar:** Filter observations instantaneously by:
  - **Floor / Room** (`rm_fl01_kitchen`)
  - **Architectural Element** (click any wall → "Show 6 Framing & Interior Photos Depicting This Wall")
  - **Equipment / Physical Asset** (click Water Heater → "Show Installation, Nameplate & Service Photos")
  - **Infrastructure Layer** (`electrical`, `plumbing`, `hvac`, `networking`, `security`)
  - **Era / Date Timeline Slider** (e.g., `2019 Framing` vs. `2021 Move-In` vs. `2026 Current` side-by-side split view or synchronized dual-viewport comparison for the same wall/room!)
  - **Registration Status** (e.g., filter to `unresolved` or `geographically_estimated` to work through backlog).

### 1.5 Photographic Coverage Gap Heatmap
- Computes surface coverage across all active `spatial_elements` (`room`, `wall`, `physical_asset`) by intersecting registered camera frustums (plus manual `element_documents` links) against wall segments:
  - **Green:** Verified recent interior + framing coverage.
  - **Yellow:** Current coverage only (no framing photos) OR stale (>3 years old).
  - **Red:** **Zero photographic coverage** (or only `unresolved`/`geographically_estimated` photos).
- Generates an actionable **"Missing Coverage Capture List"** that exports straight to **Sentinel Capture** on iPhone so you know exactly which walls, closets, or mechanical corners still need photos!

### 1.6 Interactive Manual 2D↔3D Registration Correction Workbench
When automatic registration fails (or a photo looks misaligned by a few degrees):
1. Open the photo in **Split Workbench Mode**:
   - **Left Pane:** Original 2D photograph (pan/zoom, optional EXIF intrinsics override).
   - **Right Pane:** Canonical 3D BIM viewport (with vertex/corner snapping enabled on `spatial_control_points` and wall/window/door corners).
2. Click **4 to 8 corresponding point pairs** (e.g., top-left window jamb, bottom-right window sill, wall-ceiling corner, baseboard corner).
3. Sentinel's Rust/CV backend solves **SQPnP + nonlinear Levenberg-Marquardt refinement** in `< 20 ms` and returns:
   - Recovered 6-DoF pose (`building` frame),
   - Per-point reprojection residuals (`px`) and overall `reproj_rmse_px` (highlighting any mistapped outlier pair in red!),
   - Live projective preview on the 3D wall.
4. Click **"Save Registration Revision"**: creates a **new** versioned row in `observation_registrations` (`registration_status = 'manually_registered'`, preserving the previous attempt's history and raw sensor data untouched!) and promotes it to active.

---

## 2. Backend API & MCP Extensions

New REST endpoints mounted under `/api/v1/twin/observations/...`:
- `POST /api/v1/capture/packages` — Ingest `.scpkg` package from Sentinel Capture iOS over LAN (verifies SHA-256 checksums, unpacks to NAS `01_raw/`, creates `capture_sessions` + `spatial_observations` + initial `sensor_tracked` or `unresolved` registrations).
- `GET /api/v1/twin/observations` — Query observations by `floor_id`, `room_id`, `element_id`, `asset_id`, `layer`, `date_from`/`date_to`, `registration_status`, or 3D frustum intersection.
- `GET /api/v1/twin/observations/{id}` — Full raw sensor metadata + all registration revisions (active + historical) + media URLs (image, depth map, confidence map).
- `POST /api/v1/twin/observations/{id}/correspondences/solve` — Dry-run SQPnP + LM from user 2D↔3D clicks, returning pose + per-point pixel residuals.
- `POST /api/v1/twin/observations/{id}/registrations` — Persist a new versioned registration revision (manual, visual, or verified) and set `is_active = 1`.
- `GET /api/v1/twin/coverage/gaps?floor_id=...` — Return walls/rooms/assets with missing or stale photographic coverage.
- `GET /api/v1/twin/worldmaps/{zone}` — Serve the latest registered `.arworldmap` + `control_points` to **Sentinel Capture** over LAN for instant relocalization.
