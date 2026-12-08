import SwiftUI
import UIKit
import UniformTypeIdentifiers
import VisionKit

/// Tab 3: Dark-telemetry `.scpkg` Package Browser, ARWorldMap Relocalization Launcher,
/// On-Device SHA-256 Verifier, Files/AirDrop Export, and Local LAN Uploader.
public struct SessionsBrowserView: View {
    @ObservedObject var packageStore: PackageStore
    @ObservedObject var uploader: LanUploader
    @ObservedObject private var storage = SentinelStorageManager.shared
    @ObservedObject private var pairing = StudioPairingManager.shared
    let onRelocalizeFromWorldMap: (LocalPackageSummary) -> Void

    @AppStorage("sentinelStudioBaseURL") private var studioURLString: String = "http://sentinel-studio.local:8765"
    @AppStorage("sentinelBearerToken") private var bearerToken: String = ""

    @State private var packagePendingDelete: LocalPackageSummary?
    @State private var showFieldGuide: Bool = false
    @State private var showThemePicker: Bool = false
    @State private var showStorageSheet: Bool = false
    @State private var showDocumentScannerSheet: Bool = false
    @State private var isMergingRooms: Bool = false
    @State private var mergeStatusBanner: String?
    @State private var syncBanner: String?

    private var pendingUploadPackages: [LocalPackageSummary] {
        packageStore.packages.filter { !uploader.isPackageUploaded($0.manifest.packageId) }
    }

    public init(
        packageStore: PackageStore,
        uploader: LanUploader,
        onRelocalizeFromWorldMap: @escaping (LocalPackageSummary) -> Void
    ) {
        self.packageStore = packageStore
        self.uploader = uploader
        self.onRelocalizeFromWorldMap = onRelocalizeFromWorldMap
    }

    private var worldMapCount: Int {
        packageStore.packages.filter(\.hasWorldMap).count
    }

    private var roomPlanPackages: [LocalPackageSummary] {
        packageStore.packages.filter { pkg in
            FileManager.default.fileExists(
                atPath: pkg.packageURL.appendingPathComponent("roomplan/room.json").path
            )
        }
    }

