import Foundation
import RoomPlan
import SwiftUI
import UIKit

/// Mode 2: Dedicated Apple RoomPlan structural capture mode.
///
/// Crash-proof architecture:
/// - Does NOT mount `RoomCaptureView` passively inside a tab bar while ARKit is active.
/// - Presents a sleek Sentinel pre-flight configuration dashboard and launches `RoomCaptureView`
///   inside an isolated `.fullScreenCover` with a non-zero initial frame and untouched internal
///   `captureSession.delegate` (so `RoomCaptureView` renders walls/doors without delegate clobbering).
/// - Exports a 100% schema-compliant `.scpkg` bundle (`roomplan/room.usdz`, `roomplan/room.json`,
///   `session.json`, `anchors.json`, `measurements.json`, `annotations.json`, `manifest.json`, `checksums.sha256`).
public struct RoomPlanCaptureView: View {
    @ObservedObject var packageStore: PackageStore
    @StateObject private var controller = RoomPlanController()
    @State private var zoneHint: String = "fl01"
    @State private var spaceHint: String = "mechanical-room"
    @State private var showScannerCover: Bool = false
    @State private var showFieldGuide: Bool = false

    public init(packageStore: PackageStore) {
        self.packageStore = packageStore
    }

    private var roomPlanPackages: [LocalPackageSummary] {
        packageStore.packages.filter { $0.manifest.captureMode == "roomplan_structure" }
    }

