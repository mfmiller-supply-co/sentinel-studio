# 12 — Sentinel Capture: Native iOS Companion App Architecture

To preserve **maximum spatial sensor fidelity** during the initial capture of the house—without recurring subscriptions, third-party cloud uploads, or missing pose metadata—we will build a lightweight, local-only native iOS app (**Sentinel Capture**) written in **Swift + SwiftUI + ARKit + RoomPlan + CoreLocation**.

---

## 1. Why a Purpose-Built Native iOS App?

Third-party scanning apps discard the exact metadata needed for a multi-decade spatial operating system:
- Consumer apps export a flattened mesh or USDZ, throwing away per-photo **6-DoF poses**, **dynamic camera intrinsics ($K$)**, **per-pixel LiDAR depth + confidence maps**, **tracking quality state**, and **reusable `ARWorldMap` relocalization data**.
- Taking normal iPhone photos with the stock Camera app records only noisy GPS/compass EXIF (useless indoors), forcing expensive retroactive visual localization for every single equipment/wall photo.

**Sentinel Capture** solves this at acquisition time: walk into a room, relocalize (or anchor to a control point), and tap shutter—automatically saving the high-res image, exact same-timestamp 6-DoF pose, calibrated intrinsics, LiDAR depth + confidence map, GPS/heading prior, and equipment annotation into an open, LAN-transferred **Spatial Capture Package (`.scpkg`)**.

---

## 2. Critical iOS Hardware & API Constraints (Design Drivers)

Research into current iOS ARKit + RoomPlan APIs dictates two non-negotiable architectural choices:

1. **ARKit vs. RoomPlan Session Exclusivity:**
   - Apple's `RoomCaptureSession` internally owns and configures its own `ARSession`. You **cannot** run a custom 4K `ARWorldTrackingConfiguration` with `.sceneDepth` and `ARWorldMap` concurrently inside `RoomCaptureSession`.
   - **Solution — Dual Seamless Modes in One App:**
     - **Mode 1 — Spatial Capture Mode (`ARWorldTrackingConfiguration`):** Full low-level sensor preservation (4K/high-res `ARFrame.capturedImage`, dynamic `camera.intrinsics`, `sceneDepth` + `smoothedSceneDepth` + `confidenceMap`, `sceneReconstruction = .meshWithClassification`, `ARWorldMap` load/save, persistent `ARAnchor` control points, point-to-point measurements, and instant pose-synced photography).
     - **Mode 2 — RoomPlan Structure Mode (`RoomCaptureSession`):** Dedicated rapid parametric wall/door/window/cabinet capture exporting `roomplan.usdz` + `captured_room.json` into the exact same `.scpkg` package.
2. **Exact Pose-to-Image Timestamp Synchronization:**
   - Never fire a separate `AVCaptureSession` while ARKit is running (causes session conflict / tracking loss).
   - Instead, capture directly from the active **`ARFrame`** at shutter press (`frame.capturedImage` + `frame.camera.transform` + `frame.camera.intrinsics` + `frame.sceneDepth` + `frame.timestamp`). Select the highest supported `ARVideoFormat` (up to **4K `3840×2160`** on Pro iPhones with automatic fallback to `1920×1440` if `ProcessInfo.thermalState >= .serious`).
   - **Rule:** Read `frame.camera.intrinsics` dynamically on **every captured frame** (autofocus lens breathing shifts $f_x, f_y$ slightly frame-to-frame!).
   - **Rule:** Reject or warn on shutter press whenever `frame.camera.trackingState != .normal` (preventing corrupted `.limited(.relocalizing)` poses from silently polluting the dataset!).
3. **Zero-Drop Threading & Thermal Guardrails:**
   - Never encode HEIC/JPEG or compress Float32 depth maps on `ARSessionDelegate`'s callback queue (`didUpdate frame:`). Immediately copy/retain only the triggered snapshot buffers onto a dedicated background `DispatchQueue(qos: .userInitiated)` so VIO maintains a rock-solid 60 fps.
   - Monitor `ProcessInfo.thermalStateDidChangeNotification` and display a thermal indicator in the HUD.

---

## 3. Core Capabilities