    public var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 14) {
                    storageSummaryHeader
                    quickSyncAndPlanScanBar
                    storageLocationCard
                    if roomPlanPackages.count >= 2 || mergeStatusBanner != nil {
                        multiRoomStitchCard
                    }

                    if packageStore.packages.isEmpty && !packageStore.isLoading {
                        VStack(spacing: 12) {
                            Image(systemName: "tray")
                                .font(.system(size: 38))
                                .foregroundStyle(SentinelTheme.cyan.opacity(0.65))
                            Text("No Saved .scpkg Sessions")
                                .font(.headline)
                                .foregroundStyle(.white)
                            Text("Capture a room in Spatial or RoomPlan mode and tap Finish to save a verified local .scpkg bundle.")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                                .multilineTextAlignment(.center)
                        }
                        .padding(28)
                        .frame(maxWidth: .infinity)
                        .sentinelCard()
                    } else {
                        ForEach(packageStore.packages) { pkg in
                            NavigationLink {
                                SessionDetailView(
                                    summary: pkg,
                                    packageStore: packageStore,
                                    uploader: uploader,
                                    onRelocalizeFromWorldMap: onRelocalizeFromWorldMap
                                )
                            } label: {
                                PackageCardView(
                                    summary: pkg,
                                    isSynced: uploader.isPackageUploaded(pkg.manifest.packageId)
                                )
                            }
                            .buttonStyle(.plain)
                            .contextMenu {
                                if pkg.hasWorldMap {
                                    Button {
                                        onRelocalizeFromWorldMap(pkg)
                                    } label: {
                                        Label("Relocalize from ARWorldMap", systemImage: "location.viewfinder")
                                    }
                                }
                                Button(role: .destructive) {
                                    packagePendingDelete = pkg
                                } label: {
                                    Label("Delete Package", systemImage: "trash")
                                }
                            }
                        }
                    }

                    Text("Saving to: \(storage.activeLocationSummary)")
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                        .padding(.horizontal, 16)
                        .padding(.top, 4)
                }
                .padding(.horizontal, 16)
                .padding(.top, 8)
                .padding(.bottom, 100)
            }
            .background(SentinelTheme.bgPrimary.ignoresSafeArea())
            .navigationTitle("Sessions")
            .navigationBarTitleDisplayMode(.large)
            .refreshable {
                packageStore.refresh()
            }
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button {
                        showFieldGuide = true
                    } label: {
                        Label("Guide", systemImage: "book.fill")
                            .font(.caption.bold())
                            .foregroundStyle(SentinelTheme.yellow)
                    }
                }
                ToolbarItem(placement: .topBarTrailing) {
                    HStack(spacing: 12) {
                        Button {
                            showThemePicker = true
                        } label: {
                            Image(systemName: "paintpalette.fill")
                                .foregroundStyle(SentinelTheme.orange)
                        }
                        Button {
                            packageStore.refresh()
                        } label: {
                            Image(systemName: "arrow.clockwise")
                                .foregroundStyle(SentinelTheme.cyan)
                        }
                    }
                }
            }
            .sheet(isPresented: $showThemePicker) {
                SentinelThemePickerSheet()
                    .presentationDetents([.medium, .large])
                    .presentationBackground(SentinelTheme.bgPrimary)
            }
            .sheet(isPresented: $showFieldGuide) {
                FieldGuideView()
                    .presentationDetents([.large])
                    .presentationBackground(SentinelTheme.bgPrimary)
            }
            .sheet(isPresented: $showStorageSheet) {
                SentinelStorageSheet(packageStore: packageStore)
                    .presentationDetents([.medium, .large])
                    .presentationBackground(SentinelTheme.bgPrimary)
            }
            .sheet(isPresented: $showDocumentScannerSheet) {
                DocumentPlanScannerSheet(
                    uploader: uploader,
                    studioURLString: studioURLString,
                    bearerToken: bearerToken,
                    localPlansDirectory: storage.activeDirectoryURL.appendingPathComponent("plans", isDirectory: true),
                    onCompleted: { msg in
                        syncBanner = msg
                    }
                )
                .presentationDetents([.medium, .large])
                .presentationBackground(SentinelTheme.bgPrimary)
            }
            .onAppear {
                packageStore.refresh()
                uploader.startDiscovery()
                Task { await pairing.syncFromMacIfPaired() }
            }
            .confirmationDialog(
                "Delete .scpkg Package?",
                isPresented: Binding(
                    get: { packagePendingDelete != nil },
                    set: { if !$0 { packagePendingDelete = nil } }
                ),
                titleVisibility: .visible
            ) {
                Button("Delete Permanently", role: .destructive) {
                    if let pkg = packagePendingDelete {
                        try? packageStore.deletePackage(pkg)
                    }
                    packagePendingDelete = nil
                }
                Button("Cancel", role: .cancel) {
                    packagePendingDelete = nil
                }
            } message: {
                if let pkg = packagePendingDelete {
                    Text("Remove \(pkg.manifest.packageId).scpkg (\(pkg.formattedSize)) from this iPhone?")
                }
            }
        }
    }

    private var storageSummaryHeader: some View {
        HStack(spacing: 12) {
            statTile(title: "PACKAGES", value: "\(packageStore.packages.count)", color: SentinelTheme.cyan)
            statTile(title: "PENDING", value: "\(pendingUploadPackages.count)", color: pendingUploadPackages.isEmpty ? SentinelTheme.emerald : SentinelTheme.accent)
            statTile(title: "STORAGE", value: packageStore.totalStorageFormatted, color: SentinelTheme.indigo)
        }
    }

    private var quickSyncAndPlanScanBar: some View {
        VStack(spacing: 10) {
            // Active Mac Target Home indicator — always know which house you are uploading into!
            HStack(spacing: 8) {
                Circle()
                    .fill(pairing.isReachable ? SentinelTheme.green : SentinelTheme.accent)
                    .frame(width: 7, height: 7)
                Image(systemName: "house.fill")
                    .font(.caption2)
                    .foregroundStyle(SentinelTheme.accent)
                Text("Uploading to:")
                    .font(.caption2)
                    .foregroundStyle(SentinelTheme.fgMuted)
                Text(pairing.pairedProjectLabel.isEmpty ? "My House (Mac Studio)" : pairing.pairedProjectLabel)
                    .font(.caption2.bold())
                    .foregroundStyle(SentinelTheme.fgBright)
                    .lineLimit(1)
                Spacer()
                Button {
                    Task { _ = await pairing.syncFromMac() }
                } label: {
                    Image(systemName: "arrow.triangle.2.circlepath")
                        .font(.caption2.bold())
                        .foregroundStyle(SentinelTheme.aqua)
                }
                .buttonStyle(.plain)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .sentinelCard(highlight: pairing.isReachable ? SentinelTheme.green : SentinelTheme.accent)

            HStack(spacing: 10) {
                // 1-Tap Sync All Pending to Mac Studio
                Button {
                    let trimmed = studioURLString.trimmingCharacters(in: .whitespacesAndNewlines)
                    guard let baseURL = URL(string: trimmed) else {
                        syncBanner = "Set Mac Studio URL in Settings first"
                        return
                    }
                    let tok = bearerToken.trimmingCharacters(in: .whitespacesAndNewlines)
                    Task {
                        let res = await uploader.syncAllPending(
                            packages: packageStore.packages,
                            sentinelBaseURL: baseURL,
                            bearerToken: tok.isEmpty ? nil : tok
                        )
                        syncBanner = res.failed == 0
                            ? "Synced \(res.uploaded) scan\(res.uploaded == 1 ? "" : "s") to Studio"
                            : "Synced \(res.uploaded), \(res.failed) failed — retry on Wi-Fi"
                    }
                } label: {
                    HStack(spacing: 7) {
                        if uploader.isSyncingBatch {
                            ProgressView()
                                .controlSize(.small)
                                .tint(SentinelTheme.bgPrimary)
                        } else {
                            Image(systemName: pendingUploadPackages.isEmpty ? "checkmark.icloud.fill" : "arrow.up.circle.fill")
                                .font(.system(size: 14, weight: .semibold))
                        }
                        Text(
                            uploader.isSyncingBatch
                                ? "Syncing…"
                                : (pendingUploadPackages.isEmpty ? "All Synced" : "Sync All (\(pendingUploadPackages.count))")
                        )
                        .font(.system(size: 13, weight: .bold))
                        .lineLimit(1)
                    }
                    .foregroundStyle(pendingUploadPackages.isEmpty ? SentinelTheme.green : SentinelTheme.bgPrimary)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 11)
                    .background(
                        pendingUploadPackages.isEmpty ? SentinelTheme.green.opacity(0.16) : SentinelTheme.accent,
                        in: RoundedRectangle(cornerRadius: 14, style: .continuous)
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 14, style: .continuous)
                            .stroke(pendingUploadPackages.isEmpty ? SentinelTheme.green.opacity(0.45) : Color.clear, lineWidth: 1)
                    )
                }
                .buttonStyle(.plain)
                .disabled(pendingUploadPackages.isEmpty || uploader.isUploading || uploader.isSyncingBatch)

                // 1-Tap VisionKit Paper Plan / Garden Plan Scanner
                Button {
                    showDocumentScannerSheet = true
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: "doc.viewfinder.fill")
                            .font(.system(size: 14, weight: .semibold))
                        Text("Scan Plan")
                            .font(.system(size: 13, weight: .bold))
                            .lineLimit(1)
                    }
                    .foregroundStyle(SentinelTheme.fgBright)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 11)
                    .background(SentinelTheme.bgSurface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 14, style: .continuous)
                            .stroke(SentinelTheme.aqua.opacity(0.55), lineWidth: 1)
                    )
                }
                .buttonStyle(.plain)
            }

            if uploader.isSyncingBatch || uploader.isUploading {
                VStack(alignment: .leading, spacing: 5) {
                    HStack {
                        Text(uploader.isSyncingBatch ? uploader.batchSummaryText : uploader.uploadProgressDetail)
                            .font(.caption2.weight(.semibold))
                            .foregroundStyle(SentinelTheme.fgPrimary)
                            .lineLimit(1)
                        Spacer()
                        Button("Cancel") {
                            uploader.cancelUpload()
                        }
                        .font(.caption2.bold())
                        .foregroundStyle(SentinelTheme.red)
                    }
                    ProgressView(value: uploader.uploadProgress)
                        .tint(SentinelTheme.accent)
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .sentinelCard(highlight: SentinelTheme.accent)
            } else if let msg = syncBanner {
                HStack(spacing: 8) {
                    Image(systemName: "checkmark.circle.fill")
                        .foregroundStyle(SentinelTheme.green)
                    Text(msg)
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(SentinelTheme.fgPrimary)
                    Spacer()
                    Button {
                        syncBanner = nil
                    } label: {
                        Image(systemName: "xmark")
                            .font(.caption2)
                            .foregroundStyle(SentinelTheme.fgMuted)
                    }
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .sentinelCard(highlight: SentinelTheme.green)
            }
        }
    }

    private var storageLocationCard: some View {
        Button {
            showStorageSheet = true
        } label: {
            HStack(spacing: 12) {
                Image(systemName: storage.shortBadgeIcon)
                    .font(.system(size: 16, weight: .medium))
                    .foregroundStyle(SentinelTheme.accent)
                    .frame(width: 28, height: 28)
                    .background(SentinelTheme.accent.opacity(0.14), in: Circle())
                VStack(alignment: .leading, spacing: 2) {
                    Text(storage.mode.title)
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(SentinelTheme.fgBright)
                    Text(storage.activeLocationSummary)
                        .font(.caption2)
                        .foregroundStyle(SentinelTheme.fgMuted)
                        .lineLimit(1)
                }
                Spacer()
                Text("Change")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(SentinelTheme.accent)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 11)
            .sentinelCard()
        }
        .buttonStyle(.plain)
    }

    private var multiRoomStitchCard: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 12) {
                Image(systemName: "square.stack.3d.up.fill")
                    .font(.system(size: 16, weight: .semibold))
                    .foregroundStyle(SentinelTheme.accent)
                    .frame(width: 30, height: 30)
                    .background(SentinelTheme.accent.opacity(0.16), in: Circle())
                VStack(alignment: .leading, spacing: 2) {
                    Text("Merge \(roomPlanPackages.count) Rooms → Unified House")
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(SentinelTheme.fgBright)
                    Text("Uses Apple RoomPlan StructureBuilder to align all scanned rooms into one architectural twin.")
                        .font(.caption2)
                        .foregroundStyle(SentinelTheme.fgMuted)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer()
                if isMergingRooms {
                    ProgressView()
                        .tint(SentinelTheme.accent)
                } else {
                    Button {
                        mergeScannedRooms()
                    } label: {
                        Text("Merge")
                            .font(.caption.weight(.bold))
                            .foregroundStyle(.black)
                            .padding(.horizontal, 12)
                            .padding(.vertical, 6)
                            .background(SentinelTheme.accent, in: Capsule())
                    }
                    .disabled(roomPlanPackages.count < 2)
                }
            }
            if let banner = mergeStatusBanner {
                Text(banner)
                    .font(.caption2.weight(.medium))
                    .foregroundStyle(SentinelTheme.green)
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
        .sentinelCard()
    }

    private func mergeScannedRooms() {
        let rooms = roomPlanPackages
        guard rooms.count >= 2 else { return }
        isMergingRooms = true
        mergeStatusBanner = "Aligning \(rooms.count) rooms with StructureBuilder…"
        let destDir = storage.activeDirectoryURL
        Task {
            do {
                let res = try await MultiRoomStructureStitcher.mergeRoomPackages(
                    rooms,
                    houseTitle: "Unified House (\(rooms.count) Rooms)",
                    destinationDirectory: destDir
                )
                await MainActor.run {
                    isMergingRooms = false
                    mergeStatusBanner = "Merged \(res.roomsMerged) rooms (\(res.wallCount) walls, \(res.doorCount) doors, \(res.windowCount) windows) — ready to Upload!"
                    packageStore.refresh()
                }
            } catch {
                await MainActor.run {
                    isMergingRooms = false
                    mergeStatusBanner = "Merge failed: \(error.localizedDescription)"
                }
            }
        }
    }

    private func statTile(title: String, value: String, color: Color) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title)
                .font(.system(size: 9, weight: .bold, design: .monospaced))
                .foregroundStyle(.secondary)
            Text(value)
                .font(.subheadline.bold().monospacedDigit())
                .foregroundStyle(color)
                .lineLimit(1)
                .minimumScaleFactor(0.8)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        .sentinelCard()
    }
}

