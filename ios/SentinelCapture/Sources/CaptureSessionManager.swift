import ARKit
import Combine
import CoreLocation
import Foundation
import UIKit
import simd

/// Lightweight 3D marker rendered in the live `ARSCNView` HUD for immediate visual confirmation
/// of dropped AprilTags, architectural landmarks, measurement endpoints, and annotations.
public struct SceneOverlayMarker: Identifiable, Equatable, Sendable {
    public enum Kind: String, Sendable {
        case apriltag
        case landmark
        case annotation
        case measurePending
        case measurePoint
    }

    public let id: String
    public let position: SIMD3<Float>
    public let kind: Kind
    public let label: String
}

/// 3D segment rendered between two raycast measurement endpoints.
public struct MeasurementOverlaySegment: Identifiable, Equatable, Sendable {
    public let id: String
    public let start: SIMD3<Float>
    public let end: SIMD3<Float>
    public let distanceM: Double
}

/// Defines sensor, alignment, Auto-Walk spacing, and artifact policies for Indoor vs. Outdoor capture.
public enum CaptureEnvironmentProfile: String, Sendable, CaseIterable {
    case indoorSpatial = "indoor_spatial"
    case outdoorExterior = "outdoor_exterior"
    case outdoorProperty = "outdoor_property"

    public var isOutdoor: Bool {
        self != .indoorSpatial
    }

    public var defaultZoneHint: String {
        switch self {
        case .indoorSpatial: return "fl01"
        case .outdoorExterior: return "ext"
        case .outdoorProperty: return "site"
        }
    }

    public var defaultSpaceHint: String {
        switch self {
        case .indoorSpatial: return "mechanical-room"
        case .outdoorExterior: return "house-exterior"
        case .outdoorProperty: return "property-walk"
        }
    }

    public var autoWalkMinTranslationM: Float {
        switch self {
        case .indoorSpatial: return 0.65
        case .outdoorExterior: return 1.20
        case .outdoorProperty: return 2.50
        }
    }

    public var autoWalkMinRotationRad: Float {
        switch self {
        case .indoorSpatial: return 0.384   // ~22 deg
        case .outdoorExterior: return 0.262 // ~15 deg (tight photogrammetry corner overlap)
        case .outdoorProperty: return 0.489 // ~28 deg
        }
    }

    public var autoWalkMinIntervalS: TimeInterval {
        switch self {
        case .indoorSpatial: return 0.75
        case .outdoorExterior: return 0.85
        case .outdoorProperty: return 1.25
        }
    }

    /// Outdoor modes only persist LiDAR depth when near-range geometry (0.3–4.8 m) is actually present.
    public var smartDepthMinValidRatio: Double? {
        switch self {
        case .indoorSpatial: return nil
        case .outdoorExterior: return 0.12
        case .outdoorProperty: return 0.18
        }
    }
}

/// Summary returned when finalizing a `.scpkg` capture session.
public struct FinalizedPackageSummary: Sendable {
    public let packageURL: URL
    public let packageId: String
    public let profile: CaptureEnvironmentProfile
    public let frameCount: Int
    public let anchorCount: Int
    public let measurementCount: Int
    public let annotationCount: Int
    public let hasWorldMap: Bool
    public let hasMesh: Bool
    public let hasGpsTrack: Bool
    public let walkedDistanceM: Double
    public let durationSeconds: Int
}

/// Coordinates ARKit 6-DoF tracking, synchronized frame/depth snapshotting, ARWorldMap relocalization,
/// AprilTag & architectural landmark ARAnchors, point-to-point + manual measurements, annotations,
/// SceneKit 3D markers, and CoreLocation GPS/heading priors.
@MainActor
public final class CaptureSessionManager: NSObject, ObservableObject {
    public private(set) var session = ARSession()
    private let locationManager = CLLocationManager()
    private let aprilTagQueue = DispatchQueue(label: "local.sentinel.apriltag", qos: .utility)

    @Published public private(set) var isSessionActive: Bool = false
    @Published public private(set) var isFinalizing: Bool = false
    @Published public private(set) var cameraFeedReady: Bool = false
    @Published public private(set) var cameraErrorMessage: String? = nil
    /// Live smoothed camera pitch above horizon in degrees (`0°` = level, `+` = tilted up, `-` = tilted down).
    @Published public private(set) var cameraPitchDeg: Double = 0.0
    /// Live smoothed camera horizon roll in degrees (`0°` = level).
    @Published public private(set) var cameraRollDeg: Double = 0.0
    /// True when angular turn rate or walking speed is too fast for blur-free photogrammetry.
    @Published public private(set) var isMotionTooFast: Bool = false
    /// Published live GPS breadcrumb path for the Yard mini-map radar HUD.
    @Published public private(set) var radarBreadcrumbs: [GpsBreadcrumbPoint] = []
    @Published public private(set) var activeProfile: CaptureEnvironmentProfile = .indoorSpatial
    @Published public private(set) var activeZoneHint: String = "fl01"
    @Published public private(set) var activeSpaceHint: String = "mechanical-room"
    @Published public private(set) var activePackageId: String?

    @Published public private(set) var trackingStateLabel: String = "initializing"
    @Published public private(set) var worldMappingLabel: String = "not_available"
    @Published public private(set) var isRelocalized: Bool = false
    @Published public private(set) var relocalizedWorldMapId: String?
    @Published public private(set) var thermalState: ProcessInfo.ThermalState = ProcessInfo.processInfo.thermalState

    @Published public private(set) var capturedFrameCount: Int = 0
    @Published public private(set) var normalFrameCount: Int = 0
    @Published public private(set) var degradedFrameCount: Int = 0
    @Published public private(set) var lastCapturedFrameId: String?
    @Published public private(set) var meshAnchorCount: Int = 0

    @Published public private(set) var droppedAnchors: [SessionAnchorRecord] = []
    @Published public private(set) var droppedAprilTagIds: Set<Int> = []
    @Published public private(set) var measurements: [MeasurementRecord] = []
    @Published public private(set) var annotations: [AnnotationRecord] = []

    @Published public private(set) var isAwaitingSecondMeasurePoint: Bool = false
    @Published public private(set) var lastMeasurementM: Double?
    @Published public private(set) var sceneMarkers: [SceneOverlayMarker] = []
    @Published public private(set) var measurementSegments: [MeasurementOverlaySegment] = []

    @Published public var showMeshWireframe: Bool = false
    @Published public var autoAprilTagDetectionEnabled: Bool = true
    @Published public private(set) var detectedAprilTags: [DetectedAprilTag] = []
    @Published public private(set) var isScanningAprilTag: Bool = false

    @Published public private(set) var isAutoWalkActive: Bool = false
    @Published public private(set) var autoWalkEventText: String?

    /// Live active-session duration in seconds (used for Indoor 2:30 drift-guard pacing & Outdoor timer).
    @Published public private(set) var sessionElapsedSeconds: Int = 0
    /// Indoor drift-guard level: 0 = optimal (<1:45), 1 = wrap up (1:45..2:29), 2 = finish room (>=2:30).
    @Published public private(set) var indoorTimerStage: Int = 0