| Capability | iOS Framework / API | Saved Artifact in `.scpkg` |
| :--- | :--- | :--- |
| **Pose-Synced Photographs** | `ARFrame.capturedImage` (4K/1080p YCbCr → HEIC/PNG) + `ARFrame.camera.transform` + `ARFrame.timestamp` | `frames/<id>/image.heic` + `frame_meta.json` |
| **Dynamic Camera Intrinsics & FOV** | `ARFrame.camera.intrinsics` ($3\times 3$ $K$), `imageResolution`, `exposureDuration`, `exposureOffset` | `frame_meta.json` |
| **LiDAR Depth & Confidence Maps** | `ARFrame.sceneDepth` (raw) + `smoothedSceneDepth`: `depthMap` (`kCVPixelFormatType_DepthFloat32`, meters) + `confidenceMap` (`UInt8`: 0=low, 1=med, 2=high) | `frames/<id>/depth.f32.bin` + `confidence.u8.bin` (zlib compressed) |
| **Scene Reconstruction Mesh** | `ARWorldTrackingConfiguration.sceneReconstruction = .meshWithClassification` (`ARMeshAnchor`) | `mesh/scene_mesh.obj` + `mesh_classifications.json` |
| **RoomPlan Structured Room** | `RoomCaptureSession` → `CapturedRoom` (`USDZ` + `Codable` JSON) | `roomplan/room.usdz` + `roomplan/room.json` |
| **Persistent Spatial Anchors & Relocalization** | `ARWorldMap` (`NSKeyedArchiver` secure coding) + named `ARAnchor`s tagged to `control_point_id` (e.g., `cp_fl01_kitchen_door_ne`) | `worldmap/session.arworldmap` + `anchors.json` |
| **GPS & Compass Heading Prior** | `CLLocationManager` (`kCLLocationAccuracyBest`, `horizontalAccuracy`, `verticalAccuracy`, `altitude`, `CLHeading.trueHeading`, `headingAccuracy`) | `session.json` + per-frame `location` snapshot |
| **Physical Point-to-Point Measurements** | Raycast (`ARRaycastQuery` against `.existingPlaneGeometry` / `.estimatedPlane` + LiDAR mesh) between two tapped 3D points + optional manual laser-tape override entry | `measurements.json` |
| **Equipment & Infrastructure Annotations** | Quick-tag HUD: select floor/room, layer (`electrical`, `plumbing`, `hvac`, `networking`, `security`), label (e.g., `"Main Water Shutoff"`), and optional linked `sentinel_element_id` | `annotations.json` |
| **Local LAN Transfer to Sentinel** | `NWBrowser` (Bonjour `_sentinel-capture._tcp.local`) + `URLSession` resumable HTTP/HTTPS upload to Sentinel LAN endpoint + SHA-256 verification | `POST /api/v1/capture/packages` |

---

## 4. Persistent Spatial Anchors & Cross-Session Relocalization Workflow

How you walk into a room *months later*, photograph a newly installed valve or cable run, and have it land within **±3–5 cm** in Sentinel's canonical building coordinates automatically:

1. **Per-Floor / Per-Zone `ARWorldMap` Library:**
   - During the initial scan of a floor/zone, Sentinel Capture records an `ARWorldMap` containing sparse visual feature descriptors plus **≥3 named `ARAnchor` control points** placed on permanent architectural landmarks (e.g., doorway jamb corners, electrical panel corner, stair landing corner) — and optionally temporary **AprilTag 36h11** fiducials during initial multi-room registration.
   - Sentinel stores the registered transform $T_{\text{building}\leftarrow\text{worldmap}}$ alongside the `worldmap_id` in SQLite (`world_maps` table).
2. **Returning Later (Relocalization):**
   - Open Sentinel Capture → select Floor/Zone → app downloads that zone's compact `ARWorldMap` over LAN (typically 5–25 MB) and launches `config.initialWorldMap = loadedMap`.
   - Point the iPhone around the room for 2–5 seconds until `worldMappingStatus == .mapped` and `trackingState == .normal` (HUD turns green: **"Relocalized to Floor 1"**).
   - Every photo, depth map, and annotation captured now inherits `worldmap_id` and automatically transforms into Building coordinates via:
     $$T_{\text{building}\leftarrow\text{cam}} = T_{\text{building}\leftarrow\text{worldmap}} \cdot T_{\text{worldmap}\leftarrow\text{cam}}^{\text{ARFrame}}$$