private struct PackageCardView: View {
    let summary: LocalPackageSummary
    var isSynced: Bool = false

    private var isRoomPlan: Bool {
        summary.manifest.captureMode == "roomplan_structure"
    }

    private var modeLabel: String {
        if isRoomPlan { return "ROOMPLAN" }
        if summary.isOutdoor { return "OUTDOOR" }
        return "INDOOR"
    }

    private var modeAccent: Color {
        if isRoomPlan { return SentinelTheme.purple }
        if summary.isOutdoor { return SentinelTheme.green }
        return SentinelTheme.orange
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .top) {
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 6) {
                        Text(summary.manifest.zoneHint.uppercased())
                            .font(.caption.bold().monospaced())
                            .foregroundStyle(modeAccent)
                        Text("/")
                            .foregroundStyle(.secondary)
                        Text(summary.manifest.spaceHint ?? "unspecified")
                            .font(.headline)
                            .foregroundStyle(.white)
                    }
                    Text(summary.manifest.packageId)
                        .font(.caption2.monospaced())
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }

                Spacer()

                HStack(spacing: 6) {
                    if isSynced {
                        HStack(spacing: 3) {
                            Image(systemName: "checkmark.circle.fill")
                                .font(.system(size: 9, weight: .bold))
                            Text("SYNCED")
                                .font(.system(size: 9, weight: .bold, design: .monospaced))
                        }
                        .padding(.horizontal, 7)
                        .padding(.vertical, 4)
                        .background(SentinelTheme.green.opacity(0.18), in: Capsule())
                        .foregroundStyle(SentinelTheme.green)
                    }

                    Text(modeLabel)
                        .font(.system(size: 10, weight: .bold, design: .monospaced))
                        .padding(.horizontal, 8)
                        .padding(.vertical, 4)
                        .background(modeAccent.opacity(0.18), in: Capsule())
                        .foregroundStyle(modeAccent)
                }
            }

            HStack(spacing: 14) {
                metricItem(icon: "camera.fill", value: "\(summary.manifest.frames.count)", color: .white)
                metricItem(
                    icon: summary.degradedFrameCount == 0 ? "checkmark.seal.fill" : "exclamationmark.triangle.fill",
                    value: summary.trackingSummaryText,
                    color: summary.degradedFrameCount == 0 ? SentinelTheme.emerald : SentinelTheme.amber
                )
                Spacer()
                Text(summary.formattedSize)
                    .font(.caption.bold().monospacedDigit())
                    .foregroundStyle(.secondary)
            }

            HStack(spacing: 6) {
                if summary.hasWorldMap {
                    pillBadge("ARWorldMap", icon: "map.fill", color: SentinelTheme.emerald)
                }
                if summary.hasGpsTrackGeoJSON {
                    let distText = summary.walkedDistanceM.map { String(format: "GPS %.0fm", $0) } ?? "GeoJSON"
                    pillBadge(distText, icon: "location.north.line.fill", color: SentinelTheme.green)
                }
                if summary.hasSceneMesh {
                    pillBadge("Mesh OBJ", icon: "cube.fill", color: SentinelTheme.cyan)
                }
                if summary.hasRoomPlanUSDZ {
                    pillBadge("USDZ", icon: "cube.transparent", color: SentinelTheme.indigo)
                }
                if !summary.manifest.anchors.isEmpty {
                    pillBadge("\(summary.manifest.anchors.count) CP", icon: "mappin", color: SentinelTheme.amber)
                }
                if summary.manifest.relocalizedFromWorldmapId != nil {
                    pillBadge("Reloc", icon: "location.fill", color: SentinelTheme.emerald)
                }
                Spacer()
                Image(systemName: "chevron.right")
                    .font(.caption.bold())
                    .foregroundStyle(.secondary)
            }
        }
        .padding(14)
        .sentinelCard(highlight: summary.hasWorldMap ? SentinelTheme.emerald : nil)
    }

    private func metricItem(icon: String, value: String, color: Color) -> some View {
        HStack(spacing: 4) {
            Image(systemName: icon)
                .font(.caption2)
                .foregroundStyle(color)
            Text(value)
                .font(.caption.weight(.medium))
                .foregroundStyle(color.opacity(0.95))
        }
    }

    private func pillBadge(_ text: String, icon: String, color: Color) -> some View {
        Label(text, systemImage: icon)
            .font(.system(size: 10, weight: .bold))
            .padding(.horizontal, 7)
            .padding(.vertical, 3)
            .background(color.opacity(0.16), in: Capsule())
            .foregroundStyle(color)
    }
}