    @Published public private(set) var latestLocationPrior: LocationPriorRecord?
    @Published public private(set) var walkedDistanceM: Double = 0.0
    @Published public private(set) var gpsBreadcrumbCount: Int = 0
    @Published public private(set) var outdoorWaypoints: [OutdoorWaypointRecord] = []

    private var activeWriter: CapturePackageWriter?
    private var activeConfig: ARWorldTrackingConfiguration?
    private var pendingMeasureStart: simd_float3?
    private var droppedARAnchorsById: [String: ARAnchor] = [:]
    private var latestRawLocation: RawLocationSnapshot?
    private var latestRawHeading: RawHeadingSnapshot?
    private var gpsBreadcrumbs: [GpsBreadcrumbPoint] = []
    private var lastRecordedGpsLatLon: (lat: Double, lon: Double)?
    private var lastBreadcrumbWallTime: Date = .distantPast

    private var lastAutoTagScanTime: TimeInterval = 0
    private var lastAttitudePublishTime: TimeInterval = 0
    private var lastMotionSampleTransform: simd_float4x4?
    private var lastMotionSampleTime: TimeInterval = 0
    private var blurGuardUntilTime: TimeInterval = 0
    private var autoTagScanInFlight: Bool = false
    private var lastAutoCaptureTransform: simd_float4x4?
    private var lastAutoCaptureTime: TimeInterval = 0
    private var pendingFrameTasks: Int = 0
    private var sessionTimer: Timer?
    private var didTriggerWrapUpHaptic: Bool = false
    private var isCameraAttached: Bool = false
    private var isPreviewDesired: Bool = false
    private var cameraRetryAttempt: Int = 0
    private var cameraWatchdogTask: Task<Void, Never>?
    private var cameraRetryTask: Task<Void, Never>?

