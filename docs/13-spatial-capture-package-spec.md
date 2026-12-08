# 13 — Standardized Spatial Capture Package Format (`.scpkg`)

To ensure that **every single byte of sensor data** collected during initial capture is preserved cleanly for decades—independent of iOS versions, app updates, or future CV breakthroughs—all captures from **Sentinel Capture** (and batch imports of historical photos or third-party scans) are packaged as an open, self-contained, content-addressed **Spatial Capture Package** (`.scpkg` directory bundle or uncompressed `.tar`/`.zip` archive for LAN transfer).

---

## 1. Bundle Layout

```text
<YYYYMMDDTHHMMSSZ>_<zone>_<session_uuid8>.scpkg/
├── manifest.json                  # Package schema version, session ID, inventory, SHA-256 index
├── session.json                   # Device model, iOS version, capture mode, ARKit config, worldMap ref, GPS prior
├── anchors.json                   # Named ARAnchors (control points, landmarks, AprilTags) in ARKit session frame
├── measurements.json              # In-session 3D raycast & manual laser-tape measurements
├── annotations.json               # Equipment, room, wall, and infrastructure tags linked to frames/3D points
├── frames/
│   ├── 0001/
│   │   ├── frame_meta.json        # Exact acquisition timestamp, 6-DoF camera.transform (4x4), intrinsics K (3x3),
│   │   │                          # trackingState, worldMappingStatus, exposure, CLLocation, CLHeading, raw EXIF
│   │   ├── image.heic             # Synchronized ARFrame RGB image (or .jpg / .dng for historical imports)
│   │   ├── depth.f32.bin.zlib     # Optional: ARFrame.sceneDepth.depthMap (Float32 meters, row-major W_d x H_d)
│   │   ├── depth_smooth.f32.bin.zlib # Optional: smoothedSceneDepth.depthMap
│   │   └── confidence.u8.bin.zlib # Optional: ARFrame.sceneDepth.confidenceMap (UInt8: 0=low, 1=med, 2=high)
│   └── 0002/
│       └── ...
├── worldmap/
│   └── session.arworldmap         # Optional: NSKeyedArchiver ARWorldMap for cross-session relocalization
├── roomplan/
│   ├── room.usdz                  # Optional: RoomCaptureSession parametric USDZ
│   └── room.json                  # Optional: CapturedRoom JSON export
├── mesh/
│   ├── scene_mesh.obj             # Optional: Exported ARMeshAnchor geometry in ARKit session frame
│   └── classifications.json       # Optional: Per-face ARMeshClassification (wall, floor, ceiling, door, window)
└── checksums.sha256               # Standard sha256sum file verifying every artifact in the package
```

---

## 2. Design Guarantees

1. **Zero Proprietary Container Lock-In:** Standard UTF-8 JSON + HEIC/JPEG + raw IEEE-754 Float32 depth grids (optionally zlib-compressed) + standard OBJ/USDZ. Any Python, Rust, C++, or future 2045 tool can inspect it with standard libraries.
2. **Strict Raw-vs-Derived Separation:** A `.scpkg` bundle contains **only immutable raw sensor data and session-local coordinates** (`arkit:<session_id>` or `wgs84` EXIF priors). Derived building-relative transforms live in Sentinel's SQLite `observation_registrations` table so improved registration algorithms can reprocess `.scpkg` bundles cleanly at any time.
3. **Exact Synchronization Contract:**
   - Every `frames/<id>/frame_meta.json` records BOTH `wall_clock_utc` (ISO-8601 with milliseconds) AND `arkit_monotonic_timestamp_s` (`ARFrame.timestamp`), confirming the image, camera pose, intrinsics $K$, and LiDAR depth map originated from the **exact same `ARFrame`**.
   - Camera pose is stored explicitly as `camera_to_session_4x4_row_major` (in `camera_arkit` convention: `+X right, +Y up, -Z forward` → `arkit` Y-up world), with the frame convention declared verbatim in `frame_convention: "arkit_cam_to_arkit_world"` so downstream converters can never misinterpret matrix handedness or transpose order.
4. **End-to-End Integrity:** `LanUploader.swift` computes `checksums.sha256` on-device before transmitting over LAN. Sentinel's ingest endpoint verifies every single file hash before acknowledging `201 Created` (allowing safe cleanup of device cache only after cryptographic confirmation!).
5. **Works for Historical Photo Batches Too:** Importing a folder of 2019 framing photos generates the exact same `.scpkg` structure with `capture_mode = "historical_import"`, preserving full `exiftool` JSON inside `frame_meta.json` and leaving `pose_in_session = null` + `depth = null` until registered!

---

## 3. Formal Schema

The machine-verifiable JSON Schema for `manifest.json`, `session.json`, and `frame_meta.json` lives at:
- [schemas/spatial_capture_package.schema.json](../schemas/spatial_capture_package.schema.json)