    public var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 16) {
                    heroHeaderCard
                    locationConfigCard
                    launchActionCard
                    if !roomPlanPackages.isEmpty {
                        recentScansCard
                    }
                }
                .padding(.horizontal, 16)
                .padding(.top, 12)
                .padding(.bottom, 100)
            }
            .background(SentinelTheme.bgPrimary.ignoresSafeArea())
            .navigationTitle("RoomPlan")
            .navigationBarTitleDisplayMode(.large)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        showFieldGuide = true
                    } label: {
                        Label("Guide", systemImage: "book.fill")
                            .font(.caption.bold())
                            .foregroundStyle(SentinelTheme.yellow)
                    }
                }
            }
        }
        .sheet(isPresented: $showFieldGuide) {
            FieldGuideView()
                .presentationDetents([.large])
                .presentationBackground(SentinelTheme.bgPrimary)
        }
        .onAppear {
            controller.onPackageExported = {
                packageStore.refresh()
                showScannerCover = false
            }
            packageStore.refresh()
        }
        .fullScreenCover(isPresented: $showScannerCover) {
            RoomPlanScannerModal(
                controller: controller,
                zoneHint: zoneHint,
                spaceHint: spaceHint,
                onDismiss: {
                    controller.stopIfNeededWithoutExport()
                    showScannerCover = false
                }
            )
        }
    }

    private var heroHeaderCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 12) {
                ZStack {
                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .fill(SentinelTheme.indigo.opacity(0.18))
                        .frame(width: 52, height: 52)
                    Image(systemName: "cube.transparent.fill")
                        .font(.title2)
                        .foregroundStyle(SentinelTheme.indigo)
                }

                VStack(alignment: .leading, spacing: 3) {
                    Text("Parametric Structure Mode")
                        .font(.headline)
                        .foregroundStyle(.white)
                    Text("Apple RoomPlan → Open .scpkg Bundle")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer()
            }

            Text("Rapidly captures walls, doors, windows, openings, and cabinetry into parametric USDZ + JSON with full Sentinel manifest and SHA-256 checksums. Runs isolated from ARKit Spatial Capture to preserve zero-conflict LiDAR tracking.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)

            HStack(spacing: 8) {
                statusBadge(
                    RoomCaptureSession.isSupported ? "LiDAR Ready" : "LiDAR Required",
                    icon: "sensor.tag.radiowaves.forward.fill",
                    color: RoomCaptureSession.isSupported ? SentinelTheme.emerald : SentinelTheme.coral
                )
                statusBadge("USDZ + JSON", icon: "doc.zipper", color: SentinelTheme.indigo)
                statusBadge("SHA-256", icon: "checkmark.shield.fill", color: SentinelTheme.cyan)
            }
        }
        .padding(16)
        .sentinelCard(highlight: SentinelTheme.indigo)
    }

    private var locationConfigCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            Label("Target Zone & Space", systemImage: "building.2.fill")
                .font(.subheadline.bold())
                .foregroundStyle(.white)

            // Zone preset chips
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(SentinelCaptureVocabulary.zonePresets, id: \.self) { zone in
                        let selected = (zoneHint == zone)
                        Button {
                            zoneHint = zone
                        } label: {
                            Text(zone)
                                .font(.caption.bold().monospaced())
                                .padding(.horizontal, 12)
                                .padding(.vertical, 7)
                                .background(
                                    selected ? SentinelTheme.indigo : SentinelTheme.bgSurface,
                                    in: Capsule()
                                )
                                .foregroundStyle(selected ? .white : .secondary)
                        }
                    }
                }
            }

            HStack(spacing: 10) {
                Image(systemName: "mappin.circle.fill")
                    .foregroundStyle(SentinelTheme.cyan)
                TextField("Space slug (e.g. office, mechanical-room)", text: $spaceHint)
                    .autocorrectionDisabled()
                    .textInputAutocapitalization(.never)
                    .foregroundStyle(.white)
            }
            .padding(12)
            .background(SentinelTheme.bgSurface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))

            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(SentinelCaptureVocabulary.spacePresets, id: \.self) { preset in
                        Button(preset) {
                            spaceHint = preset
                        }
                        .font(.caption2.monospaced())
                        .padding(.horizontal, 10)
                        .padding(.vertical, 5)
                        .background(SentinelTheme.bgSurface.opacity(0.75), in: Capsule())
                        .foregroundStyle(.secondary)
                    }
                }
            }
        }
        .padding(16)
        .sentinelCard()
    }

    private var launchActionCard: some View {
        VStack(spacing: 12) {
            Button {
                showScannerCover = true
            } label: {
                HStack(spacing: 10) {
                    Image(systemName: "viewfinder.circle.fill")
                        .font(.title3)
                    Text("Launch RoomPlan Scanner")
                        .font(.headline)
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 16)
                .background(
                    LinearGradient(
                        colors: [SentinelTheme.orange, SentinelTheme.yellow],
                        startPoint: .leading,
                        endPoint: .trailing
                    ),
                    in: RoundedRectangle(cornerRadius: 14, style: .continuous)
                )
                .foregroundStyle(SentinelTheme.bgPrimary)
            }
            .disabled(!RoomCaptureSession.isSupported)

            if !controller.statusText.isEmpty {
                HStack(spacing: 6) {
                    Image(systemName: "info.circle")
                        .font(.caption)
                        .foregroundStyle(SentinelTheme.cyan)
                    Text(controller.statusText)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
        .padding(16)
        .sentinelCard()
    }

    private var recentScansCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Recent RoomPlan Packages (\(roomPlanPackages.count))")
                .font(.subheadline.bold())
                .foregroundStyle(.white)

            ForEach(roomPlanPackages.prefix(4)) { pkg in
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("\(pkg.manifest.zoneHint) / \(pkg.manifest.spaceHint ?? "room")")
                            .font(.subheadline.bold())
                            .foregroundStyle(.white)
                        Text(pkg.manifest.packageId)
                            .font(.caption2.monospaced())
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                    Spacer()
                    Text(pkg.formattedSize)
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(SentinelTheme.indigo)
                }
                .padding(10)
                .background(SentinelTheme.bgSurface.opacity(0.65), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            }
        }
        .padding(16)
        .sentinelCard()
    }

    private func statusBadge(_ text: String, icon: String, color: Color) -> some View {
        Label(text, systemImage: icon)
            .font(.caption2.bold())
            .padding(.horizontal, 9)
            .padding(.vertical, 5)
            .background(color.opacity(0.16), in: Capsule())
            .foregroundStyle(color)
    }
}

// MARK: - Isolated Full-Screen RoomPlan Scanner

private struct RoomPlanScannerModal: View {
    @ObservedObject var controller: RoomPlanController
    let zoneHint: String
    let spaceHint: String
    let onDismiss: () -> Void