// MARK: - Session Detail, Relocalization, Export & LAN Upload View

private struct SessionDetailView: View {
    let summary: LocalPackageSummary
    @ObservedObject var packageStore: PackageStore
    @ObservedObject var uploader: LanUploader
    let onRelocalizeFromWorldMap: (LocalPackageSummary) -> Void

    @AppStorage("sentinelStudioBaseURL") private var sentinelBaseURLString: String = "http://sentinel-studio.local:8765"
    @AppStorage("sentinelLanBearerToken") private var bearerToken: String = ""

    @State private var integrityReport: PackageIntegrityReport?
    @State private var isVerifying: Bool = false
    @State private var isZippingForShare: Bool = false
    @State private var shareFileURL: URL?
    @State private var showShareSheet: Bool = false
    @State private var actionFeedback: String?

    var body: some View {
        ScrollView {
            VStack(spacing: 14) {
                primaryActionsCard
                telemetryCard

                if !summary.manifest.anchors.isEmpty {
                    anchorsCard
                }
                if !summary.manifest.measurements.isEmpty {
                    measurementsCard
                }
                if !summary.manifest.annotations.isEmpty {
                    annotationsCard
                }
                lanUploadCard
            }
            .padding(.horizontal, 16)
            .padding(.top, 10)
            .padding(.bottom, 100)
        }
        .background(SentinelTheme.bgPrimary.ignoresSafeArea())
        .navigationTitle(summary.manifest.spaceHint ?? summary.manifest.zoneHint)
        .navigationBarTitleDisplayMode(.inline)
        .sheet(isPresented: $showShareSheet) {
            if let url = shareFileURL {
                ActivityShareSheet(items: [url])
            }
        }
    }

