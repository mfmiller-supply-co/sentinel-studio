import ARKit
import CoreImage
import CryptoKit
import Foundation
import simd

/// Sendable transfer wrapper for raw `CVPixelBuffer`s captured from an active `ARFrame`.
/// Ownership transfers immediately to the `CapturePackageWriter` actor for background encoding.
public struct SendablePixelBuffer: @unchecked Sendable {
    public let buffer: CVPixelBuffer

    public init(_ buffer: CVPixelBuffer) {
        self.buffer = buffer
    }
}

/// Tightly-packed raw depth/confidence buffer extracted synchronously from `ARFrame.sceneDepth`
/// with any row-stride padding removed so downstream NumPy/Rust readers see exact `W * H * bpp` bytes.
public struct PackedDepthSnapshot: Sendable {
    public let width: Int
    public let height: Int
    public let rawDepthFloat32LE: Data
    public let smoothedDepthFloat32LE: Data?
    public let confidenceUInt8: Data?
}

/// Swift concurrency-safe actor that writes an open, content-addressed `.scpkg` directory bundle
/// conforming 1:1 to `schemas/spatial_capture_package.schema.json` and `docs/13-spatial-capture-package-spec.md`.
public actor CapturePackageWriter {
    public nonisolated let packageURL: URL
    public nonisolated let packageId: String
    public nonisolated let sessionId: String

    private let ciContext = CIContext(options: [.useSoftwareRenderer: false])
    private var manifest: CapturePackageManifest
    private var frameCounter: Int = 0
    private var recordedArtifactIndex: [String: ArtifactChecksumRecord] = [:]
    private var videoResolution: (width: Int, height: Int)?
    private var sceneReconstructionMode: String?
    private var environmentProfile: String?
    private var worldAlignment: String?
    private var hasWorldMap: Bool = false
    private var hasSceneMesh: Bool = false
    private var walkedDistanceM: Double?
    private var gpsTrackPoints: [GpsBreadcrumbPoint] = []
    private var outdoorWaypoints: [OutdoorWaypointRecord] = []
    private var latestLocationPrior: LocationPriorRecord?

    public init(
        sessionId: String,
        captureMode: String,
        zoneHint: String,
        spaceHint: String?,
        relocalizedWorldMapId: String?,
        device: DeviceMetadata,
        sceneReconstruction: String? = nil,
        environmentProfile: String? = nil,
        worldAlignment: String? = nil,
        baseDirectory: URL? = nil
    ) throws {
        let rootDir = baseDirectory ?? FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first!
        let stamp = ISO8601DateFormatter.sentinelCompactTimestamp()
        let pkgId = SentinelCaptureVocabulary.makePackageId(
            timestamp: stamp,
            zoneHint: zoneHint,
            sessionId: sessionId
        )
        self.packageId = pkgId
        self.sessionId = sessionId
        self.packageURL = rootDir.appendingPathComponent("\(pkgId).scpkg", isDirectory: true)
        self.sceneReconstructionMode = sceneReconstruction
        self.environmentProfile = environmentProfile
        self.worldAlignment = worldAlignment

        try FileManager.default.createDirectory(at: packageURL, withIntermediateDirectories: true)
        if captureMode == "arkit_spatial" {
            try FileManager.default.createDirectory(
                at: packageURL.appendingPathComponent("frames", isDirectory: true),
                withIntermediateDirectories: true
            )
        }

        let normalizedSpace = spaceHint?.trimmingCharacters(in: .whitespacesAndNewlines)
        self.manifest = CapturePackageManifest(
            schemaVersion: "1.0.0",
            packageId: pkgId,
            captureSessionId: sessionId,
            captureMode: captureMode,
            createdAtUtc: ISO8601DateFormatter.sentinelUtcString(),
            zoneHint: zoneHint.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "fl01" : zoneHint,
            spaceHint: (normalizedSpace?.isEmpty == false) ? normalizedSpace : nil,
            relocalizedFromWorldmapId: relocalizedWorldMapId,
            device: device,
            frames: [],
            anchors: [],
            measurements: [],
            annotations: [],
            artifacts: []
        )
    }

    public func updateHints(zoneHint: String, spaceHint: String?) {
        let trimmedZone = zoneHint.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmedZone.isEmpty {
            manifest.zoneHint = trimmedZone
        }
        let trimmedSpace = spaceHint?.trimmingCharacters(in: .whitespacesAndNewlines)
        manifest.spaceHint = (trimmedSpace?.isEmpty == false) ? trimmedSpace : nil
    }

    public func writeFrame(
        capturedAtUtc: String,
        monotonicTimestamp: TimeInterval,
        transform: simd_float4x4,
        intrinsics: simd_float3x3,
        imageResolution: CGSize,
        trackingState: String,
        worldMappingStatus: String,
        capturedImage: SendablePixelBuffer,
        depthSnapshot: PackedDepthSnapshot?,
        locationPrior: LocationPriorRecord?
    ) throws -> FrameObservationRecord {
        frameCounter += 1
        let frameId = String(format: "%04d", frameCounter)
        let frameDir = packageURL.appendingPathComponent("frames/\(frameId)", isDirectory: true)
        try FileManager.default.createDirectory(at: frameDir, withIntermediateDirectories: true)

        videoResolution = (Int(imageResolution.width), Int(imageResolution.height))
        if let loc = locationPrior {
            latestLocationPrior = loc
        }

        // 1. Write synchronized RGB image (HEIC) preserving exact sensor pixel dimensions matching K.
        let imageRel = "frames/\(frameId)/image.heic"
        let imageURL = packageURL.appendingPathComponent(imageRel)
        let ciImage = CIImage(cvPixelBuffer: capturedImage.buffer)
        guard let colorSpace = CGColorSpace(name: CGColorSpace.displayP3) ?? CGColorSpace(name: CGColorSpace.sRGB) else {
            throw NSError(domain: "SentinelCapture", code: 1, userInfo: [NSLocalizedDescriptionKey: "Missing color space"])
        }
        try ciContext.writeHEIFRepresentation(of: ciImage, to: imageURL, format: .RGBA8, colorSpace: colorSpace)
        try recordArtifact(relativePath: imageRel)

        // 2. Write tightly-packed raw LiDAR Float32 depth map, optional smoothed depth, and UInt8 confidence map.
        var depthRecord: DepthArtifactRecord? = nil
        if let depthSnap = depthSnapshot {
            let depthRel = "frames/\(frameId)/depth.f32.bin"
            try depthSnap.rawDepthFloat32LE.write(to: packageURL.appendingPathComponent(depthRel), options: .atomic)
            try recordArtifact(relativePath: depthRel)

            if let smoothBytes = depthSnap.smoothedDepthFloat32LE {
                let smoothRel = "frames/\(frameId)/depth_smooth.f32.bin"
                try smoothBytes.write(to: packageURL.appendingPathComponent(smoothRel), options: .atomic)
                try recordArtifact(relativePath: smoothRel)
            }

            var confRel: String? = nil
            if let confBytes = depthSnap.confidenceUInt8 {
                let cRel = "frames/\(frameId)/confidence.u8.bin"
                try confBytes.write(to: packageURL.appendingPathComponent(cRel), options: .atomic)
                try recordArtifact(relativePath: cRel)
                confRel = cRel
            }

            depthRecord = DepthArtifactRecord(
                depthPath: depthRel,
                confidencePath: confRel,
                width: depthSnap.width,
                height: depthSnap.height,
                encoding: "float32_meters_le_raw"
            )
        }

        // 3. Record frame metadata (simd_float3x3 is column-major: columns.0.x=fx, columns.1.y=fy, columns.2.x=cx, columns.2.y=cy).
        let intrinsicsRecord = CameraIntrinsicsRecord(
            fx: Double(intrinsics.columns.0.x),
            fy: Double(intrinsics.columns.1.y),
            cx: Double(intrinsics.columns.2.x),
            cy: Double(intrinsics.columns.2.y),
            distortionModel: "none",
            distortionCoeffs: [],
            source: "arkit_frame"
        )

        let frameRecord = FrameObservationRecord(
            frameId: frameId,
            imagePath: imageRel,
            capturedAtUtc: capturedAtUtc,
            arkitMonotonicTimestampS: monotonicTimestamp,
            imageWidth: Int(imageResolution.width),
            imageHeight: Int(imageResolution.height),
            exifOrientation: 1,
            trackingState: trackingState,
            worldMappingStatus: worldMappingStatus,
            frameConvention: "arkit_cam_to_arkit_world",
            cameraToSession4x4: simdToRowMajor16(transform),
            intrinsics: intrinsicsRecord,
            depth: depthRecord,
            locationPrior: locationPrior
        )
        manifest.frames.append(frameRecord)

        let metaRel = "frames/\(frameId)/frame_meta.json"
        try writeJSON(frameRecord, to: packageURL.appendingPathComponent(metaRel))
        try recordArtifact(relativePath: metaRel)
        return frameRecord
    }

    public func appendAnchor(_ anchor: SessionAnchorRecord) {
        manifest.anchors.append(anchor)
    }

    public func removeAnchor(id: String) {
        manifest.anchors.removeAll { $0.anchorId == id }
    }

    public func appendMeasurement(_ measurement: MeasurementRecord) {
        manifest.measurements.append(measurement)
    }

    public func appendAnnotation(_ annotation: AnnotationRecord) {
        manifest.annotations.append(annotation)
    }

    public func setLatestLocationPrior(_ prior: LocationPriorRecord?) {
        if let prior {
            latestLocationPrior = prior
        }
    }

    public func setOutdoorTrack(
        breadcrumbs: [GpsBreadcrumbPoint],
        waypoints: [OutdoorWaypointRecord],
        walkedDistanceM: Double
    ) {
        self.gpsTrackPoints = breadcrumbs
        self.outdoorWaypoints = waypoints
        self.walkedDistanceM = walkedDistanceM
    }

    public func writeOutdoorGeoJSONIfNeeded() throws {
        guard !gpsTrackPoints.isEmpty || !outdoorWaypoints.isEmpty else { return }
        let dir = packageURL.appendingPathComponent("outdoor", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)

        var features: [[String: Any]] = []

        // 1. Continuous GPS walk path (LineString)
        if gpsTrackPoints.count >= 2 {
            let coords: [[Double]] = gpsTrackPoints.map { pt in
                if let alt = pt.altitudeM {
                    return [pt.longitudeDeg, pt.latitudeDeg, alt]
                }
                return [pt.longitudeDeg, pt.latitudeDeg]
            }
            features.append([
                "type": "Feature",
                "geometry": [
                    "type": "LineString",
                    "coordinates": coords,
                ],
                "properties": [
                    "kind": "walk_track",
                    "package_id": manifest.packageId,
                    "zone_hint": manifest.zoneHint,
                    "space_hint": manifest.spaceHint ?? "",
                    "point_count": gpsTrackPoints.count,
                    "walked_distance_m": walkedDistanceM ?? 0.0,
                ],
            ])
        }

        // 2. Geotagged photo locations (Points)
        for frame in manifest.frames {
            guard let loc = frame.locationPrior else { continue }
            var coords: [Double] = [loc.longitudeDeg, loc.latitudeDeg]
            if let alt = loc.altitudeM { coords.append(alt) }
            var props: [String: Any] = [
                "kind": "photo_frame",
                "frame_id": frame.frameId,
                "image_path": frame.imagePath,
                "captured_at_utc": frame.capturedAtUtc,
            ]
            if let h = loc.trueHeadingDeg { props["true_heading_deg"] = h }
            if let acc = loc.horizontalAccuracyM { props["horizontal_accuracy_m"] = acc }
            features.append([
                "type": "Feature",
                "geometry": ["type": "Point", "coordinates": coords],
                "properties": props,
            ])
        }

        // 3. 1-Tap Outdoor Property Waypoint Pins (Points)
        for wp in outdoorWaypoints {
            guard let lat = wp.latitudeDeg, let lon = wp.longitudeDeg else { continue }
            var coords: [Double] = [lon, lat]
            if let alt = wp.altitudeM { coords.append(alt) }
            var props: [String: Any] = [
                "kind": "outdoor_waypoint",
                "waypoint_id": wp.waypointId,
                "label": wp.label,
                "layer": wp.layer,
                "timestamp_utc": wp.timestampUtc,
            ]
            if let fid = wp.frameId { props["frame_id"] = fid }
            if let h = wp.trueHeadingDeg { props["true_heading_deg"] = h }
            if let acc = wp.horizontalAccuracyM { props["horizontal_accuracy_m"] = acc }
            if let notes = wp.notes { props["notes"] = notes }
            features.append([
                "type": "Feature",
                "geometry": ["type": "Point", "coordinates": coords],
                "properties": props,
            ])
        }

        let geojson: [String: Any] = [
            "type": "FeatureCollection",
            "features": features,
        ]
        let data = try JSONSerialization.data(withJSONObject: geojson, options: [.prettyPrinted, .sortedKeys])
        let rel = "outdoor/gps_track.geojson"
        try data.write(to: packageURL.appendingPathComponent(rel), options: .atomic)
        try recordArtifact(relativePath: rel)
    }

    public func writeWorldMapData(_ archivedData: Data) throws {
        let dir = packageURL.appendingPathComponent("worldmap", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let rel = "worldmap/session.arworldmap"
        try archivedData.write(to: packageURL.appendingPathComponent(rel), options: .atomic)
        try recordArtifact(relativePath: rel)
        hasWorldMap = true
    }

    public func writeSceneMesh(_ snapshots: [MeshAnchorSnapshot]) throws {
        guard !snapshots.isEmpty else { return }
        let dir = packageURL.appendingPathComponent("mesh", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)

        let objRel = "mesh/scene_mesh.obj"
        let objURL = packageURL.appendingPathComponent(objRel)
        let classifications = try SceneMeshExporter.exportSnapshots(snapshots, to: objURL)
        try recordArtifact(relativePath: objRel)

        let classRel = "mesh/classifications.json"
        try writeJSON(classifications, to: packageURL.appendingPathComponent(classRel))
        try recordArtifact(relativePath: classRel)
        hasSceneMesh = true
    }

    /// Records a file already written inside `packageURL` (e.g. `roomplan/room.usdz` and `roomplan/room.json`).
    public func recordExistingArtifact(relativePath: String) throws {
        try recordArtifact(relativePath: relativePath)
    }

    public func finalize() throws -> URL {
        // 0. Write Outdoor GeoJSON track & waypoints if recorded.
        try writeOutdoorGeoJSONIfNeeded()

        // 1. Write standalone spec JSON files (`session.json`, `anchors.json`, `measurements.json`, `annotations.json`).
        let sessionMeta = SessionMetadataRecord(
            schemaVersion: "1.0.0",
            packageId: manifest.packageId,
            captureSessionId: manifest.captureSessionId,
            captureMode: manifest.captureMode,
            createdAtUtc: manifest.createdAtUtc,
            finalizedAtUtc: ISO8601DateFormatter.sentinelUtcString(),
            zoneHint: manifest.zoneHint,
            spaceHint: manifest.spaceHint,
            relocalizedFromWorldmapId: manifest.relocalizedFromWorldmapId,
            device: manifest.device,
            arkitVideoWidth: videoResolution?.width,
            arkitVideoHeight: videoResolution?.height,
            sceneReconstruction: sceneReconstructionMode,
            hasWorldMap: hasWorldMap,
            hasSceneMesh: hasSceneMesh,
            environmentProfile: environmentProfile,
            worldAlignment: worldAlignment,
            walkedDistanceM: walkedDistanceM,
            gpsTrackPointCount: gpsTrackPoints.isEmpty ? nil : gpsTrackPoints.count,
            fiducialSpec: manifest.anchors.contains(where: { $0.anchorKind == "apriltag" })
                ? .sentinelAprilTag36h11
                : nil,
            locationPrior: latestLocationPrior
        )

        try writeJSON(sessionMeta, to: packageURL.appendingPathComponent("session.json"))
        try recordArtifact(relativePath: "session.json")

        try writeJSON(manifest.anchors, to: packageURL.appendingPathComponent("anchors.json"))
        try recordArtifact(relativePath: "anchors.json")

        try writeJSON(manifest.measurements, to: packageURL.appendingPathComponent("measurements.json"))
        try recordArtifact(relativePath: "measurements.json")

        try writeJSON(manifest.annotations, to: packageURL.appendingPathComponent("annotations.json"))
        try recordArtifact(relativePath: "annotations.json")

        // 2. Finalize deterministic sorted artifact list in `manifest.json`.
        manifest.artifacts = recordedArtifactIndex.values.sorted { $0.relativePath < $1.relativePath }
        try writeJSON(manifest, to: packageURL.appendingPathComponent("manifest.json"))

        // 3. Hash `manifest.json` too and emit `checksums.sha256` covering every payload artifact + `manifest.json`.
        let manifestRecord = try computeChecksum(relativePath: "manifest.json")
        let allChecksums = (manifest.artifacts + [manifestRecord]).sorted { $0.relativePath < $1.relativePath }
        let checksumLines = allChecksums
            .map { "\($0.sha256)  \($0.relativePath)" }
            .joined(separator: "\n") + "\n"
        try checksumLines.write(
            to: packageURL.appendingPathComponent("checksums.sha256"),
            atomically: true,
            encoding: .utf8
        )
        return packageURL
    }

    private func recordArtifact(relativePath: String) throws {
        let record = try computeChecksum(relativePath: relativePath)
        recordedArtifactIndex[relativePath] = record
    }

    private func computeChecksum(relativePath: String) throws -> ArtifactChecksumRecord {
        let url = packageURL.appendingPathComponent(relativePath)
        let data = try Data(contentsOf: url)
        let digest = SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
        return ArtifactChecksumRecord(relativePath: relativePath, sha256: digest, sizeBytes: data.count)
    }

    private func writeJSON<T: Encodable>(_ value: T, to url: URL) throws {
        let enc = JSONEncoder()
        enc.outputFormatting = [.prettyPrinted, .sortedKeys]
        try enc.encode(value).write(to: url, options: .atomic)
    }

    /// Extracts tightly packed pixel bytes (`width * height * bytesPerPixel`), stripping any CoreVideo row padding.
    public nonisolated static func copyTightlyPackedPixelBuffer(
        _ buffer: CVPixelBuffer,
        bytesPerPixel: Int
    ) -> (width: Int, height: Int, data: Data) {
        CVPixelBufferLockBaseAddress(buffer, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }

        let width = CVPixelBufferGetWidth(buffer)
        let height = CVPixelBufferGetHeight(buffer)
        let bytesPerRow = CVPixelBufferGetBytesPerRow(buffer)
        let tightRowBytes = width * bytesPerPixel

        guard let base = CVPixelBufferGetBaseAddress(buffer), width > 0, height > 0 else {
            return (width, height, Data())
        }

        if bytesPerRow == tightRowBytes {
            return (width, height, Data(bytes: base, count: tightRowBytes * height))
        }

        var packed = Data(capacity: tightRowBytes * height)
        for row in 0..<height {
            let rowPtr = base.advanced(by: row * bytesPerRow)
            packed.append(rowPtr.assumingMemoryBound(to: UInt8.self), count: tightRowBytes)
        }
        return (width, height, packed)
    }

    /// Extracts raw depth, smoothed depth, and confidence buffers from an `ARFrame` synchronously.
    /// When `minValidNearRangeRatio` is set (Outdoor mode), checks if enough LiDAR pixels have valid
    /// near-range returns (0.3 m..4.8 m) so close-up exterior shots keep LiDAR depth while wide yard
    /// views skip storing empty/far-field depth blobs.
    public nonisolated static func extractDepthSnapshot(
        from frame: ARFrame,
        minValidNearRangeRatio: Double? = nil
    ) -> PackedDepthSnapshot? {
        guard let sceneDepth = frame.sceneDepth else { return nil }
        let (dw, dh, rawBytes) = copyTightlyPackedPixelBuffer(sceneDepth.depthMap, bytesPerPixel: 4)
        guard !rawBytes.isEmpty else { return nil }

        if let minRatio = minValidNearRangeRatio {
            let pixelCount = dw * dh
            guard pixelCount > 0 else { return nil }
            let strideStep = max(1, pixelCount / 1024) // fast ~1024-sample check (<0.05 ms)
            var sampled = 0
            var validNear = 0
            rawBytes.withUnsafeBytes { rawPtr in
                let floats = rawPtr.bindMemory(to: Float32.self)
                var i = 0
                while i < floats.count {
                    let d = floats[i]
                    sampled += 1
                    if d.isFinite && d >= 0.3 && d <= 4.8 {
                        validNear += 1
                    }
                    i += strideStep
                }
            }
            if sampled == 0 || (Double(validNear) / Double(sampled)) < minRatio {
                return nil
            }
        }

        let smoothBytes: Data?
        if let smoothMap = frame.smoothedSceneDepth?.depthMap {
            let (sw, sh, sData) = copyTightlyPackedPixelBuffer(smoothMap, bytesPerPixel: 4)
            smoothBytes = (sw == dw && sh == dh && !sData.isEmpty) ? sData : nil
        } else {
            smoothBytes = nil
        }

        let confBytes: Data?
        if let confMap = sceneDepth.confidenceMap {
            let (_, _, cData) = copyTightlyPackedPixelBuffer(confMap, bytesPerPixel: 1)
            confBytes = cData.isEmpty ? nil : cData
        } else {
            confBytes = nil
        }

        return PackedDepthSnapshot(
            width: dw,
            height: dh,
            rawDepthFloat32LE: rawBytes,
            smoothedDepthFloat32LE: smoothBytes,
            confidenceUInt8: confBytes
        )
    }
}
