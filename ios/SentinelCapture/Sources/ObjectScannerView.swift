import ARKit
import CryptoKit
import Foundation
import RealityKit
import SwiftUI
import UIKit

// MARK: - Object Scan Category Presets

public struct ObjectScanPreset: Identifiable, Hashable, Sendable {
    public var id: String { equipmentClass }
    public let label: String
    public let equipmentClass: String
    public let domain: String
    public let icon: String

    public static let all: [ObjectScanPreset] = [
        ObjectScanPreset(label: "Seasonal", equipmentClass: "seasonal_decor", domain: "seasonal", icon: "sparkles"),
        ObjectScanPreset(label: "Light", equipmentClass: "light_fixture", domain: "electrical", icon: "lightbulb.fill"),
        ObjectScanPreset(label: "Holiday Lights", equipmentClass: "seasonal_light", domain: "seasonal", icon: "wand.and.stars"),
        ObjectScanPreset(label: "Appliance", equipmentClass: "refrigerator", domain: "appliance", icon: "washer.fill"),
        ObjectScanPreset(label: "HVAC", equipmentClass: "hvac_condenser", domain: "hvac", icon: "fanblades.fill"),
        ObjectScanPreset(label: "Security", equipmentClass: "security_camera", domain: "security", icon: "video.fill"),
        ObjectScanPreset(label: "Network", equipmentClass: "network_rack", domain: "networking", icon: "wifi"),
        ObjectScanPreset(label: "Plumbing", equipmentClass: "water_heater", domain: "plumbing", icon: "drop.fill"),
    ]
}

public enum ObjectSeasonTag: String, CaseIterable, Identifiable, Sendable {
    case none = ""
    case winter = "winter_holiday"
    case autumn = "autumn"

    public var id: String { rawValue }
    public var label: String {
        switch self {
        case .none: return "Year-Round"
        case .winter: return "Winter Holiday"
        case .autumn: return "Autumn"
        }
    }
}

public struct ObjectScanMetadataFile: Codable, Sendable {
    public let name: String
    public let equipmentClass: String
    public let domain: String
    public let season: String?
    public let scaleSource: String
    public let scaleFactor: Double
    public let apriltagId: Int?
    public let shotsCaptured: Int

    enum CodingKeys: String, CodingKey {
        case name
        case equipmentClass = "equipment_class"
        case domain, season
        case scaleSource = "scale_source"
        case scaleFactor = "scale_factor"
        case apriltagId = "apriltag_id"
        case shotsCaptured = "shots_captured"
    }
}

public struct FinalizedObjectScan: Identifiable, Sendable {
    public let id: String
    public let name: String
    public let packageURL: URL
    public let modelSizeBytes: Int64
    public let previewImageURL: URL?
    public let scaleSource: String
    public let shotsCaptured: Int
}

// MARK: - Object Scanner Controller (Apple RealityKit ObjectCaptureSession + PhotogrammetrySession)

@MainActor
public final class ObjectScannerController: ObservableObject {
    #if !targetEnvironment(simulator)
    @Published public private(set) var session: ObjectCaptureSession?
    #endif
    @Published public private(set) var phase: String = "ready" // ready, detecting, capturing, reconstructing, finished, error
    @Published public private(set) var statusMessage: String = "Point iPhone at your object, then tap Lock Box"
    @Published public private(set) var shotsTaken: Int = 0
    @Published public private(set) var reconProgress: Double = 0.0
    @Published public private(set) var finalizedScan: FinalizedObjectScan?
    @Published public private(set) var errorMessage: String?

    // Optional AprilTag 150mm calibration state
    @Published public var useAprilTagScale: Bool = false
    @Published public var detectedAprilTagId: Int? = nil
    @Published public var calibratedScaleFactor: Double = 1.0
    @Published public var manualHeightInches: String = ""

    private var imagesDir: URL?
    private var checkpointDir: URL?
    private var stateMonitorTask: Task<Void, Never>?
    private var reconTask: Task<Void, Never>?

    public init() {}

    public var isSupported: Bool {
        #if !targetEnvironment(simulator)
        return ObjectCaptureSession.isSupported
        #else
        return false
        #endif
    }