3. **Fallback When `ARWorldMap` Fails to Relocalize** (e.g., room was repainted or furniture completely rearranged):
   - Capture proceeds cleanly in a **new local ARKit session** without blocking the user!
   - The user simply taps 3+ known architectural landmarks in the room (creating named `ARAnchor`s) OR Sentinel's backend registers the new session automatically via `hloc` + `LightGlue` against existing keyframes (`visually_registered`), then optionally refreshes the zone's `ARWorldMap`.

---

## 5. Projecting Photographs Onto Registered Geometry

**Question investigated:** *Can photographs captured with calibrated intrinsics, 6-DoF pose, and LiDAR depth be projected directly onto the canonical 3D building geometry?*

**Answer: Yes — via two complementary, mathematically exact mechanisms (verified in PoC 4):**

1. **Forward Projective Texture Mapping (Photo → BIM Wall Overlay in Three.js / WebGPU):**
   - Given a registered photo's world-to-camera matrix $V = (T_{\text{building}\leftarrow\text{cam}}^{\text{CV}})^{-1}$ and intrinsics $K$, any 3D surface point $X_{\text{building}}$ on a canonical BIM wall projects to normalized image coordinates:
     $$(u, v) = \pi(K \cdot V \cdot X_{\text{building}})$$
   - In the browser viewer (Three.js / R3F TSL shader), a **Projective Decal / Shadow-Map Pass** projects the photo cleanly onto visible BIM surfaces where:
     - $0 \le u \le W$, $0 \le v \le H$, and $Z_{\text{cam}} > 0$ (inside camera frustum),
     - $\mathbf{n}_{\text{wall}} \cdot (-\mathbf{v}_{\text{ray}}) > 0.25$ (front-facing surface, prevents bleeding onto back walls),
     - Depth occlusion check passes against either the BIM Z-buffer (shadow-map style) OR the captured LiDAR `depthMap` (preventing foreground furniture/cabinets from projecting onto walls behind them!).
   - **Killer Use Case:** Slide opacity from 0% → 100% on a finished drywall room in Sentinel to project a **registered pre-drywall framing photo** directly onto the exact studs, pipes, and cables behind that wall!
2. **Depth-Aware Back-Projection (Photo Pixel + LiDAR Depth → 3D Building Point):**
   - For any pixel $(u, v)$ clicked in a Sentinel Capture photo (e.g., tapping a shutoff valve or junction box in the photo), sample the aligned `depthMap` at $(u, v)$ (checking `confidenceMap >= 1`) to get depth $d$ (meters), then unproject directly into Building coordinates:
     $$X_{\text{cam}}^{\text{CV}} = d \cdot K^{-1} \begin{bmatrix} u \\ v \\ 1 \end{bmatrix}, \qquad X_{\text{building}} = T_{\text{building}\leftarrow\text{cam}}^{\text{CV}} \cdot X_{\text{cam}}^{\text{CV}}$$
   - This lets you drop exact 3D infrastructure pins (`outlet`, `valve`, `stud`, `junction_box`) by clicking on a 2D photograph!

---

## 6. Minimal Prototype Scaffold Included

A minimal, idiomatic Swift 5.9+ / SwiftUI / ARKit / RoomPlan / CoreLocation prototype scaffold is included at:
- [ios/SentinelCapture/README.md](../ios/SentinelCapture/README.md)
- [ios/SentinelCapture/Sources/PackageSchemaModels.swift](../ios/SentinelCapture/Sources/PackageSchemaModels.swift)
- [ios/SentinelCapture/Sources/CaptureSessionManager.swift](../ios/SentinelCapture/Sources/CaptureSessionManager.swift)
- [ios/SentinelCapture/Sources/CapturePackageWriter.swift](../ios/SentinelCapture/Sources/CapturePackageWriter.swift)
- [ios/SentinelCapture/Sources/LanUploader.swift](../ios/SentinelCapture/Sources/LanUploader.swift)
- [ios/SentinelCapture/Sources/CaptureView.swift](../ios/SentinelCapture/Sources/CaptureView.swift)

*(Note: iOS compilation and physical iPhone 18 Pro deployment require Xcode on macOS; the JSON package format emitted by `CapturePackageWriter.swift` conforms 1:1 to `schemas/spatial_capture_package.schema.json` verified offline in PoC 4.)*