    var body: some View {
        ZStack {
            SentinelTheme.bgPrimary.ignoresSafeArea()

            RoomCaptureViewRepresentable(controller: controller)
                .ignoresSafeArea()

            VStack {
                // Top floating scanner bar
                HStack {
                    Button {
                        onDismiss()
                    } label: {
                        Label("Cancel", systemImage: "xmark")
                            .font(.caption.bold())
                            .padding(.horizontal, 12)
                            .padding(.vertical, 8)
                            .sentinelHudPill()
                    }
                    .foregroundStyle(.white)

                    Spacer()

                    HStack(spacing: 6) {
                        Circle()
                            .fill(controller.isScanning ? SentinelTheme.emerald : SentinelTheme.amber)
                            .frame(width: 8, height: 8)
                        Text("\(zoneHint) / \(spaceHint.isEmpty ? "room" : spaceHint)")
                            .font(.caption.bold().monospaced())
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .sentinelHudPill(border: SentinelTheme.indigo.opacity(0.5))
                    .foregroundStyle(.white)
                }
                .padding(.horizontal, 16)
                .padding(.top, 12)

                Spacer()

                VStack(spacing: 10) {
                    Text(controller.statusText)
                        .font(.caption.bold())
                        .foregroundStyle(.white)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 7)
                        .sentinelHudPill()

                    Button {
                        if controller.isScanning {
                            controller.stopAndExport(zoneHint: zoneHint, spaceHint: spaceHint)
                        } else {
                            controller.start()
                        }
                    } label: {
                        HStack(spacing: 8) {
                            if controller.isExporting {
                                ProgressView().tint(.white)
                            } else {
                                Image(systemName: controller.isScanning ? "stop.circle.fill" : "record.circle")
                                    .font(.title3)
                            }
                            Text(
                                controller.isExporting
                                    ? "Exporting .scpkg..."
                                    : (controller.isScanning ? "Finish & Export .scpkg" : "Start Scanning")
                            )
                            .font(.headline)
                        }
                        .padding(.horizontal, 24)
                        .padding(.vertical, 14)
                        .background(
                            controller.isScanning ? SentinelTheme.emerald : SentinelTheme.indigo,
                            in: Capsule()
                        )
                        .foregroundStyle(.white)
                    }
                    .disabled(controller.isExporting)
                }
                .padding(.bottom, 28)
            }
        }
        .onAppear {
            // Delay start slightly so RoomCaptureView finishes laying out its Metal surface cleanly.
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) {
                controller.start()
            }
        }
        .onDisappear {
            controller.stopIfNeededWithoutExport()
        }
    }
}

// MARK: - RoomPlan Controller & Safe Non-Isolated Delegate

@MainActor
public final class RoomPlanController: ObservableObject {
    @Published public private(set) var isScanning: Bool = false
    @Published public private(set) var isExporting: Bool = false
    @Published public private(set) var statusText: String = "Ready for parametric RoomPlan capture"

    public var onPackageExported: (() -> Void)?

    fileprivate weak var captureView: RoomCaptureView?
    fileprivate lazy var delegateProxy = RoomPlanDelegateProxy(controller: self)
    private var pendingZone: String = "fl01"
    private var pendingSpace: String = "room"
    private var shouldExportNextResult: Bool = false

    public init() {}

    public func start() {
        guard RoomCaptureSession.isSupported else {
            statusText = "RoomPlan requires a LiDAR-equipped iPhone Pro"
            return
        }
        guard let view = captureView else {
            statusText = "Initializing RoomPlan camera..."
            return
        }
        shouldExportNextResult = true
        let config = RoomCaptureSession.Configuration()
        view.captureSession.run(configuration: config)
        isScanning = true
        statusText = "Sweep walls, doors & windows slowly"
    }

    public func stopAndExport(zoneHint: String, spaceHint: String) {
        pendingZone = zoneHint.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "fl01" : zoneHint
        pendingSpace = spaceHint.trimmingCharacters(in: .whitespacesAndNewlines)
        shouldExportNextResult = true
        captureView?.captureSession.stop()
        isScanning = false
        isExporting = true
        statusText = "Processing parametric CapturedRoom..."
    }

    public func stopIfNeededWithoutExport() {
        guard isScanning else { return }
        shouldExportNextResult = false
        captureView?.captureSession.stop()
        isScanning = false
        statusText = "RoomPlan session closed"
    }

    fileprivate func handleExportError(_ message: String) {
        isExporting = false
        statusText = message
    }

    fileprivate func handleProcessedFiles(tempDir: URL, tmpUSDZ: URL, tmpJSON: URL) async {
        guard shouldExportNextResult else {
            try? FileManager.default.removeItem(at: tempDir)
            isExporting = false
            return
        }
        await finalizeRoomPlanPackage(tempDir: tempDir, tmpUSDZ: tmpUSDZ, tmpJSON: tmpJSON)
    }