    private var primaryActionsCard: some View {
        VStack(spacing: 10) {
            if summary.hasWorldMap {
                Button {
                    onRelocalizeFromWorldMap(summary)
                } label: {
                    HStack(spacing: 8) {
                        Image(systemName: "location.viewfinder")
                            .font(.headline)
                        Text("Load ARWorldMap for Relocalization")
                            .font(.subheadline.bold())
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 14)
                    .background(SentinelTheme.emerald, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                    .foregroundStyle(.black)
                }
            }

            HStack(spacing: 10) {
                Button {
                    Task {
                        isZippingForShare = true
                        defer { isZippingForShare = false }
                        do {
                            let zipURL = try await packageStore.createShareableZipArchive(for: summary)
                            shareFileURL = zipURL
                            showShareSheet = true
                        } catch {
                            actionFeedback = "Export error: \(error.localizedDescription)"
                        }
                    }
                } label: {
                    HStack(spacing: 6) {
                        if isZippingForShare {
                            ProgressView().tint(.black)
                        } else {
                            Image(systemName: "square.and.arrow.up")
                        }
                        Text("AirDrop / Files")
                            .font(.caption.bold())
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 12)
                    .background(SentinelTheme.cyan, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                    .foregroundStyle(.black)
                }
                .disabled(isZippingForShare)

                Button {
                    Task {
                        isVerifying = true
                        integrityReport = await packageStore.verifyChecksums(for: summary)
                        isVerifying = false
                    }
                } label: {
                    HStack(spacing: 6) {
                        if isVerifying {
                            ProgressView().tint(SentinelTheme.cyan)
                        } else {
                            Image(systemName: "checkmark.shield.fill")
                        }
                        Text("Verify SHA-256")
                            .font(.caption.bold())
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 12)
                    .background(SentinelTheme.bgSurface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 12, style: .continuous)
                            .stroke(SentinelTheme.borderSubtle, lineWidth: 1)
                    )
                    .foregroundStyle(.white)
                }
                .disabled(isVerifying)
            }

            if let report = integrityReport {
                HStack(spacing: 8) {
                    Image(systemName: report.isValid ? "checkmark.circle.fill" : "xmark.octagon.fill")
                    Text(
                        report.isValid
                            ? "SHA-256 verified across all \(report.verifiedCount) files"
                            : "Checksum mismatch on \(report.failedPaths.count) file(s)"
                    )
                    .font(.caption.bold())
                    Spacer()
                }
                .padding(10)
                .background(
                    (report.isValid ? SentinelTheme.emerald : SentinelTheme.coral).opacity(0.16),
                    in: RoundedRectangle(cornerRadius: 10, style: .continuous)
                )
                .foregroundStyle(report.isValid ? SentinelTheme.emerald : SentinelTheme.coral)
            }
        }
        .padding(14)
        .sentinelCard()
    }

    private var telemetryCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            sectionHeader("Package Telemetry", icon: "cpu")
            kvRow("Package ID", summary.manifest.packageId, mono: true)
            kvRow("Capture Mode", summary.manifest.captureMode)
            kvRow("Zone / Space", "\(summary.manifest.zoneHint) / \(summary.manifest.spaceHint ?? "—")")
            kvRow("Created (UTC)", summary.manifest.createdAtUtc, mono: true)
            kvRow("Total Size", summary.formattedSize)
            kvRow("Frames", "\(summary.manifest.frames.count) (\(summary.depthFrameCount) LiDAR depth)")
            kvRow("Tracking", summary.trackingSummaryText)
            kvRow(
                "ARWorldMap",
                summary.hasWorldMap
                    ? ByteCountFormatter.string(fromByteCount: summary.worldMapSizeBytes, countStyle: .file)
                    : "Not saved"
            )
            kvRow("Scene Mesh", summary.hasSceneMesh ? "mesh/scene_mesh.obj" : "None")
            if summary.hasGpsTrackGeoJSON {
                kvRow("GPS Track", "outdoor/gps_track.geojson")
            }
            if let walked = summary.walkedDistanceM, walked > 0 {
                kvRow("Walked Distance", String(format: "%.1f m (%.0f ft)", walked, walked * 3.28084))
            }
            if let reloc = summary.manifest.relocalizedFromWorldmapId {
                kvRow("Relocalized From", reloc, mono: true)
            }
        }
        .padding(14)
        .sentinelCard()
    }

    private var anchorsCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            sectionHeader("Control Points & AprilTags (\(summary.manifest.anchors.count))", icon: "qrcode")
            ForEach(summary.manifest.anchors) { anchor in
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(anchor.controlPointId ?? anchor.name)
                            .font(.caption.bold().monospaced())
                            .foregroundStyle(anchor.anchorKind == "apriltag" ? SentinelTheme.cyan : SentinelTheme.amber)
                        Text("\(anchor.anchorKind) • \(anchor.name)")
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                }
                .padding(10)
                .background(SentinelTheme.bgSurface.opacity(0.6), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            }
        }
        .padding(14)
        .sentinelCard()
    }

    private var measurementsCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            sectionHeader("Measurements (\(summary.manifest.measurements.count))", icon: "ruler")
            ForEach(summary.manifest.measurements) { m in
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(m.label)
                            .font(.caption.bold().monospaced())
                            .foregroundStyle(.white)
                        Text(m.method)
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                    Text(String(format: "%.3f m (%.1f in)", m.distanceM, m.distanceM * 39.3701))
                        .font(.caption.bold().monospacedDigit())
                        .foregroundStyle(SentinelTheme.emerald)
                }
                .padding(10)
                .background(SentinelTheme.bgSurface.opacity(0.6), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            }
        }
        .padding(14)
        .sentinelCard()
    }

    private var annotationsCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            sectionHeader("Annotations (\(summary.manifest.annotations.count))", icon: "tag.fill")
            ForEach(summary.manifest.annotations) { ann in
                HStack(alignment: .top, spacing: 10) {
                    Image(systemName: SentinelTheme.layerIcon(ann.layer))
                        .foregroundStyle(SentinelTheme.layerColor(ann.layer))
                        .padding(.top, 2)
                    VStack(alignment: .leading, spacing: 3) {
                        Text(ann.label)
                            .font(.caption.bold())
                            .foregroundStyle(.white)
                        HStack(spacing: 8) {
                            if let layer = ann.layer { Text(layer) }
                            if let fid = ann.frameId { Text("frame \(fid)") }
                            if ann.positionSession != nil { Text("3D point") }
                        }
                        .font(.caption2.monospaced())
                        .foregroundStyle(.secondary)
                        if let notes = ann.notes {
                            Text(notes)
                                .font(.caption2)
                                .foregroundStyle(.secondary)
                        }
                    }
                    Spacer()
                }
                .padding(10)
                .background(SentinelTheme.bgSurface.opacity(0.6), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            }
        }
        .padding(14)
        .sentinelCard()
    }

    private var lanUploadCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            sectionHeader("LAN Upload to Sentinel", icon: "network")

            TextField("http://sentinel.local:8080", text: $sentinelBaseURLString)
                .keyboardType(.URL)
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
                .padding(11)
                .background(SentinelTheme.bgSurface, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                .font(.caption.monospaced())

            SecureField("Bearer Token (optional)", text: $bearerToken)
                .padding(11)
                .background(SentinelTheme.bgSurface, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                .font(.caption)

            if !uploader.discoveredHosts.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Bonjour Hosts (_sentinel-capture._tcp)")
                        .font(.caption2.bold())
                        .foregroundStyle(.secondary)
                    ForEach(uploader.discoveredHosts) { host in
                        Button {
                            sentinelBaseURLString = host.suggestedBaseURLString
                        } label: {
                            Label("\(host.serviceName) → \(host.suggestedBaseURLString)", systemImage: "bonjour")
                                .font(.caption.monospaced())
                                .foregroundStyle(SentinelTheme.cyan)
                        }
                    }
                }
            }

            Button {
                Task {
                    guard let baseURL = URL(string: sentinelBaseURLString.trimmingCharacters(in: .whitespacesAndNewlines)) else {
                        actionFeedback = "Invalid Sentinel URL"
                        return
                    }
                    do {
                        try await uploader.uploadPackage(
                            at: summary.packageURL,
                            sentinelBaseURL: baseURL,
                            bearerToken: bearerToken.isEmpty ? nil : bearerToken
                        )
                        actionFeedback = "Uploaded & verified on Sentinel!"
                    } catch {
                        actionFeedback = "LAN upload error: \(error.localizedDescription)"
                    }
                }
            } label: {
                Label(uploader.isUploading ? "Uploading..." : "Upload Package Over LAN", systemImage: "arrow.up.to.line.circle.fill")
                    .font(.subheadline.bold())
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 12)
                    .background(SentinelTheme.bgSurface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 12, style: .continuous)
                            .stroke(SentinelTheme.cyan.opacity(0.45), lineWidth: 1)
                    )
                    .foregroundStyle(SentinelTheme.cyan)
            }
            .disabled(uploader.isUploading)

            if uploader.isUploading {
                VStack(alignment: .leading, spacing: 4) {
                    ProgressView(value: uploader.uploadProgress)
                        .tint(SentinelTheme.cyan)
                    Text(uploader.uploadProgressDetail)
                        .font(.caption2.monospaced())
                        .foregroundStyle(.secondary)
                }
            }

            if let feedback = actionFeedback {
                Text(feedback)
                    .font(.caption)
                    .foregroundStyle(feedback.contains("error") || feedback.contains("Invalid") ? SentinelTheme.coral : SentinelTheme.emerald)
            }
        }
        .padding(14)
        .sentinelCard()
    }

    private func sectionHeader(_ title: String, icon: String) -> some View {
        Label(title, systemImage: icon)
            .font(.subheadline.bold())
            .foregroundStyle(.white)
    }

    private func kvRow(_ key: String, _ value: String, mono: Bool = false) -> some View {
        HStack(alignment: .top) {
            Text(key)
                .font(.caption)
                .foregroundStyle(.secondary)
            Spacer(minLength: 12)
            Text(value)
                .font(mono ? .caption2.monospaced() : .caption.weight(.medium))
                .foregroundStyle(.white)
                .multilineTextAlignment(.trailing)
        }
    }
}