    public func startFreshSession() {
        stopSession()
        errorMessage = nil
        finalizedScan = nil
        reconProgress = 0.0
        shotsTaken = 0

        #if !targetEnvironment(simulator)
        guard ObjectCaptureSession.isSupported else {
            phase = "error"
            errorMessage = "Object Capture requires iPhone Pro with LiDAR."
            return
        }

        let workRoot = FileManager.default.temporaryDirectory
            .appendingPathComponent("sentinel_obj_\(UUID().uuidString.prefix(8))", isDirectory: true)
        let imgs = workRoot.appendingPathComponent("Images", isDirectory: true)
        let ckpt = workRoot.appendingPathComponent("Checkpoints", isDirectory: true)
        do {
            try FileManager.default.createDirectory(at: imgs, withIntermediateDirectories: true)
            try FileManager.default.createDirectory(at: ckpt, withIntermediateDirectories: true)
        } catch {
            phase = "error"
            errorMessage = "Storage setup failed: \(error.localizedDescription)"
            return
        }
        self.imagesDir = imgs
        self.checkpointDir = ckpt

        let newSession = ObjectCaptureSession()
        var cfg = ObjectCaptureSession.Configuration()
        cfg.checkpointDirectory = ckpt
        cfg.isOverCaptureEnabled = true
        newSession.start(imagesDirectory: imgs, configuration: cfg)
        self.session = newSession
        self.phase = "ready"
        self.statusMessage = "Frame the object with LiDAR & tap Lock Object Box"

        stateMonitorTask = Task { @MainActor [weak self, weak newSession] in
            guard let self, let newSession else { return }
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 250_000_000)
                if Task.isCancelled { break }
                self.shotsTaken = newSession.numberOfShotsTaken
                switch newSession.state {
                case .initializing:
                    self.statusMessage = "Initializing LiDAR object tracker…"
                case .ready:
                    if self.phase != "reconstructing" && self.phase != "finished" {
                        self.phase = "ready"
                        self.statusMessage = "Point at the object & tap Lock Object Box"
                    }
                case .detecting:
                    self.phase = "detecting"
                    self.statusMessage = "Adjust bounding box around object, then Start 360°"
                case .capturing:
                    self.phase = "capturing"
                    self.statusMessage = "Walk slowly 360° around object (\(newSession.numberOfShotsTaken) shots)"
                case .finishing:
                    self.statusMessage = "Finalizing LiDAR depth frames…"
                case .completed:
                    return
                case .failed(let err):
                    self.phase = "error"
                    self.errorMessage = "Capture failed: \(err.localizedDescription)"
                    return
                @unknown default:
                    break
                }
            }
        }
        #else
        phase = "error"
        errorMessage = "Object Capture requires physical iPhone Pro hardware."
        #endif
    }

    public func lockBoundingBox() {
        #if !targetEnvironment(simulator)
        guard let session else { return }
        if session.startDetecting() {
            phase = "detecting"
            statusMessage = "Drag corners to fit object tightly, then tap Start 360°"
        } else {
            statusMessage = "Move slightly closer or onto a textured surface & try again"
        }
        #endif
    }

    public func beginOrbitCapture() {
        #if !targetEnvironment(simulator)
        guard let session else { return }
        session.startCapturing()
        phase = "capturing"
        statusMessage = "Walk slowly around the object (keep it centered)"
        #endif
    }

    public func finishAndReconstruct(
        objectName: String,
        preset: ObjectScanPreset,
        season: ObjectSeasonTag,
        packageStore: PackageStore
    ) {
        #if !targetEnvironment(simulator)
        guard let session, let imgsDir = imagesDir else { return }
        let capturedShots = max(session.numberOfShotsTaken, shotsTaken)
        session.finish()
        stateMonitorTask?.cancel()
        stateMonitorTask = nil
        self.session = nil
        phase = "reconstructing"
        reconProgress = 0.05
        statusMessage = "Reconstructing true-scale textured 3D mesh on-device…"

        let cleanName = objectName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            ? preset.label
            : objectName.trimmingCharacters(in: .whitespacesAndNewlines)
        let docsDir = packageStore.documentsDirectory
        let ckptDir = checkpointDir
        let aprilId = useAprilTagScale ? detectedAprilTagId : nil
        let scaleFact = calibratedScaleFactor
        let scaleSrc = (aprilId != nil) ? "apriltag_150mm" : "arkit_lidar_metric"
        let deviceMeta = DeviceMetadata.current()

        reconTask = Task.detached(priority: .userInitiated) { [weak self] in
            do {
                let tsFormatter = DateFormatter()
                tsFormatter.locale = Locale(identifier: "en_US_POSIX")
                tsFormatter.timeZone = TimeZone(secondsFromGMT: 0)
                tsFormatter.dateFormat = "yyyyMMdd'T'HHmmss'Z'"
                let tsCompact = tsFormatter.string(from: Date())
                let isoNow = ISO8601DateFormatter().string(from: Date())

                let slug = cleanName
                    .lowercased()
                    .map { $0.isLetter || $0.isNumber ? $0 : "-" }
                    .reduce(into: "") { acc, ch in
                        if ch == "-" && acc.last == "-" { return }
                        acc.append(ch)
                    }
                    .trimmingCharacters(in: CharacterSet(charactersIn: "-"))
                let safeSlug = slug.isEmpty ? "object" : String(slug.prefix(24))
                let shortId = String(UUID().uuidString.prefix(8)).lowercased()
                let packageId = "\(tsCompact)_obj_\(safeSlug)_\(shortId)"

                let pkgDir = docsDir.appendingPathComponent("\(packageId).scpkg", isDirectory: true)
                let objDir = pkgDir.appendingPathComponent("object", isDirectory: true)
                try FileManager.default.createDirectory(at: objDir, withIntermediateDirectories: true)

                let usdzURL = objDir.appendingPathComponent("model.usdz")

                // 1. Run Apple on-device PhotogrammetrySession (true metric USDZ!)
                var pCfg = PhotogrammetrySession.Configuration()
                if let ckptDir {
                    pCfg.checkpointDirectory = ckptDir
                }
                pCfg.isObjectMaskingEnabled = true

                let photoSession = try PhotogrammetrySession(input: imgsDir, configuration: pCfg)
                try photoSession.process(requests: [
                    .modelFile(url: usdzURL, detail: .reduced)
                ])

                for try await output in photoSession.outputs {
                    switch output {
                    case .requestProgress(_, fractionComplete: let frac):
                        await MainActor.run { [weak self] in
                            self?.reconProgress = max(0.05, min(0.95, frac))
                            self?.statusMessage = String(format: "Building 3D mesh on iPhone… %.0f%%", frac * 100.0)
                        }
                    case .requestError(_, let err):
                        throw err
                    case .processingComplete:
                        break
                    default:
                        break
                    }
                }

                // 2. Extract a crisp JPEG preview thumbnail from the captured photos
                var previewURL: URL? = nil
                if let files = try? FileManager.default.contentsOfDirectory(
                    at: imgsDir,
                    includingPropertiesForKeys: nil
                ) {
                    let photoFiles = files
                        .filter { ["heic", "jpg", "jpeg", "png"].contains($0.pathExtension.lowercased()) }
                        .sorted { $0.lastPathComponent < $1.lastPathComponent }
                    let midPhoto = photoFiles.isEmpty ? nil : photoFiles[photoFiles.count / 2]
                    if let src = midPhoto,
                       let uiImg = UIImage(contentsOfFile: src.path),
                       let jpg = Self.downscaledJPEG(image: uiImg, maxDim: 640)
                    {
                        let dst = objDir.appendingPathComponent("preview.jpg")
                        try? jpg.write(to: dst)
                        previewURL = dst
                    }
                }

                // 3. Write object_meta.json, manifest.json & checksums.sha256
                let metaObj = ObjectScanMetadataFile(
                    name: cleanName,
                    equipmentClass: preset.equipmentClass,
                    domain: preset.domain,
                    season: season == .none ? nil : season.rawValue,
                    scaleSource: scaleSrc,
                    scaleFactor: scaleFact,
                    apriltagId: aprilId,
                    shotsCaptured: capturedShots
                )
                let encoder = JSONEncoder()
                encoder.outputFormatting = [.prettyPrinted, .sortedKeys]

                let metaURL = objDir.appendingPathComponent("object_meta.json")
                try encoder.encode(metaObj).write(to: metaURL)

                var relPaths = ["object/model.usdz", "object/object_meta.json"]
                if previewURL != nil {
                    relPaths.append("object/preview.jpg")
                }

                var artifacts: [ArtifactChecksumRecord] = []
                var checksumLines: [String] = []
                for rel in relPaths {
                    let fURL = pkgDir.appendingPathComponent(rel)
                    let data = try Data(contentsOf: fURL)
                    let sha = SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
                    artifacts.append(ArtifactChecksumRecord(relativePath: rel, sha256: sha, sizeBytes: data.count))
                    checksumLines.append("\(sha)  \(rel)")
                }

                let manifest = CapturePackageManifest(
                    schemaVersion: "1.0.0",
                    packageId: packageId,
                    captureSessionId: "obj_\(shortId)",
                    captureMode: "object_capture",
                    createdAtUtc: isoNow,
                    zoneHint: "asset_library",
                    spaceHint: cleanName,
                    relocalizedFromWorldmapId: nil,
                    device: deviceMeta,
                    frames: [],
                    anchors: [],
                    measurements: [],
                    annotations: [],
                    artifacts: artifacts
                )
                try encoder.encode(manifest).write(to: pkgDir.appendingPathComponent("manifest.json"))
                try checksumLines.joined(separator: "\n").data(using: .utf8)?
                    .write(to: pkgDir.appendingPathComponent("checksums.sha256"))

                let modelBytes = (try? FileManager.default.attributesOfItem(atPath: usdzURL.path)[.size] as? Int64) ?? 0
                let summary = FinalizedObjectScan(
                    id: packageId,
                    name: cleanName,
                    packageURL: pkgDir,
                    modelSizeBytes: modelBytes,
                    previewImageURL: previewURL,
                    scaleSource: scaleSrc,
                    shotsCaptured: capturedShots
                )

                await MainActor.run { [weak self] in
                    self?.reconProgress = 1.0
                    self?.phase = "finished"
                    self?.statusMessage = "3D mesh ready! Upload to add to Sentinel Asset Library."
                    self?.finalizedScan = summary
                    packageStore.refresh()
                }
            } catch {
                await MainActor.run { [weak self] in
                    self?.phase = "error"
                    self?.errorMessage = "3D reconstruction error: \(error.localizedDescription)"
                }
            }
        }
        #endif
    }

    public func stopSession() {
        stateMonitorTask?.cancel()
        stateMonitorTask = nil
        reconTask?.cancel()
        reconTask = nil
        #if !targetEnvironment(simulator)
        session?.cancel()
        session = nil
        #endif
    }

    private nonisolated static func downscaledJPEG(image: UIImage, maxDim: CGFloat) -> Data? {
        let sz = image.size
        let longest = max(sz.width, sz.height)
        let scale = longest > maxDim ? (maxDim / longest) : 1.0
        let target = CGSize(width: sz.width * scale, height: sz.height * scale)
        let renderer = UIGraphicsImageRenderer(size: target)
        let resized = renderer.image { _ in
            image.draw(in: CGRect(origin: .zero, size: target))
        }
        return resized.jpegData(compressionQuality: 0.82)
    }
}

