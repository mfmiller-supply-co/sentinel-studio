# Sentinel Capture — Minimal Native iOS Prototype (Swift / SwiftUI / ARKit / RoomPlan)

Purpose-built local-only iOS companion prototype for capturing pose-synchronized photographs, calibrated intrinsics, LiDAR depth + confidence maps, `ARWorldMap` relocalization data, `RoomPlan` structure, physical measurements, and equipment annotations into open **`.scpkg`** bundles transferred to Sentinel over your local LAN.

> **Build Environment Note:** These Swift source files were authored on Windows during Phase 0 and have not been compiled with Xcode here. Open them in Xcode 16+ on macOS targeting iOS 18+ (physical LiDAR-equipped iPhone Pro required; ARKit + LiDAR do not run in the iOS Simulator).

## Required `Info.plist` Keys

Add the following keys to your Xcode target's `Info.plist`:
- `NSCameraUsageDescription`: `"Sentinel Capture uses the camera and LiDAR sensor to record spatially registered photos and room geometry locally."`
- `NSLocationWhenInUseUsageDescription`: `"Sentinel Capture records GPS and compass heading as an initial geographic prior for outdoor and whole-property alignment."`
- `NSLocalNetworkUsageDescription`: `"Sentinel Capture discovers your local Sentinel server over Bonjour and transfers capture packages over your home LAN."`
- `NSBonjourServices`: `["_sentinel-capture._tcp"]`
- `UIRequiredDeviceCapabilities`: `["arkit", "lidar-scanner"]`

## Quick Start on macOS (Xcode 16+)

**Option A — Turnkey via XcodeGen (fastest):**
```bash
brew install xcodegen
cd digital-twin/ios/SentinelCapture
xcodegen generate
open SentinelCapture.xcodeproj
```
Then select your **Apple Development Team** under *Signing & Capabilities*, connect your iPhone 18 Pro via USB-C, and press **Run (`Cmd+R`)**.

**Option B — Manual Xcode Project (no XcodeGen needed):**
1. Open Xcode → *File → New → Project → iOS App* (`SentinelCapture`, Interface: SwiftUI, Language: Swift, Deployment Target: iOS 18.0+).
2. Drag all files from `Sources/` and `Info.plist` into the project target.
3. Select your Apple Development Team and run on your connected iPhone 18 Pro.

## Source Overview

- [`project.yml`](project.yml) & [`Info.plist`](Info.plist) — Turnkey XcodeGen manifest & privacy/Bonjour/LiDAR declarations.
- [`Sources/SentinelCaptureApp.swift`](Sources/SentinelCaptureApp.swift) — `@main` SwiftUI entry point with Spatial Capture and RoomPlan tabs.
- [`Sources/PackageSchemaModels.swift`](Sources/PackageSchemaModels.swift) — `Codable` models matching `schemas/spatial_capture_package.schema.json` 1:1.
- [`Sources/CaptureSessionManager.swift`](Sources/CaptureSessionManager.swift) — Manages `ARSession` (`ARWorldTrackingConfiguration` with 4K fallback + `.sceneDepth` + `.smoothedSceneDepth` + `.meshWithClassification`), `ARWorldMap` relocalization, `CLLocationManager` GPS/heading, named landmark `ARAnchor`s, raycast measurements, and off-main-thread snapshot extraction.
- [`Sources/RoomPlanCaptureView.swift`](Sources/RoomPlanCaptureView.swift) — Dedicated `RoomCaptureSession` structural mode exporting `room.usdz` + `room.json`.
- [`Sources/SceneMeshExporter.swift`](Sources/SceneMeshExporter.swift) — Exports `ARMeshAnchor` triangles in ARKit session frame to standard `.obj`.
- [`Sources/CapturePackageWriter.swift`](Sources/CapturePackageWriter.swift) — Writes `.scpkg` directory bundles (`HEIC`, Float32 depth & UInt8 confidence maps, `ARWorldMap`, `manifest.json`, and `CryptoKit` `checksums.sha256`).
- [`Sources/LanUploader.swift`](Sources/LanUploader.swift) — Local-only Bonjour (`NWBrowser`) discovery + `URLSession` upload to Sentinel over LAN.
- [`Sources/CaptureView.swift`](Sources/CaptureView.swift) — Minimal SwiftUI HUD with tracking/relocalization/thermal badges, pose-synced shutter, landmark anchor drop, and measurement tool.