private struct ActivityShareSheet: UIViewControllerRepresentable {
    let items: [Any]

    func makeUIViewController(context: Context) -> UIActivityViewController {
        UIActivityViewController(activityItems: items, applicationActivities: nil)
    }

    func updateUIViewController(_ uiViewController: UIActivityViewController, context: Context) {}
}

// MARK: - VisionKit Paper Plan / Garden Plan Scanner Sheet

private struct DocumentPlanScannerSheet: View {
    @Environment(\.dismiss) private var dismiss
    @ObservedObject var uploader: LanUploader
    let studioURLString: String
    let bearerToken: String
    let localPlansDirectory: URL
    let onCompleted: (String) -> Void

    private let categories: [(slug: String, label: String, icon: String)] = [
        ("garden_plan", "Garden Plan", "leaf.fill"),
        ("blueprint", "Floorplan", "ruler.fill"),
        ("panel_schedule", "Panel Schedule", "bolt.fill"),
        ("site_survey", "Site Survey", "map.fill"),
    ]

    @State private var selectedCategory: String = "garden_plan"
    @State private var planTitle: String = "Home Garden Plan"
    @State private var scannedPages: [UIImage] = []
    @State private var importedFileURLs: [URL] = []
    @State private var showCameraScanner: Bool = false
    @State private var showFileImporter: Bool = false
    @State private var statusText: String? = nil
    @State private var isSending: Bool = false

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    Text("Scan paper landscape/garden plans, blueprints, or panel schedules with automatic perspective flattening and send straight to Sentinel Studio.")
                        .font(.caption)
                        .foregroundStyle(SentinelTheme.fgMuted)