    private func finalizeRoomPlanPackage(tempDir: URL, tmpUSDZ: URL, tmpJSON: URL) async {
        defer {
            try? FileManager.default.removeItem(at: tempDir)
            isExporting = false
        }

        let zone = pendingZone
        let space = pendingSpace.isEmpty ? nil : pendingSpace
        let device = DeviceMetadata.current()

        do {
            let sessionId = "rp_\(UUID().uuidString.prefix(8).lowercased())"
            let writer = try CapturePackageWriter(
                sessionId: sessionId,
                captureMode: "roomplan_structure",
                zoneHint: zone,
                spaceHint: space,
                relocalizedWorldMapId: nil,
                device: device,
                sceneReconstruction: "roomplan_parametric",
                baseDirectory: SentinelStorageManager.shared.activeDirectoryURL
            )

            let rpDir = writer.packageURL.appendingPathComponent("roomplan", isDirectory: true)
            try FileManager.default.createDirectory(at: rpDir, withIntermediateDirectories: true)

            let finalUSDZ = rpDir.appendingPathComponent("room.usdz")
            let finalJSON = rpDir.appendingPathComponent("room.json")
            try FileManager.default.moveItem(at: tmpUSDZ, to: finalUSDZ)
            try FileManager.default.moveItem(at: tmpJSON, to: finalJSON)

            try await writer.recordExistingArtifact(relativePath: "roomplan/room.usdz")
            try await writer.recordExistingArtifact(relativePath: "roomplan/room.json")
            let pkgURL = try await writer.finalize()

            statusText = "Saved \(pkgURL.lastPathComponent)"
            onPackageExported?()
        } catch {
            statusText = "Package write failed: \(error.localizedDescription)"
        }
    }
}

/// Non-isolated `RoomCaptureViewDelegate` bridge.
/// IMPORTANT: Never overwrite `roomCaptureView.captureSession.delegate` — `RoomCaptureView` owns
/// its own `captureSession.delegate` internally to drive live 3D wall/door visualization.
final class RoomPlanDelegateProxy: NSObject, RoomCaptureViewDelegate {
    private weak var controller: RoomPlanController?

    init(controller: RoomPlanController) {
        self.controller = controller
        super.init()
    }

    required init?(coder: NSCoder) {
        super.init()
    }

    func encode(with coder: NSCoder) {}

    func captureView(shouldPresent roomDataForProcessing: CapturedRoomData, error: Error?) -> Bool {
        true
    }

    func captureView(didPresent processedResult: CapturedRoom, error: Error?) {
        if let error {
            let msg = "RoomPlan error: \(error.localizedDescription)"
            Task { @MainActor [weak controller] in
                controller?.handleExportError(msg)
            }
            return
        }

        let tempId = UUID().uuidString
        let tempDir = FileManager.default.temporaryDirectory.appendingPathComponent("rp_\(tempId)", isDirectory: true)
        do {
            try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
            let tmpUSDZ = tempDir.appendingPathComponent("room.usdz")
            try processedResult.export(to: tmpUSDZ, exportOptions: .parametric)

            let enc = JSONEncoder()
            enc.outputFormatting = [.prettyPrinted, .sortedKeys]
            let jsonData = try enc.encode(processedResult)
            let tmpJSON = tempDir.appendingPathComponent("room.json")
            try jsonData.write(to: tmpJSON, options: .atomic)

            Task { @MainActor [weak controller] in
                guard let controller else {
                    try? FileManager.default.removeItem(at: tempDir)
                    return
                }
                await controller.handleProcessedFiles(tempDir: tempDir, tmpUSDZ: tmpUSDZ, tmpJSON: tmpJSON)
            }
        } catch {
            try? FileManager.default.removeItem(at: tempDir)
            let msg = "RoomPlan export failed: \(error.localizedDescription)"
            Task { @MainActor [weak controller] in
                controller?.handleExportError(msg)
            }
        }
    }
}

private struct RoomCaptureViewRepresentable: UIViewRepresentable {
    let controller: RoomPlanController

    func makeUIView(context: Context) -> RoomCaptureView {
        // Initialize with a valid non-zero frame so RoomCaptureView's internal Metal/RealityKit surface
        // never hits a 0x0 drawable assertion during SwiftUI mount.
        let initialFrame = CGRect(x: 0, y: 0, width: 393, height: 852)
        let view = RoomCaptureView(frame: initialFrame)
        view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        // Only assign `view.delegate` — do NOT overwrite `view.captureSession.delegate`!
        view.delegate = controller.delegateProxy
        controller.captureView = view
        return view
    }

    func updateUIView(_ uiView: RoomCaptureView, context: Context) {}

    static func dismantleUIView(_ uiView: RoomCaptureView, coordinator: ()) {
        uiView.captureSession.stop()
        uiView.delegate = nil
    }
}