    public override init() {
        super.init()
        session.delegate = self
        locationManager.delegate = self
        locationManager.desiredAccuracy = kCLLocationAccuracyBest
        locationManager.headingFilter = 1.0

        NotificationCenter.default.addObserver(
            forName: ProcessInfo.thermalStateDidChangeNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor in
                self?.thermalState = ProcessInfo.processInfo.thermalState
            }
        }
    }

    /// Attaches a freshly created `ARSCNView`'s native `ARSession` to this manager.
    public func attachCameraSession(_ newSession: ARSession) {
        cameraWatchdogTask?.cancel()
        cameraRetryTask?.cancel()
        if session !== newSession {
            session.pause()
            session.delegate = nil
            session = newSession
        }
        session.delegate = self
        isCameraAttached = true
        cameraFeedReady = false
        cameraErrorMessage = nil
        cameraRetryAttempt = 0
    }

    /// Detaches an outgoing `ARSCNView`'s `ARSession` cleanly when leaving the Yard tab.
    public func detachCameraSession(_ oldSession: ARSession) {
        cameraWatchdogTask?.cancel()
        cameraRetryTask?.cancel()
        isPreviewDesired = false
        if session === oldSession {
            session.pause()
            session.delegate = nil
            isCameraAttached = false
            cameraFeedReady = false
        }
    }

    /// Starts a fresh ARKit spatial capture session for Indoor, Outdoor House Exterior, or Property Walk.
    public func startSpatialSession(
        zoneHint: String,
        spaceHint: String?,
        profile: CaptureEnvironmentProfile = .indoorSpatial,
        initialWorldMapURL: URL? = nil,
        worldMapId: String? = nil
    ) throws {
        locationManager.requestWhenInUseAuthorization()
        locationManager.startUpdatingLocation()
        locationManager.startUpdatingHeading()

        let normalizedZone = zoneHint.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            ? profile.defaultZoneHint
            : zoneHint
        let normalizedSpace = spaceHint?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""

        let sessionId = "sess_\(UUID().uuidString.prefix(8).lowercased())"
        let enableMesh = !profile.isOutdoor && ARWorldTrackingConfiguration.supportsSceneReconstruction(.meshWithClassification)
        let alignmentName = profile.isOutdoor ? "gravity_and_heading" : "gravity"

        let writer = try CapturePackageWriter(
            sessionId: sessionId,
            captureMode: "arkit_spatial",
            zoneHint: normalizedZone,
            spaceHint: normalizedSpace.isEmpty ? nil : normalizedSpace,
            relocalizedWorldMapId: worldMapId,
            device: DeviceMetadata.current(),
            sceneReconstruction: enableMesh ? "meshWithClassification" : "none",
            environmentProfile: profile.rawValue,
            worldAlignment: alignmentName,
            baseDirectory: SentinelStorageManager.shared.activeDirectoryURL
        )

        self.activeWriter = writer
        self.activeProfile = profile
        self.activePackageId = writer.packageId
        self.activeZoneHint = normalizedZone
        self.activeSpaceHint = normalizedSpace
        self.relocalizedWorldMapId = worldMapId
        self.isRelocalized = false
        self.capturedFrameCount = 0
        self.normalFrameCount = 0
        self.degradedFrameCount = 0
        self.lastCapturedFrameId = nil
        self.meshAnchorCount = 0
        self.droppedAnchors = []
        self.droppedAprilTagIds = []
        self.droppedARAnchorsById = [:]
        self.measurements = []
        self.annotations = []
        self.pendingMeasureStart = nil
        self.isAwaitingSecondMeasurePoint = false
        self.lastMeasurementM = nil
        self.sceneMarkers = []
        self.measurementSegments = []
        self.detectedAprilTags = []
        self.isAutoWalkActive = false
        self.autoWalkEventText = nil
        self.lastAutoCaptureTransform = nil
        self.lastAutoCaptureTime = 0
        self.walkedDistanceM = 0.0
        self.gpsBreadcrumbCount = 0
        self.outdoorWaypoints = []
        self.gpsBreadcrumbs = []
        self.radarBreadcrumbs = []
        self.isMotionTooFast = false
        self.lastMotionSampleTransform = nil
        self.lastMotionSampleTime = 0
        self.blurGuardUntilTime = 0
        self.lastRecordedGpsLatLon = nil
        self.lastBreadcrumbWallTime = .distantPast
        self.autoAprilTagDetectionEnabled = !profile.isOutdoor
        self.sessionElapsedSeconds = 0
        self.indoorTimerStage = 0
        self.didTriggerWrapUpHaptic = false
        startSessionTimer()

        let config = Self.makeSafeWorldTrackingConfig(
            isOutdoor: profile.isOutdoor,
            enableMesh: enableMesh,
            worldMapURL: profile.isOutdoor ? nil : initialWorldMapURL
        )

        self.activeConfig = config
        self.isSessionActive = true
        self.isPreviewDesired = true
        self.cameraRetryAttempt = 0
        runSessionWithWatchdog(config, options: [.resetTracking, .removeExistingAnchors])
    }

    /// Runs a lightweight live ARKit + GPS preview for the Yard tab WITHOUT creating an empty `.scpkg`
    /// folder on disk until the user explicitly taps Start.
    public func startOutdoorPreviewOnly() {
        guard !isSessionActive else {
            resumeCameraSessionIfActive()
            return
        }
        isPreviewDesired = true
        guard isCameraAttached else { return }

        locationManager.requestWhenInUseAuthorization()
        locationManager.startUpdatingLocation()
        locationManager.startUpdatingHeading()

        let config = Self.makeSafeWorldTrackingConfig(
            isOutdoor: true,
            enableMesh: false,
            worldMapURL: nil
        )
        self.activeConfig = config
        self.cameraRetryAttempt = 0
        runSessionWithWatchdog(config, options: [.resetTracking, .removeExistingAnchors])
    }

    /// Manually retries starting the live outdoor camera after an interruption or hardware handoff error.
    public func retryCameraPreview() {
        cameraRetryAttempt = 0
        cameraErrorMessage = nil
        cameraFeedReady = false
        isPreviewDesired = true
        let config = Self.makeSafeWorldTrackingConfig(
            isOutdoor: true,
            enableMesh: false,
            worldMapURL: nil,
            compatibilityFallback: false
        )
        activeConfig = config
        runSessionWithWatchdog(config, options: [.resetTracking, .removeExistingAnchors])
    }

    private func runSessionWithWatchdog(
        _ config: ARWorldTrackingConfiguration,
        options: ARSession.RunOptions
    ) {
        cameraWatchdogTask?.cancel()
        cameraRetryTask?.cancel()
        cameraFeedReady = false
        cameraErrorMessage = nil
        session.delegate = self
        session.run(config, options: options)

        let expectedSession = session
        cameraWatchdogTask = Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 1_800_000_000)
            guard !Task.isCancelled, let self else { return }
            guard self.isCameraAttached, self.session === expectedSession, !self.cameraFeedReady else { return }
            self.recoverCameraSession(reason: "Camera warming up — retrying sensor handoff…")
        }
    }

    private func recoverCameraSession(reason: String) {
        guard isCameraAttached, (isPreviewDesired || isSessionActive) else { return }
        cameraWatchdogTask?.cancel()
        cameraRetryTask?.cancel()

        guard cameraRetryAttempt < 3 else {
            cameraErrorMessage = reason
            return
        }

        cameraRetryAttempt += 1
        let attempt = cameraRetryAttempt
        let useFallback = attempt >= 2
        let delayNs: UInt64 = attempt == 1 ? 550_000_000 : (attempt == 2 ? 800_000_000 : 1_200_000_000)
        cameraErrorMessage = "Reconnecting camera (\(attempt)/3)…"
        session.pause()

        let expectedSession = session
        cameraRetryTask = Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: delayNs)
            guard !Task.isCancelled, let self else { return }
            guard self.isCameraAttached, self.session === expectedSession else { return }
            let isOutdoor = !self.isSessionActive || self.activeProfile.isOutdoor
            let retryConfig = Self.makeSafeWorldTrackingConfig(
                isOutdoor: isOutdoor,
                enableMesh: !useFallback && !isOutdoor && ARWorldTrackingConfiguration.supportsSceneReconstruction(.meshWithClassification),
                worldMapURL: nil,
                compatibilityFallback: useFallback
            )
            self.activeConfig = retryConfig
            self.runSessionWithWatchdog(retryConfig, options: [.resetTracking, .removeExistingAnchors])
        }
    }

    /// Cancels an active recording session cleanly without saving an incomplete package.
    public func cancelActiveSession() {
        isAutoWalkActive = false
        stopSessionTimer()
        if let writer = activeWriter {
            let url = writer.packageURL
            try? FileManager.default.removeItem(at: url)
        }
        activeWriter = nil
        isSessionActive = false
        capturedFrameCount = 0
        walkedDistanceM = 0
        outdoorWaypoints = []
        gpsBreadcrumbs = []
        radarBreadcrumbs = []
        isMotionTooFast = false
        autoWalkEventText = nil
        startOutdoorPreviewOnly()
    }

    /// Selects a validated back wide-angle 1080p SDR videoFormat on iPhone 18 Pro / iOS 27 so
    /// ARImageSensor's internal `AVCapturePhotoOutput` never hits an unsupported 4K/HDR/ultrawide mode.
    /// When `compatibilityFallback` is true, falls back to Apple's minimal `.gravity` default config
    /// (no custom videoFormat, no sceneDepth) so the live camera feed always recovers cleanly.
    private static func makeSafeWorldTrackingConfig(
        isOutdoor: Bool,
        enableMesh: Bool,
        worldMapURL: URL?,
        compatibilityFallback: Bool = false
    ) -> ARWorldTrackingConfiguration {
        let config = ARWorldTrackingConfiguration()
        if compatibilityFallback {
            config.worldAlignment = .gravity
            config.planeDetection = []
            return config
        }

        config.worldAlignment = isOutdoor ? .gravityAndHeading : .gravity
        config.planeDetection = isOutdoor ? [] : [.horizontal, .vertical]

        let backWideFormats = ARWorldTrackingConfiguration.supportedVideoFormats.filter {
            $0.captureDevicePosition == .back && $0.captureDeviceType == .builtInWideAngleCamera
        }
        if let safe1080 = backWideFormats.first(where: {
            Int($0.imageResolution.width) == 1920 && !$0.isVideoHDRSupported
        }) ?? backWideFormats.first(where: {
            Int($0.imageResolution.width) <= 1920
        }) {
            config.videoFormat = safe1080
        }

        if ARWorldTrackingConfiguration.supportsFrameSemantics(.sceneDepth) {
            config.frameSemantics.insert(.sceneDepth)
        }
        if !isOutdoor && ARWorldTrackingConfiguration.supportsFrameSemantics(.smoothedSceneDepth) {
            config.frameSemantics.insert(.smoothedSceneDepth)
        }
        if enableMesh {
            config.sceneReconstruction = .meshWithClassification
        }

        if !isOutdoor,
           let mapURL = worldMapURL,
           let mapData = try? Data(contentsOf: mapURL),
           let worldMap = try? NSKeyedUnarchiver.unarchivedObject(ofClass: ARWorldMap.self, from: mapData) {
            config.initialWorldMap = worldMap
        }
        return config
    }

    /// Updates zone/space metadata on the currently open session (before finalizing).
    public func updateSessionHints(zoneHint: String, spaceHint: String) {
        let trimmedZone = zoneHint.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedSpace = spaceHint.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmedZone.isEmpty {
            activeZoneHint = trimmedZone
        }
        activeSpaceHint = trimmedSpace
        if let writer = activeWriter {
            Task {
                await writer.updateHints(
                    zoneHint: activeZoneHint,
                    spaceHint: trimmedSpace.isEmpty ? nil : trimmedSpace
                )
            }
        }
    }

    /// Pauses ARKit cleanly when switching to RoomPlan or Sessions tab so `RoomCaptureSession` never collides.
    public func pauseCameraSession() {
        cameraWatchdogTask?.cancel()
        cameraRetryTask?.cancel()
        isPreviewDesired = false
        isAutoWalkActive = false
        cameraFeedReady = false
        stopSessionTimer()
        session.pause()
        locationManager.stopUpdatingLocation()
        locationManager.stopUpdatingHeading()
    }

    /// Toggles hands-free Auto-Walk mode: automatically snaps synchronized RGB + LiDAR keyframes
    /// every ~0.65 m or 22° of smooth movement and auto-anchors detected AprilTag 36h11 cards.
    public func toggleAutoWalk() {
        if isAutoWalkActive {
            stopAutoWalk()
        } else {
            startAutoWalk()
        }
    }

    public func startAutoWalk() {
        guard isSessionActive else { return }
        if !activeProfile.isOutdoor {
            autoAprilTagDetectionEnabled = true
        }
        lastAutoCaptureTransform = nil
        lastAutoCaptureTime = 0
        autoWalkEventText = activeProfile.isOutdoor
            ? "Outdoor Auto-Walk ON — walk steady around your house/yard"
            : "Auto-Walk active — walk slowly around the room"
        isAutoWalkActive = true
    }

    public func stopAutoWalk() {
        isAutoWalkActive = false
        autoWalkEventText = nil
    }

    /// Resumes an already-active ARKit session without resetting tracking or anchors.
    public func resumeCameraSessionIfActive() {
        guard isSessionActive, let config = activeConfig else { return }
        isPreviewDesired = true
        guard isCameraAttached else { return }
        locationManager.startUpdatingLocation()
        locationManager.startUpdatingHeading()
        runSessionWithWatchdog(config, options: [])
        startSessionTimer()
    }

    private func startSessionTimer() {
        stopSessionTimer()
        sessionTimer = Timer.scheduledTimer(withTimeInterval: 1.0, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self, self.isSessionActive, !self.isFinalizing else { return }
                self.sessionElapsedSeconds += 1
                if !self.activeProfile.isOutdoor {
                    if self.sessionElapsedSeconds >= 150 {
                        self.indoorTimerStage = 2
                    } else if self.sessionElapsedSeconds >= 105 {
                        self.indoorTimerStage = 1
                        if !self.didTriggerWrapUpHaptic && self.sessionElapsedSeconds >= 120 {
                            self.didTriggerWrapUpHaptic = true
                            self.autoWalkEventText = "2:00 — head back to doorway & tap Finish"
                        }
                    } else {
                        self.indoorTimerStage = 0
                    }
                } else {
                    self.indoorTimerStage = 0
                }
            }
        }
    }

    private func stopSessionTimer() {
        sessionTimer?.invalidate()
        sessionTimer = nil
    }

    /// Captures a single synchronized ARFrame (RGB + exact same-timestamp 6-DoF pose + dynamic K + LiDAR depth/confidence).
    /// Returns the assigned frame ID on acceptance, or `nil` if tracking is degraded (unless `allowDegradedTracking` is true).
    @discardableResult
    public func captureSynchronizedPhoto(allowDegradedTracking: Bool = false) -> String? {
        guard let frame = session.currentFrame, let writer = activeWriter else { return nil }
        let isNormalTracking: Bool
        if case .normal = frame.camera.trackingState {
            isNormalTracking = true
        } else {
            isNormalTracking = false
        }
        if !allowDegradedTracking && !isNormalTracking {
            return nil
        }

        // Snapshot all sensor data synchronously from the exact acquisition ARFrame.
        let capturedAtUtc = ISO8601DateFormatter.sentinelUtcString(fractionalSeconds: true)
        let monoTs = frame.timestamp
        let transform = frame.camera.transform
        let intrinsics = frame.camera.intrinsics
        let resolution = frame.camera.imageResolution
        let trackingStr = Self.encodeTrackingState(frame.camera.trackingState)
        let mappingStr = Self.encodeMappingStatus(frame.worldMappingStatus)
        let pixelBufferBox = SendablePixelBuffer(frame.capturedImage)
        let depthSnap = CapturePackageWriter.extractDepthSnapshot(
            from: frame,
            minValidNearRangeRatio: activeProfile.smartDepthMinValidRatio
        )
        let locPrior = latestLocationPrior

        // Optimistically reserve the next sequential frame ID so immediate annotations can link to it.
        let predictedFrameNum = capturedFrameCount + pendingFrameTasks + 1
        let predictedFrameId = String(format: "%04d", predictedFrameNum)
        pendingFrameTasks += 1
        lastAutoCaptureTransform = transform
        lastAutoCaptureTime = monoTs

        let weakBox = WeakSessionManagerBox(self)
        Task.detached(priority: .userInitiated) {
            do {
                let record = try await writer.writeFrame(
                    capturedAtUtc: capturedAtUtc,
                    monotonicTimestamp: monoTs,
                    transform: transform,
                    intrinsics: intrinsics,
                    imageResolution: resolution,
                    trackingState: trackingStr,
                    worldMappingStatus: mappingStr,
                    capturedImage: pixelBufferBox,
                    depthSnapshot: depthSnap,
                    locationPrior: locPrior
                )
                await MainActor.run {
                    guard let manager = weakBox.value else { return }
                    manager.pendingFrameTasks = max(0, manager.pendingFrameTasks - 1)
                    manager.capturedFrameCount += 1
                    manager.lastCapturedFrameId = record.frameId
                    if isNormalTracking {
                        manager.normalFrameCount += 1
                    } else {
                        manager.degradedFrameCount += 1
                    }
                }
            } catch {
                await MainActor.run {
                    guard let manager = weakBox.value else { return }
                    manager.pendingFrameTasks = max(0, manager.pendingFrameTasks - 1)
                }
                print("[SentinelCapture] Frame write error: \(error)")
            }
        }
        return predictedFrameId
    }

    /// Runs a one-shot local AprilTag `36h11` detection pass on the current `ARFrame`.
    public func scanForAprilTagsNow() {
        guard let frame = session.currentFrame, !isScanningAprilTag else { return }
        isScanningAprilTag = true
        let box = SendablePixelBuffer(frame.capturedImage)
        aprilTagQueue.async { [weak self] in
            let tags = AprilTag36h11Detector.detect(in: box)
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.detectedAprilTags = tags
                self.isScanningAprilTag = false
            }
        }
    }

    /// Drops a named ARAnchor at a normalized `ARFrame` image point (defaults to screen crosshair `(0.5, 0.5)`).
    @discardableResult
    public func dropLandmarkAnchor(
        name: String,
        controlPointId: String?,
        kind: String = "architectural_landmark",
        normalizedImagePoint: CGPoint = CGPoint(x: 0.5, y: 0.5)
    ) -> SessionAnchorRecord? {
        guard let frame = session.currentFrame, let writer = activeWriter else { return nil }
        guard let hitTransform = raycastTransform(from: frame, normalizedPoint: normalizedImagePoint) else {
            return nil
        }

        let anchor = ARAnchor(name: name, transform: hitTransform)
        session.add(anchor: anchor)
        let anchorId = anchor.identifier.uuidString
        droppedARAnchorsById[anchorId] = anchor

        let record = SessionAnchorRecord(
            anchorId: anchorId,
            name: name,
            controlPointId: controlPointId,
            anchorKind: kind,
            transform4x4: simdToRowMajor16(hitTransform)
        )
        droppedAnchors.append(record)

        if kind == "apriltag", let cpId = controlPointId, cpId.hasPrefix("cp_tag_"),
           let parsed = Int(cpId.replacingOccurrences(of: "cp_tag_", with: "")) {
            droppedAprilTagIds.insert(parsed)
        }

        let pos = SIMD3<Float>(hitTransform.columns.3.x, hitTransform.columns.3.y, hitTransform.columns.3.z)
        sceneMarkers.append(
            SceneOverlayMarker(
                id: anchorId,
                position: pos,
                kind: kind == "apriltag" ? .apriltag : .landmark,
                label: controlPointId ?? name
            )
        )

        Task {
            await writer.appendAnchor(record)
        }
        return record
    }

    /// Convenience wrapper for anchoring one of Sentinel's printed 150.0 mm AprilTag `36h11` cards (`IDs 00–09`).
    @discardableResult
    public func dropAprilTagAnchor(
        tagId: Int,
        normalizedImagePoint: CGPoint = CGPoint(x: 0.5, y: 0.5)
    ) -> SessionAnchorRecord? {
        dropLandmarkAnchor(
            name: SentinelCaptureVocabulary.aprilTagAnchorName(tagId),
            controlPointId: SentinelCaptureVocabulary.aprilTagControlPointId(tagId),
            kind: "apriltag",
            normalizedImagePoint: normalizedImagePoint
        )
    }

    /// Removes a previously dropped anchor (undo misplaced tap before finalization).
    public func removeAnchor(id: String) {
        if let arAnchor = droppedARAnchorsById.removeValue(forKey: id) {
            session.remove(anchor: arAnchor)
        }
        droppedAnchors.removeAll { $0.anchorId == id }
        sceneMarkers.removeAll { $0.id == id }
        // Recompute dropped AprilTag IDs set
        droppedAprilTagIds = Set(droppedAnchors.compactMap { rec -> Int? in
            guard rec.anchorKind == "apriltag", let cp = rec.controlPointId, cp.hasPrefix("cp_tag_") else { return nil }
            return Int(cp.replacingOccurrences(of: "cp_tag_", with: ""))
        })
        if let writer = activeWriter {
            Task { await writer.removeAnchor(id: id) }
        }
    }

    /// Two-tap physical raycast measurement in the ARKit session frame.
    public func tapMeasurementPoint(label: String) -> Double? {
        guard let frame = session.currentFrame, let writer = activeWriter else { return nil }
        guard let hitTransform = raycastTransform(from: frame, normalizedPoint: CGPoint(x: 0.5, y: 0.5)) else {
            return nil
        }
        let p = simd_float3(hitTransform.columns.3.x, hitTransform.columns.3.y, hitTransform.columns.3.z)

        guard let start = pendingMeasureStart else {
            pendingMeasureStart = p
            isAwaitingSecondMeasurePoint = true
            sceneMarkers.removeAll { $0.kind == .measurePending }
            sceneMarkers.append(
                SceneOverlayMarker(id: "measure_pending", position: p, kind: .measurePending, label: "A")
            )
            return nil
        }

        pendingMeasureStart = nil
        isAwaitingSecondMeasurePoint = false
        sceneMarkers.removeAll { $0.kind == .measurePending }

        let dist = Double(simd_distance(start, p))
        let measId = "meas_\(UUID().uuidString.prefix(8).lowercased())"
        let rec = MeasurementRecord(
            measurementId: measId,
            label: label,
            method: "arkit_raycast",
            pointASession: [Double(start.x), Double(start.y), Double(start.z)],
            pointBSession: [Double(p.x), Double(p.y), Double(p.z)],
            distanceM: dist,
            estimatedAccuracyMm: 15.0
        )
        measurements.append(rec)
        lastMeasurementM = dist
        measurementSegments.append(MeasurementOverlaySegment(id: measId, start: start, end: p, distanceM: dist))
        sceneMarkers.append(SceneOverlayMarker(id: "\(measId)_a", position: start, kind: .measurePoint, label: "A"))
        sceneMarkers.append(SceneOverlayMarker(id: "\(measId)_b", position: p, kind: .measurePoint, label: "B"))

        Task { await writer.appendMeasurement(rec) }
        return dist
    }

    public func cancelPendingMeasurement() {
        pendingMeasureStart = nil
        isAwaitingSecondMeasurePoint = false
        sceneMarkers.removeAll { $0.kind == .measurePending }
    }

    /// Records a manual ground-truth reference measurement (`laser_meter` or `steel_tape`).
    public func addManualMeasurement(
        label: String,
        method: String,
        distanceMeters: Double,
        estimatedAccuracyMm: Double?
    ) {
        guard let writer = activeWriter, distanceMeters >= 0 else { return }
        let rec = MeasurementRecord(
            measurementId: "meas_\(UUID().uuidString.prefix(8).lowercased())",
            label: label.trimmingCharacters(in: .whitespacesAndNewlines),
            method: method,
            pointASession: nil,
            pointBSession: nil,
            distanceM: distanceMeters,
            estimatedAccuracyMm: estimatedAccuracyMm
        )
        measurements.append(rec)
        lastMeasurementM = distanceMeters
        Task { await writer.appendMeasurement(rec) }
    }

    /// Drops an equipment or infrastructure annotation linked to the active frame and/or crosshair 3D raycast point.
    @discardableResult
    public func addAnnotation(
        label: String,
        layer: String,
        linkedElementId: String?,
        notes: String?,
        attachToFrame: Bool,
        captureFrameNow: Bool,
        raycastAtCrosshair: Bool
    ) -> AnnotationRecord? {
        guard let writer = activeWriter else { return nil }
        let trimmedLabel = label.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmedLabel.isEmpty else { return nil }

        var frameIdToLink: String? = attachToFrame ? lastCapturedFrameId : nil
        if captureFrameNow {
            if let freshId = captureSynchronizedPhoto(allowDegradedTracking: true) {
                frameIdToLink = freshId
            }
        }

        var posArray: [Double]? = nil
        var pos3D: SIMD3<Float>? = nil
        if raycastAtCrosshair, let frame = session.currentFrame,
           let hit = raycastTransform(from: frame, normalizedPoint: CGPoint(x: 0.5, y: 0.5)) {
            let p = SIMD3<Float>(hit.columns.3.x, hit.columns.3.y, hit.columns.3.z)
            pos3D = p
            posArray = [Double(p.x), Double(p.y), Double(p.z)]
        }

        let cleanElementId = linkedElementId?.trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanNotes = notes?.trimmingCharacters(in: .whitespacesAndNewlines)
        let annId = "ann_\(UUID().uuidString.prefix(8).lowercased())"

        let record = AnnotationRecord(
            annotationId: annId,
            frameId: frameIdToLink,
            layer: layer.isEmpty ? nil : layer,
            label: trimmedLabel,
            linkedElementId: (cleanElementId?.isEmpty == false) ? cleanElementId : nil,
            positionSession: posArray,
            notes: (cleanNotes?.isEmpty == false) ? cleanNotes : nil
        )
        annotations.append(record)

        if let p = pos3D {
            sceneMarkers.append(SceneOverlayMarker(id: annId, position: p, kind: .annotation, label: trimmedLabel))
        }

        Task { await writer.appendAnnotation(record) }
        return record
    }

    /// 1-tap Outdoor / Property waypoint pin: immediately captures a pose-synced photo + GPS + heading
    /// and records both an `AnnotationRecord` and a GeoJSON waypoint feature.
    @discardableResult
    public func dropOutdoorWaypoint(label: String, layer: String, notes: String? = nil) -> OutdoorWaypointRecord? {
        guard let writer = activeWriter else { return nil }
        let trimmed = label.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }

        let frameId = captureSynchronizedPhoto(allowDegradedTracking: true)
        let loc = latestLocationPrior
        let wpId = "wp_\(UUID().uuidString.prefix(8).lowercased())"
        let ts = ISO8601DateFormatter.sentinelUtcString(fractionalSeconds: true)

        let wp = OutdoorWaypointRecord(
            waypointId: wpId,
            timestampUtc: ts,
            label: trimmed,
            layer: layer,
            frameId: frameId,
            latitudeDeg: loc?.latitudeDeg,
            longitudeDeg: loc?.longitudeDeg,
            altitudeM: loc?.altitudeM,
            horizontalAccuracyM: loc?.horizontalAccuracyM,
            trueHeadingDeg: loc?.trueHeadingDeg,
            notes: notes?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == false ? notes : nil
        )
        outdoorWaypoints.append(wp)

        // Also record as a standard schema AnnotationRecord so downstream tools see it in annotations.json too.
        var posArray: [Double]? = nil
        if let frame = session.currentFrame {
            let t = frame.camera.transform.columns.3
            posArray = [Double(t.x), Double(t.y), Double(t.z)]
        }
        let ann = AnnotationRecord(
            annotationId: "ann_\(UUID().uuidString.prefix(8).lowercased())",
            frameId: frameId,
            layer: layer,
            label: trimmed,
            linkedElementId: nil,
            positionSession: posArray,
            notes: wp.notes ?? loc.map { String(format: "GPS %.6f, %.6f (±%.1f m)", $0.latitudeDeg, $0.longitudeDeg, $0.horizontalAccuracyM ?? 0) }
        )
        annotations.append(ann)
        autoWalkEventText = "Pinned '\(trimmed)'" + (frameId.map { " (frame \($0))" } ?? "")
        Task { await writer.appendAnnotation(ann) }
        return wp
    }

    /// Exports `ARMeshAnchor`s (`mesh/scene_mesh.obj` + `classifications.json`), saves `ARWorldMap`
    /// (`worldmap/session.arworldmap`), writes `session.json` / `anchors.json` / `measurements.json` / `annotations.json`,
    /// and finalizes `manifest.json` + `checksums.sha256`.
    public func finalizePackage() async throws -> FinalizedPackageSummary {
        guard let writer = activeWriter else {
            throw NSError(domain: "SentinelCapture", code: 10, userInfo: [NSLocalizedDescriptionKey: "No active capture session"])
        }
        guard !isFinalizing else {
            throw NSError(domain: "SentinelCapture", code: 11, userInfo: [NSLocalizedDescriptionKey: "Finalization already in progress"])
        }
        isFinalizing = true
        isAutoWalkActive = false
        stopSessionTimer()
        let elapsedSec = sessionElapsedSeconds
        defer { isFinalizing = false }

        let profile = activeProfile

        // 1. Snapshot all ARMeshAnchors (Indoor mode only; Outdoor skips indoor mesh to stay lean).
        let meshSnapshots: [MeshAnchorSnapshot]
        if !profile.isOutdoor {
            let meshAnchors = session.currentFrame?.anchors.compactMap { $0 as? ARMeshAnchor } ?? []
            meshSnapshots = SceneMeshExporter.snapshotMeshAnchors(meshAnchors)
        } else {
            meshSnapshots = []
        }

        // 2. Capture and archive the ARWorldMap (Indoor mode only).
        let worldMapData: Data?
        if !profile.isOutdoor {
            worldMapData = await fetchCurrentWorldMapData(timeoutSeconds: 4.0)
        } else {
            worldMapData = nil
        }

        // 3. Wait briefly if any in-flight frame encodes are still writing to disk.
        var waitCycles = 0
        while pendingFrameTasks > 0 && waitCycles < 60 {
            try? await Task.sleep(nanoseconds: 50_000_000)
            waitCycles += 1
        }

        let locPrior = latestLocationPrior
        let packageId = writer.packageId
        let framesCount = capturedFrameCount
        let anchorsCount = droppedAnchors.count
        let measurementsCount = measurements.count
        let annotationsCount = annotations.count
        let crumbsSnapshot = gpsBreadcrumbs
        let waypointsSnapshot = outdoorWaypoints
        let walkedM = walkedDistanceM
        let hasGpsTrack = !crumbsSnapshot.isEmpty || !waypointsSnapshot.isEmpty

        // 4. Write mesh, worldmap, outdoor GeoJSON track, standalone JSONs, manifest, and SHA-256 checksums.
        let packageURL = try await Task.detached(priority: .userInitiated) { () throws -> URL in
            await writer.setLatestLocationPrior(locPrior)
            if profile.isOutdoor || hasGpsTrack {
                await writer.setOutdoorTrack(
                    breadcrumbs: crumbsSnapshot,
                    waypoints: waypointsSnapshot,
                    walkedDistanceM: walkedM
                )
            }
            if !meshSnapshots.isEmpty {
                try await writer.writeSceneMesh(meshSnapshots)
            }
            if let mapData = worldMapData {
                try await writer.writeWorldMapData(mapData)
            }
            return try await writer.finalize()
        }.value

        // 5. Pause sensors cleanly after all buffers have been persisted.
        session.pause()
        locationManager.stopUpdatingLocation()
        locationManager.stopUpdatingHeading()
        isSessionActive = false
        activeWriter = nil
        activeConfig = nil

        return FinalizedPackageSummary(
            packageURL: packageURL,
            packageId: packageId,
            profile: profile,
            frameCount: framesCount,
            anchorCount: anchorsCount,
            measurementCount: measurementsCount,
            annotationCount: annotationsCount,
            hasWorldMap: worldMapData != nil,
            hasMesh: !meshSnapshots.isEmpty,
            hasGpsTrack: hasGpsTrack,
            walkedDistanceM: walkedM,
            durationSeconds: elapsedSec
        )
    }

    private func fetchCurrentWorldMapData(timeoutSeconds: Double) async -> Data? {
        await withCheckedContinuation { continuation in
            let gate = ContinuationOnceGate()
            session.getCurrentWorldMap { worldMap, _ in
                let archived: Data?
                if let map = worldMap {
                    archived = try? NSKeyedArchiver.archivedData(withRootObject: map, requiringSecureCoding: true)
                } else {
                    archived = nil
                }
                if gate.claim() {
                    continuation.resume(returning: archived)
                }
            }
            DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + timeoutSeconds) {
                if gate.claim() {
                    continuation.resume(returning: nil)
                }
            }
        }
    }

    private func raycastTransform(from frame: ARFrame, normalizedPoint: CGPoint) -> simd_float4x4? {
        // Prefer existing plane geometry / mesh hit first, then fall back to estimated plane.
        let preciseQuery = frame.raycastQuery(from: normalizedPoint, allowing: .existingPlaneGeometry, alignment: .any)
        if let hit = session.raycast(preciseQuery).first {
            return hit.worldTransform
        }
        let estimatedQuery = frame.raycastQuery(from: normalizedPoint, allowing: .estimatedPlane, alignment: .any)
        return session.raycast(estimatedQuery).first?.worldTransform
    }

    private func rebuildLocationPrior() {
        guard let loc = latestRawLocation else { return }
        let headingDeg = (latestRawHeading?.headingAccuracy ?? -1) >= 0 ? latestRawHeading?.trueHeading : nil
        let headingAcc = (latestRawHeading?.headingAccuracy ?? -1) >= 0 ? latestRawHeading?.headingAccuracy : nil
        latestLocationPrior = LocationPriorRecord(
            latitudeDeg: loc.latitude,
            longitudeDeg: loc.longitude,
            altitudeM: loc.verticalAccuracy >= 0 ? loc.altitude : nil,
            horizontalAccuracyM: loc.horizontalAccuracy >= 0 ? loc.horizontalAccuracy : nil,
            verticalAccuracyM: loc.verticalAccuracy >= 0 ? loc.verticalAccuracy : nil,
            trueHeadingDeg: headingDeg,
            headingAccuracyDeg: headingAcc
        )

        // Record filtered 1 Hz GPS breadcrumbs + walked distance during Outdoor sessions.
        guard isSessionActive, activeProfile.isOutdoor, loc.horizontalAccuracy >= 0, loc.horizontalAccuracy <= 25.0 else {
            return
        }
        let now = Date()
        guard now.timeIntervalSince(lastBreadcrumbWallTime) >= 1.0 else { return }

        if let prev = lastRecordedGpsLatLon {
            let prevLoc = CLLocation(latitude: prev.lat, longitude: prev.lon)
            let curLoc = CLLocation(latitude: loc.latitude, longitude: loc.longitude)
            let delta = curLoc.distance(from: prevLoc)
            // Ignore stationary GPS jitter (<1.8 m) or wild single-sample jumps (>60 m).
            guard delta >= 1.8 && delta <= 60.0 else { return }
            walkedDistanceM += delta
        }

        lastRecordedGpsLatLon = (loc.latitude, loc.longitude)
        lastBreadcrumbWallTime = now
        gpsBreadcrumbs.append(
            GpsBreadcrumbPoint(
                timestampUtc: ISO8601DateFormatter.sentinelUtcString(fractionalSeconds: true),
                latitudeDeg: loc.latitude,
                longitudeDeg: loc.longitude,
                altitudeM: loc.verticalAccuracy >= 0 ? loc.altitude : nil,
                horizontalAccuracyM: loc.horizontalAccuracy,
                verticalAccuracyM: loc.verticalAccuracy >= 0 ? loc.verticalAccuracy : nil,
                trueHeadingDeg: headingDeg
            )
        )
        gpsBreadcrumbCount = gpsBreadcrumbs.count
        radarBreadcrumbs = gpsBreadcrumbs
    }

    nonisolated private static func encodeTrackingState(_ state: ARCamera.TrackingState) -> String {
        switch state {
        case .normal: return "normal"
        case .notAvailable: return "not_available"
        case .limited(.initializing): return "limited_initializing"
        case .limited(.relocalizing): return "limited_relocalizing"
        case .limited(.excessiveMotion): return "limited_excessive_motion"
        case .limited(.insufficientFeatures): return "limited_insufficient_features"
        @unknown default: return "not_available"
        }
    }

    nonisolated private static func encodeMappingStatus(_ status: ARFrame.WorldMappingStatus) -> String {
        switch status {
        case .notAvailable: return "not_available"
        case .limited: return "limited"
        case .extending: return "extending"
        case .mapped: return "mapped"
        @unknown default: return "not_available"
        }
    }
}