                    // Category chips
                    LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible())], spacing: 8) {
                        ForEach(categories, id: \.slug) { cat in
                            let selected = selectedCategory == cat.slug
                            Button {
                                selectedCategory = cat.slug
                                if planTitle.isEmpty || planTitle.hasPrefix("Home ") {
                                    planTitle = "Home \(cat.label)"
                                }
                            } label: {
                                HStack(spacing: 6) {
                                    Image(systemName: cat.icon)
                                        .font(.caption)
                                    Text(cat.label)
                                        .font(.caption.bold())
                                }
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 10)
                                .background(
                                    selected ? SentinelTheme.accent : SentinelTheme.bgSurface,
                                    in: RoundedRectangle(cornerRadius: 12, style: .continuous)
                                )
                                .foregroundStyle(selected ? SentinelTheme.bgPrimary : SentinelTheme.fgPrimary)
                            }
                            .buttonStyle(.plain)
                        }
                    }

                    TextField("Plan title (e.g. Front Yard Garden Plan)", text: $planTitle)
                        .padding(11)
                        .background(SentinelTheme.bgSurface, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                        .foregroundStyle(SentinelTheme.fgBright)

                    HStack(spacing: 10) {
                        Button {
                            showCameraScanner = true
                        } label: {
                            Label(
                                scannedPages.isEmpty ? "Camera Scan" : "Scan More (\(scannedPages.count))",
                                systemImage: "doc.viewfinder.fill"
                            )
                            .font(.subheadline.bold())
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 13)
                            .background(SentinelTheme.aqua, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                            .foregroundStyle(SentinelTheme.bgPrimary)
                        }
                        .buttonStyle(.plain)
                        .disabled(!VNDocumentCameraViewController.isSupported)

                        Button {
                            showFileImporter = true
                        } label: {
                            Label("Upload File/PDF", systemImage: "folder.badge.plus")
                                .font(.subheadline.bold())
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 13)
                                .background(SentinelTheme.bgSurface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                                        .stroke(SentinelTheme.accent.opacity(0.6), lineWidth: 1)
                                )
                                .foregroundStyle(SentinelTheme.fgBright)
                        }
                        .buttonStyle(.plain)
                    }

                    if !importedFileURLs.isEmpty {
                        VStack(alignment: .leading, spacing: 6) {
                            Text("Selected Files (\(importedFileURLs.count))")
                                .font(.caption.bold())
                                .foregroundStyle(SentinelTheme.accent)
                            ForEach(importedFileURLs, id: \.self) { f in
                                HStack(spacing: 6) {
                                    Image(systemName: "doc.fill")
                                        .font(.caption)
                                        .foregroundStyle(SentinelTheme.aqua)
                                    Text(f.lastPathComponent)
                                        .font(.caption2.monospaced())
                                        .foregroundStyle(SentinelTheme.fgPrimary)
                                        .lineLimit(1)
                                    Spacer()
                                }
                            }
                        }
                        .padding(10)
                        .sentinelCard(highlight: SentinelTheme.accent)
                    }

                    if !scannedPages.isEmpty || !importedFileURLs.isEmpty {
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 10) {
                                ForEach(Array(scannedPages.enumerated()), id: \.offset) { idx, img in
                                    VStack(spacing: 4) {
                                        Image(uiImage: img)
                                            .resizable()
                                            .scaledToFill()
                                            .frame(width: 96, height: 124)
                                            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                                            .overlay(
                                                RoundedRectangle(cornerRadius: 10, style: .continuous)
                                                    .stroke(SentinelTheme.borderSubtle, lineWidth: 1)
                                            )
                                        Text("Page \(idx + 1)")
                                            .font(.caption2.monospaced())
                                            .foregroundStyle(SentinelTheme.fgMuted)
                                    }
                                }
                            }
                        }

                        Button {
                            saveAndUploadPages()
                        } label: {
                            HStack(spacing: 8) {
                                if isSending {
                                    ProgressView().controlSize(.small).tint(SentinelTheme.bgPrimary)
                                } else {
                                    Image(systemName: "arrow.up.doc.fill")
                                }
                                Text(isSending ? "Sending to Studio…" : "Save & Send \(scannedPages.count + importedFileURLs.count) Item\(scannedPages.count + importedFileURLs.count == 1 ? "" : "s") to Studio")
                                    .font(.subheadline.bold())
                            }
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 13)
                            .background(SentinelTheme.green, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                            .foregroundStyle(SentinelTheme.bgPrimary)
                        }
                        .buttonStyle(.plain)
                        .disabled(isSending)
                    }

                    if let statusText {
                        Text(statusText)
                            .font(.caption)
                            .foregroundStyle(SentinelTheme.fgPrimary)
                    }
                }
                .padding(16)
            }
            .background(SentinelTheme.bgPrimary.ignoresSafeArea())
            .navigationTitle("Scan Paper Plan")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close") { dismiss() }
                        .foregroundStyle(SentinelTheme.accent)
                }
            }
            .fullScreenCover(isPresented: $showCameraScanner) {
                VisionKitDocumentCameraRepresentable(
                    onScanPages: { pages in
                        scannedPages.append(contentsOf: pages)
                        showCameraScanner = false
                    },
                    onCancel: {
                        showCameraScanner = false
                    }
                )
                .ignoresSafeArea()
            }
            .fileImporter(
                isPresented: $showFileImporter,
                allowedContentTypes: [.pdf, .image, .png, .jpeg],
                allowsMultipleSelection: true
            ) { result in
                if case .success(let urls) = result {
                    for u in urls {
                        let access = u.startAccessingSecurityScopedResource()
                        defer { if access { u.stopAccessingSecurityScopedResource() } }
                        let dest = FileManager.default.temporaryDirectory.appendingPathComponent(u.lastPathComponent)
                        try? FileManager.default.removeItem(at: dest)
                        if (try? FileManager.default.copyItem(at: u, to: dest)) != nil {
                            importedFileURLs.append(dest)
                        }
                    }
                }
            }
        }
    }

    private func saveAndUploadPages() {
        isSending = true
        statusText = "Preparing scans & blueprints…"
        let pages = scannedPages
        let files = importedFileURLs
        let title = planTitle
        let cat = selectedCategory
        let baseURL = URL(string: studioURLString.trimmingCharacters(in: .whitespacesAndNewlines))
        let tok = bearerToken.trimmingCharacters(in: .whitespacesAndNewlines)

        Task {
            let jpegDatas: [Data] = await Task.detached(priority: .userInitiated) {
                pages.compactMap { $0.jpegData(compressionQuality: 0.90) }
            }.value
            do {
                var totalLocal = 0
                var totalUp = 0
                if !jpegDatas.isEmpty {
                    let res = try await uploader.uploadScannedDocument(
                        jpegPages: jpegDatas,
                        title: title,
                        category: cat,
                        localPlansDirectory: localPlansDirectory,
                        sentinelBaseURL: baseURL,
                        bearerToken: tok.isEmpty ? nil : tok
                    )
                    totalLocal += res.savedLocalCount
                    totalUp += res.uploadedCount
                }
                if !files.isEmpty {
                    let res = try await uploader.uploadBlueprintFiles(
                        fileURLs: files,
                        category: cat,
                        localPlansDirectory: localPlansDirectory,
                        sentinelBaseURL: baseURL,
                        bearerToken: tok.isEmpty ? nil : tok
                    )
                    totalLocal += res.savedLocalCount
                    totalUp += res.uploadedCount
                }
                let msg = totalUp > 0
                    ? "Sent \(totalUp) plan/blueprint file(s) to Sentinel Studio!"
                    : "Saved \(totalLocal) file(s) locally (Studio offline)"
                isSending = false
                onCompleted(msg)
                dismiss()
            } catch {
                isSending = false
                statusText = "Saved locally — upload error: \(error.localizedDescription)"
            }
        }
    }
}