// MARK: - Object Scanner SwiftUI View

public struct ObjectScannerView: View {
    @ObservedObject var packageStore: PackageStore
    @ObservedObject var uploader: LanUploader
    var onSelectMode: (SentinelCaptureMode) -> Void

    @StateObject private var controller = ObjectScannerController()
    @AppStorage("sentinelStudioBaseURL") private var studioURLString: String = "http://sentinel-studio.local:8765"

    @State private var objectName: String = ""
    @State private var selectedPreset: ObjectScanPreset = ObjectScanPreset.all[0]
    @State private var selectedSeason: ObjectSeasonTag = .none
    @State private var showSetupSheet: Bool = false
    @State private var showSessionsSheet: Bool = false
    @State private var showSettingsSheet: Bool = false
    @State private var startDelayTask: Task<Void, Never>? = nil
    @State private var uploadSuccessMessage: String? = nil
    @State private var uploadErrorMessage: String? = nil

    public init(
        packageStore: PackageStore,
        uploader: LanUploader,
        onSelectMode: @escaping (SentinelCaptureMode) -> Void
    ) {
        self.packageStore = packageStore
        self.uploader = uploader
        self.onSelectMode = onSelectMode
    }

    public var body: some View {
        ZStack {
            SentinelTheme.bgPrimary.ignoresSafeArea()

            // Live Apple ObjectCaptureView (LiDAR 3D Bounding Box + Orbit Guide!)
            #if !targetEnvironment(simulator)
            if let session = controller.session {
                ObjectCaptureView(session: session)
                    .ignoresSafeArea()
            }
            #endif

            // Subtle bottom-only readability scrim (zero clutter up top!)
            VStack(spacing: 0) {
                Spacer()
                LinearGradient(
                    colors: [Color.clear, Color.black.opacity(0.72)],
                    startPoint: .top,
                    endPoint: .bottom
                )
                .frame(height: 195)
            }
            .ignoresSafeArea()
            .allowsHitTesting(false)

            VStack(spacing: 10) {
                Spacer()

                if controller.phase == "reconstructing" {
                    reconstructingCard
                } else if let done = controller.finalizedScan {
                    completedUploadCard(done)
                } else if let err = controller.errorMessage {
                    errorCard(err)
                } else {
                    bottomCaptureControls
                }

                if controller.phase == "ready" || controller.phase == "error" || controller.finalizedScan != nil {
                    SentinelThumbDeck(
                        activeMode: .object,
                        packageCount: packageStore.packages.count,
                        onSelectMode: { next in
                            startDelayTask?.cancel()
                            controller.stopSession()
                            onSelectMode(next)
                        },
                        onOpenScans: {
                            packageStore.refresh()
                            showSessionsSheet = true
                        },
                        onOpenSettings: {
                            showSettingsSheet = true
                        }
                    )
                }
            }
            .padding(.horizontal, 16)
            .padding(.top, 8)
            .padding(.bottom, 12)
        }
        .onAppear {
            uploader.startDiscovery()
            startDelayTask?.cancel()
            startDelayTask = Task { @MainActor in
                try? await Task.sleep(nanoseconds: 150_000_000)
                guard !Task.isCancelled else { return }
                controller.startFreshSession()
            }
        }
        .onDisappear {
            startDelayTask?.cancel()
            controller.stopSession()
        }
        .sheet(isPresented: $showSetupSheet) {
            objectSetupSheet
                .presentationBackground(SentinelTheme.bgPrimary)
        }
        .sheet(isPresented: $showSettingsSheet, onDismiss: {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) {
                if controller.phase == "ready" {
                    controller.startFreshSession()
                }
            }
        }) {
            SentinelSettingsView(
                packageStore: packageStore,
                onPrepareForCameraModal: {
                    controller.stopSession()
                }
            )
            .presentationBackground(SentinelTheme.bgPrimary)
        }
        .sheet(isPresented: $showSessionsSheet) {
            SessionsBrowserView(
                packageStore: packageStore,
                uploader: uploader,
                onRelocalizeFromWorldMap: { _ in
                    showSessionsSheet = false
                }
            )
            .presentationBackground(SentinelTheme.bgPrimary)
        }
    }

    private var bottomCaptureControls: some View {
        VStack(spacing: 10) {
            Text(controller.statusMessage)
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(SentinelTheme.fgBright)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 12)
                .padding(.vertical, 6)
                .sentinelHudPill()

            HStack(spacing: 10) {
                if controller.phase == "ready" {
                    Button {
                        showSetupSheet = true
                    } label: {
                        HStack(spacing: 8) {
                            Image(systemName: selectedPreset.icon)
                                .font(.system(size: 13))
                                .foregroundStyle(SentinelTheme.accent)
                            VStack(alignment: .leading, spacing: 1) {
                                Text(objectName.isEmpty ? selectedPreset.label : objectName)
                                    .font(.system(size: 13, weight: .semibold))
                                    .foregroundStyle(SentinelTheme.fgBright)
                                    .lineLimit(1)
                                Text(controller.useAprilTagScale ? "AprilTag 150mm" : "LiDAR Metric")
                                    .font(.system(size: 10, weight: .medium))
                                    .foregroundStyle(SentinelTheme.fgMuted)
                            }
                            Spacer(minLength: 4)
                            Image(systemName: "slider.horizontal.3")
                                .font(.system(size: 11))
                                .foregroundStyle(SentinelTheme.fgMuted)
                        }
                        .padding(.horizontal, 14)
                        .frame(height: 44)
                        .frame(maxWidth: .infinity)
                        .sentinelHudPill()
                    }
                    .buttonStyle(.plain)

                    Button {
                        controller.lockBoundingBox()
                    } label: {
                        Text("Lock Box")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(SentinelTheme.bgPrimary)
                            .padding(.horizontal, 20)
                            .frame(height: 44)
                            .background(SentinelTheme.accent, in: Capsule())
                    }
                    .buttonStyle(.plain)
                } else if controller.phase == "detecting" {
                    Button {
                        controller.startFreshSession()
                    } label: {
                        Text("Reset")
                            .font(.system(size: 14, weight: .medium))
                            .foregroundStyle(SentinelTheme.fgBright)
                            .padding(.horizontal, 18)
                            .frame(height: 44)
                            .sentinelHudPill()
                    }
                    .buttonStyle(.plain)

                    Button {
                        controller.beginOrbitCapture()
                    } label: {
                        Text("Start 360°")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(SentinelTheme.bgPrimary)
                            .frame(maxWidth: .infinity)
                            .frame(height: 44)
                            .background(SentinelTheme.accent, in: Capsule())
                    }
                    .buttonStyle(.plain)
                } else if controller.phase == "capturing" {
                    Button {
                        controller.finishAndReconstruct(
                            objectName: objectName,
                            preset: selectedPreset,
                            season: selectedSeason,
                            packageStore: packageStore
                        )
                    } label: {
                        Text("Build 3D · \(controller.shotsTaken)")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(controller.shotsTaken >= 12 ? SentinelTheme.bgPrimary : SentinelTheme.fgBright)
                            .frame(maxWidth: .infinity)
                            .frame(height: 44)
                            .background(
                                controller.shotsTaken >= 12 ? SentinelTheme.accent : SentinelTheme.bgSurface,
                                in: Capsule()
                            )
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }

    private var reconstructingCard: some View {
        VStack(spacing: 12) {
            ProgressView(value: controller.reconProgress)
                .tint(SentinelTheme.accent)
            Text(controller.statusMessage)
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(SentinelTheme.fgBright)
            Text("Building true-scale textured mesh on-device…")
                .font(.caption)
                .foregroundStyle(SentinelTheme.fgMuted)
        }
        .padding(18)
        .sentinelGlassDock(cornerRadius: 18)
    }

    private func completedUploadCard(_ scan: FinalizedObjectScan) -> some View {
        VStack(spacing: 14) {
            HStack(spacing: 12) {
                if let url = scan.previewImageURL, let img = UIImage(contentsOfFile: url.path) {
                    Image(uiImage: img)
                        .resizable()
                        .scaledToFill()
                        .frame(width: 60, height: 60)
                        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                }
                VStack(alignment: .leading, spacing: 3) {
                    Text(scan.name)
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(SentinelTheme.fgBright)
                    Text("\(scan.shotsCaptured) angles · \(ByteCountFormatter.string(fromByteCount: scan.modelSizeBytes, countStyle: .file))")
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(SentinelTheme.fgMuted)
                    Text(scan.scaleSource == "apriltag_150mm" ? "AprilTag 150mm" : "Apple LiDAR Metric")
                        .font(.caption2)
                        .foregroundStyle(SentinelTheme.green)
                }
                Spacer()
            }

            if uploader.isUploading {
                VStack(spacing: 6) {
                    ProgressView(value: uploader.uploadProgress)
                        .tint(SentinelTheme.accent)
                    HStack {
                        Text(uploader.uploadProgressDetail)
                            .font(.caption2)
                            .foregroundStyle(SentinelTheme.fgMuted)
                        Spacer()
                        Button("Cancel") { uploader.cancelUpload() }
                            .font(.caption2.bold())
                            .foregroundStyle(SentinelTheme.red)
                    }
                }
            } else {
                if let ok = uploadSuccessMessage {
                    Text(ok)
                        .font(.caption.weight(.medium))
                        .foregroundStyle(SentinelTheme.green)
                }
                if let err = uploadErrorMessage {
                    Text(err)
                        .font(.caption)
                        .foregroundStyle(SentinelTheme.red)
                }

                HStack(spacing: 10) {
                    Button {
                        uploadSuccessMessage = nil
                        uploadErrorMessage = nil
                        objectName = ""
                        controller.startFreshSession()
                    } label: {
                        Text("New")
                            .font(.system(size: 14, weight: .medium))
                            .padding(.horizontal, 18)
                            .frame(height: 44)
                            .background(SentinelTheme.bgSurface, in: Capsule())
                            .foregroundStyle(SentinelTheme.fgBright)
                    }
                    .buttonStyle(.plain)

                    Button {
                        uploadObjectScan(scan)
                    } label: {
                        Text("Upload to Library")
                            .font(.system(size: 14, weight: .semibold))
                            .frame(maxWidth: .infinity)
                            .frame(height: 44)
                            .background(SentinelTheme.accent, in: Capsule())
                            .foregroundStyle(SentinelTheme.bgPrimary)
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        .padding(16)
        .sentinelGlassDock(cornerRadius: 18)
    }

    private func errorCard(_ msg: String) -> some View {
        VStack(spacing: 12) {
            Text(msg)
                .font(.subheadline)
                .foregroundStyle(SentinelTheme.red)
                .multilineTextAlignment(.center)
            Button("Try Again") {
                controller.startFreshSession()
            }
            .font(.system(size: 14, weight: .semibold))
            .padding(.horizontal, 22)
            .frame(height: 40)
            .background(SentinelTheme.accent, in: Capsule())
            .foregroundStyle(SentinelTheme.bgPrimary)
            .buttonStyle(.plain)
        }
        .padding(18)
        .sentinelGlassDock(cornerRadius: 18)
    }

    private var objectSetupSheet: some View {
        NavigationStack {
            Form {
                Section("Object Identity") {
                    TextField("Object Name (e.g. Porch Lantern, Snowblower)", text: $objectName)
                    Picker("Category", selection: $selectedPreset) {
                        ForEach(ObjectScanPreset.all) { p in
                            Label(p.label, systemImage: p.icon).tag(p)
                        }
                    }
                    Picker("Seasonal Tag", selection: $selectedSeason) {
                        ForEach(ObjectSeasonTag.allCases) { s in
                            Text(s.label).tag(s)
                        }
                    }
                }

                Section("Metric Proportions & Scale") {
                    Toggle("Tag placed with AprilTag 36h11 (150mm)", isOn: $controller.useAprilTagScale)
                    if controller.useAprilTagScale {
                        Picker("AprilTag ID", selection: Binding(
                            get: { controller.detectedAprilTagId ?? 0 },
                            set: { controller.detectedAprilTagId = $0 }
                        )) {
                            ForEach(0..<10, id: \.self) { id in
                                Text("Tag ID 0\(id) (150mm black border)").tag(id)
                            }
                        }
                    }
                    Text("iPhone Pro LiDAR Object Capture records exact real-world meters automatically. Place a 150mm Sentinel AprilTag beside small glossy objects for extra verification.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }

                Section("Sentinel Studio Server") {
                    TextField("http://sentinel-studio.local:8765", text: $studioURLString)
                        .keyboardType(.URL)
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.never)
                }
            }
            .navigationTitle("Object Scanner Setup")
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { showSetupSheet = false }
                }
            }
        }
        .presentationDetents([.medium, .large])
    }

    private func uploadObjectScan(_ scan: FinalizedObjectScan) {
        uploadSuccessMessage = nil
        uploadErrorMessage = nil
        let targetStr = studioURLString.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let url = URL(string: targetStr) else {
            uploadErrorMessage = "Invalid Studio URL: \(targetStr)"
            return
        }
        Task {
            do {
                try await uploader.uploadPackage(at: scan.packageURL, sentinelBaseURL: url, bearerToken: nil)
                uploadSuccessMessage = "Uploaded! Sentinel Studio is adding '\(scan.name)' to your Asset Library."
            } catch {
                uploadErrorMessage = error.localizedDescription
            }
        }
    }
}