private struct RawLocationSnapshot: Sendable {
    let latitude: Double
    let longitude: Double
    let altitude: Double
    let horizontalAccuracy: Double
    let verticalAccuracy: Double
}

private struct RawHeadingSnapshot: Sendable {
    let trueHeading: Double
    let headingAccuracy: Double
}

private final class WeakSessionManagerBox: @unchecked Sendable {
    weak var value: CaptureSessionManager?
    init(_ value: CaptureSessionManager) {
        self.value = value
    }
}

private final class ContinuationOnceGate: @unchecked Sendable {
    private let lock = NSLock()
    private var claimed = false

    func claim() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        if claimed { return false }
        claimed = true
        return true
    }
}

extension CaptureSessionManager: ARSessionDelegate {
    nonisolated public func session(_ session: ARSession, didUpdate frame: ARFrame) {
        let sessionId = ObjectIdentifier(session)
        let track = Self.encodeTrackingState(frame.camera.trackingState)
        let map = Self.encodeMappingStatus(frame.worldMappingStatus)
        let meshCount = frame.anchors.reduce(0) { $0 + ($1 is ARMeshAnchor ? 1 : 0) }
        let ts = frame.timestamp
        let camTransform = frame.camera.transform
        let pixelBox = SendablePixelBuffer(frame.capturedImage)

        // Gravity-aligned camera optical forward ray (-Z) and sensor axes in ARKit world space (+Y = up).
        let fwdRaw = SIMD3<Float>(-camTransform.columns.2.x, -camTransform.columns.2.y, -camTransform.columns.2.z)
        let fwdLen = simd_length(fwdRaw)
        let rawPitchDeg: Double = fwdLen > 1e-4
            ? Double(asin(max(-1.0, min(1.0, fwdRaw.y / fwdLen)))) * (180.0 / .pi)
            : 0.0
        let col0Y = Double(camTransform.columns.0.y)
        let col1Y = Double(camTransform.columns.1.y)

        Task { @MainActor [weak self] in
            guard let self, ObjectIdentifier(self.session) == sessionId else { return }
            if !self.cameraFeedReady {
                self.cameraFeedReady = true
                self.cameraErrorMessage = nil
                self.cameraRetryAttempt = 0
                self.cameraWatchdogTask?.cancel()
                self.cameraRetryTask?.cancel()
            }
            if (ts - self.lastAttitudePublishTime) >= (1.0 / 30.0) {
                self.lastAttitudePublishTime = ts
                // Compute screen-relative horizon roll for current interface orientation.
                let orient = UIDevice.current.orientation
                let rawRollRad: Double
                switch orient {
                case .landscapeLeft:
                    rawRollRad = atan2(col0Y, col1Y)
                case .landscapeRight:
                    rawRollRad = atan2(-col0Y, -col1Y)
                default:
                    // Portrait: +columns.1 is screen right, -columns.0 is screen up.
                    rawRollRad = atan2(col1Y, -col0Y)
                }
                let rawRollDeg = rawRollRad * (180.0 / .pi)
                let alpha = 0.28
                self.cameraPitchDeg = self.cameraPitchDeg + alpha * (rawPitchDeg - self.cameraPitchDeg)
                self.cameraRollDeg = self.cameraRollDeg + alpha * (rawRollDeg - self.cameraRollDeg)
            }
            self.trackingStateLabel = track
            self.worldMappingLabel = map
            self.meshAnchorCount = meshCount
            if self.relocalizedWorldMapId != nil && track == "normal" && (map == "mapped" || map == "extending") {
                self.isRelocalized = true
            }

            // Motion-blur / speed guard: detect rapid turns (>52°/s) or fast swings (>2.4 m/s)
            // so Auto-Walk holds shutter briefly until the frame is razor sharp.
            if let prevM = self.lastMotionSampleTransform {
                let dtM = ts - self.lastMotionSampleTime
                if dtM >= 0.08 {
                    let p0 = SIMD3<Float>(prevM.columns.3.x, prevM.columns.3.y, prevM.columns.3.z)
                    let p1 = SIMD3<Float>(camTransform.columns.3.x, camTransform.columns.3.y, camTransform.columns.3.z)
                    let speedMps = Double(simd_distance(p0, p1)) / dtM

                    let f0 = simd_normalize(SIMD3<Float>(-prevM.columns.2.x, -prevM.columns.2.y, -prevM.columns.2.z))
                    let f1 = simd_normalize(SIMD3<Float>(-camTransform.columns.2.x, -camTransform.columns.2.y, -camTransform.columns.2.z))
                    let angDegPerSec = Double(acos(min(max(simd_dot(f0, f1), -1.0), 1.0))) * (180.0 / .pi) / dtM

                    self.lastMotionSampleTransform = camTransform
                    self.lastMotionSampleTime = ts
                    if angDegPerSec > 52.0 || speedMps > 2.4 {
                        self.blurGuardUntilTime = ts + 0.35
                    }
                    let tooFast = ts < self.blurGuardUntilTime
                    if self.isMotionTooFast != tooFast {
                        self.isMotionTooFast = tooFast
                    }
                }
            } else {
                self.lastMotionSampleTransform = camTransform
                self.lastMotionSampleTime = ts
            }

            // Hands-free Auto-Walk smart keyframing tuned to the active Indoor / Outdoor profile.
            let minInterval = self.activeProfile.autoWalkMinIntervalS
            let minTrans = self.activeProfile.autoWalkMinTranslationM
            let minRot = self.activeProfile.autoWalkMinRotationRad
            if self.isAutoWalkActive,
               self.isSessionActive,
               !self.isFinalizing,
               !self.isMotionTooFast,
               track == "normal",
               self.pendingFrameTasks < 2,
               (ts - self.lastAutoCaptureTime) >= minInterval {
                let shouldCapture: Bool
                if let prev = self.lastAutoCaptureTransform {
                    let pCur = SIMD3<Float>(camTransform.columns.3.x, camTransform.columns.3.y, camTransform.columns.3.z)
                    let pPrev = SIMD3<Float>(prev.columns.3.x, prev.columns.3.y, prev.columns.3.z)
                    let dist = simd_distance(pCur, pPrev)

                    let fwdCur = simd_normalize(SIMD3<Float>(-camTransform.columns.2.x, -camTransform.columns.2.y, -camTransform.columns.2.z))
                    let fwdPrev = simd_normalize(SIMD3<Float>(-prev.columns.2.x, -prev.columns.2.y, -prev.columns.2.z))
                    let dotVal = min(max(simd_dot(fwdCur, fwdPrev), -1.0), 1.0)
                    let angleRad = acos(dotVal)

                    shouldCapture = (dist >= minTrans) || (angleRad >= minRot)
                } else {
                    shouldCapture = true
                }

                if shouldCapture {
                    if let fid = self.captureSynchronizedPhoto() {
                        self.autoWalkEventText = "Auto-captured frame \(fid)"
                    }
                }
            }

            // Throttled ~1.5 Hz local AprilTag 36h11 detection on background queue (zero VIO frame drops).
            if self.autoAprilTagDetectionEnabled,
               !self.autoTagScanInFlight,
               (ts - self.lastAutoTagScanTime) >= 0.65 {
                self.lastAutoTagScanTime = ts
                self.autoTagScanInFlight = true
                self.aprilTagQueue.async { [weak self] in
                    let tags = AprilTag36h11Detector.detect(in: pixelBox)
                    Task { @MainActor [weak self] in
                        guard let self else { return }
                        self.detectedAprilTags = tags
                        self.autoTagScanInFlight = false

                        // In Auto-Walk mode, automatically anchor clean new AprilTag detections hands-free.
                        if self.isAutoWalkActive {
                            for tag in tags where tag.hammingDistance <= 1 && !self.droppedAprilTagIds.contains(tag.tagId) {
                                if let rec = self.dropAprilTagAnchor(
                                    tagId: tag.tagId,
                                    normalizedImagePoint: tag.normalizedImageCenter
                                ) {
                                    self.autoWalkEventText = "Auto-anchored \(rec.controlPointId ?? rec.name)!"
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    nonisolated public func session(_ session: ARSession, didFailWithError error: Error) {
        let sessionId = ObjectIdentifier(session)
        let message = error.localizedDescription
        Task { @MainActor [weak self] in
            guard let self, ObjectIdentifier(self.session) == sessionId else { return }
            self.cameraFeedReady = false
            self.recoverCameraSession(reason: "ARKit error: \(message)")
        }
    }

    nonisolated public func sessionWasInterrupted(_ session: ARSession) {
        let sessionId = ObjectIdentifier(session)
        Task { @MainActor [weak self] in
            guard let self, ObjectIdentifier(self.session) == sessionId else { return }
            self.cameraFeedReady = false
            self.cameraErrorMessage = "Camera interrupted — resuming…"
        }
    }

    nonisolated public func sessionInterruptionEnded(_ session: ARSession) {
        let sessionId = ObjectIdentifier(session)
        Task { @MainActor [weak self] in
            guard let self, ObjectIdentifier(self.session) == sessionId else { return }
            self.cameraErrorMessage = nil
            self.cameraRetryAttempt = 0
            if self.isSessionActive {
                self.resumeCameraSessionIfActive()
            } else if self.isPreviewDesired {
                self.startOutdoorPreviewOnly()
            }
        }
    }
}

extension CaptureSessionManager: CLLocationManagerDelegate {
    nonisolated public func locationManager(_ manager: CLLocationManager, didUpdateLocations locations: [CLLocation]) {
        guard let latest = locations.last else { return }
        let snap = RawLocationSnapshot(
            latitude: latest.coordinate.latitude,
            longitude: latest.coordinate.longitude,
            altitude: latest.altitude,
            horizontalAccuracy: latest.horizontalAccuracy,
            verticalAccuracy: latest.verticalAccuracy
        )
        Task { @MainActor [weak self] in
            self?.latestRawLocation = snap
            self?.rebuildLocationPrior()
        }
    }

    nonisolated public func locationManager(_ manager: CLLocationManager, didUpdateHeading newHeading: CLHeading) {
        let snap = RawHeadingSnapshot(
            trueHeading: newHeading.trueHeading,
            headingAccuracy: newHeading.headingAccuracy
        )
        Task { @MainActor [weak self] in
            self?.latestRawHeading = snap
            self?.rebuildLocationPrior()
        }
    }
}