private struct VisionKitDocumentCameraRepresentable: UIViewControllerRepresentable {
    let onScanPages: ([UIImage]) -> Void
    let onCancel: () -> Void

    func makeCoordinator() -> Coordinator {
        Coordinator(onScanPages: onScanPages, onCancel: onCancel)
    }

    func makeUIViewController(context: Context) -> VNDocumentCameraViewController {
        let vc = VNDocumentCameraViewController()
        vc.delegate = context.coordinator
        return vc
    }

    func updateUIViewController(_ uiViewController: VNDocumentCameraViewController, context: Context) {}

    final class Coordinator: NSObject, VNDocumentCameraViewControllerDelegate {
        let onScanPages: ([UIImage]) -> Void
        let onCancel: () -> Void

        init(onScanPages: @escaping ([UIImage]) -> Void, onCancel: @escaping () -> Void) {
            self.onScanPages = onScanPages
            self.onCancel = onCancel
        }

        func documentCameraViewController(
            _ controller: VNDocumentCameraViewController,
            didFinishWith scan: VNDocumentCameraScan
        ) {
            var imgs: [UIImage] = []
            for i in 0..<scan.pageCount {
                imgs.append(scan.imageOfPage(at: i))
            }
            onScanPages(imgs)
        }

        func documentCameraViewControllerDidCancel(_ controller: VNDocumentCameraViewController) {
            onCancel()
        }

        func documentCameraViewController(
            _ controller: VNDocumentCameraViewController,
            didFailWithError error: Error
        ) {
            onCancel()
        }
    }
}
