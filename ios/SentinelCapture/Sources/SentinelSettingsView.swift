import AVFoundation
import SwiftUI
import UIKit

// MARK: - Inherited Studio Settings Payload (GET /api/v1/capture/settings)

public struct StudioSyncedRoom: Codable, Identifiable, Hashable, Sendable {
    public let id: String
    public let title: String
    public let slug: String
    public let zone: String
}

public struct StudioCaptureSettingsResponse: Codable, Sendable {
    public let studioName: String
    public let activeHouseId: String?
    public let activeHouseName: String?
    public let activeHouseAddress: String?
    public let themeId: String
    public let themeName: String?
    public let autoUpload: Bool
    public let rooms: [StudioSyncedRoom]

    enum CodingKeys: String, CodingKey {
        case studioName = "studio_name"
        case activeHouseId = "active_house_id"
        case activeHouseName = "active_house_name"
        case activeHouseAddress = "active_house_address"
        case themeId = "theme_id"
        case themeName = "theme_name"
        case autoUpload = "auto_upload"
        case rooms
    }
}

// MARK: - Studio Pairing & Settings Inheritance Manager

@MainActor
public final class StudioPairingManager: ObservableObject {
    public static let shared = StudioPairingManager()

    private static let urlKey = "sentinelStudioBaseURL"
    private static let pairedNameKey = "sentinelPairedStudioName"
    private static let pairedProjectKey = "sentinelPairedProjectLabel"
    private static let inheritKey = "sentinelInheritMacSettings"
    private static let autoUploadKey = "sentinelAutoUploadAfterScan"
    private static let hapticsKey = "sentinelHapticsEnabled"
    private static let lastSyncKey = "sentinelLastStudioSyncEpoch"

    @Published public var studioURLString: String {
        didSet { UserDefaults.standard.set(studioURLString, forKey: Self.urlKey) }
    }
    @Published public var pairedStudioName: String {
        didSet { UserDefaults.standard.set(pairedStudioName, forKey: Self.pairedNameKey) }
    }
    @Published public var pairedProjectLabel: String {
        didSet { UserDefaults.standard.set(pairedProjectLabel, forKey: Self.pairedProjectKey) }
    }
    @Published public var inheritMacSettings: Bool {
        didSet { UserDefaults.standard.set(inheritMacSettings, forKey: Self.inheritKey) }
    }
    @Published public var autoUploadAfterScan: Bool {
        didSet { UserDefaults.standard.set(autoUploadAfterScan, forKey: Self.autoUploadKey) }
    }
    @Published public var hapticsEnabled: Bool {
        didSet { UserDefaults.standard.set(hapticsEnabled, forKey: Self.hapticsKey) }
    }

    @Published public private(set) var isSyncing: Bool = false
    @Published public private(set) var isReachable: Bool = false
    @Published public private(set) var lastSyncDate: Date? = nil
    @Published public private(set) var syncMessage: String? = nil
    @Published public private(set) var syncedRooms: [StudioSyncedRoom] = []

    public var isPaired: Bool {
        !pairedStudioName.isEmpty && !studioURLString.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private init() {
        let d = UserDefaults.standard
        self.studioURLString = d.string(forKey: Self.urlKey) ?? "http://sentinel-studio.local:8765"
        self.pairedStudioName = d.string(forKey: Self.pairedNameKey) ?? ""
        self.pairedProjectLabel = d.string(forKey: Self.pairedProjectKey) ?? ""
        self.inheritMacSettings = d.object(forKey: Self.inheritKey) == nil ? true : d.bool(forKey: Self.inheritKey)
        self.autoUploadAfterScan = d.object(forKey: Self.autoUploadKey) == nil ? true : d.bool(forKey: Self.autoUploadKey)
        self.hapticsEnabled = d.object(forKey: Self.hapticsKey) == nil ? true : d.bool(forKey: Self.hapticsKey)
        let epoch = d.double(forKey: Self.lastSyncKey)
        if epoch > 0 {
            self.lastSyncDate = Date(timeIntervalSince1970: epoch)
        }
    }

    public func triggerSelectionHaptic() {
        guard hapticsEnabled else { return }
        UISelectionFeedbackGenerator().selectionChanged()
    }

    public func triggerImpactHaptic(_ style: UIImpactFeedbackGenerator.FeedbackStyle = .light) {
        guard hapticsEnabled else { return }
        UIImpactFeedbackGenerator(style: style).impactOccurred()
    }

    public func triggerNotificationHaptic(_ type: UINotificationFeedbackGenerator.FeedbackType) {
        guard hapticsEnabled else { return }
        UINotificationFeedbackGenerator().notificationOccurred(type)
    }

    /// Parses a scanned `sentinel://pair?url=...&theme=...&project=...` QR code (or raw URL)
    /// and immediately pulls live settings from Sentinel Studio.
    public func handleScannedQRCode(_ rawPayload: String) async -> Bool {
        let trimmed = rawPayload.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return false }

        var parsedURL: String? = nil
        var qrThemeId: String? = nil
        var qrProject: String? = nil

        if let comps = URLComponents(string: trimmed), comps.scheme?.lowercased() == "sentinel" {
            let items = comps.queryItems ?? []
            parsedURL = items.first(where: { $0.name == "url" })?.value
            qrThemeId = items.first(where: { $0.name == "theme" })?.value
            qrProject = items.first(where: { $0.name == "project" })?.value
        } else if trimmed.lowercased().hasPrefix("http://") || trimmed.lowercased().hasPrefix("https://") {
            parsedURL = trimmed
        }

        guard let targetURL = parsedURL?.trimmingCharacters(in: .whitespacesAndNewlines),
              URL(string: targetURL) != nil else {
            syncMessage = "Unrecognized QR code — scan the code in Sentinel Studio › Capture"
            triggerNotificationHaptic(.error)
            return false
        }

        studioURLString = targetURL
        if let qrProject, !qrProject.isEmpty {
            pairedProjectLabel = qrProject
        }
        if inheritMacSettings, let qrThemeId, !qrThemeId.isEmpty {
            SentinelThemeManager.shared.select(SentinelPalette.byId(qrThemeId))
        }
        if pairedStudioName.isEmpty {
            pairedStudioName = "Sentinel Studio"
        }

        let synced = await syncFromMac()
        if synced {
            triggerNotificationHaptic(.success)
        } else {
            // Even if Mac was temporarily sleeping, QR URL & theme were applied immediately
            syncMessage = "Paired URL saved (\(targetURL)). Connect to same Wi-Fi to sync."
            triggerNotificationHaptic(.warning)
        }
        return true
    }

    public func syncFromMacIfPaired() async {
        guard isPaired || !studioURLString.isEmpty else { return }
        _ = await syncFromMac()
    }

    /// Polls `GET /api/v1/capture/settings` from Sentinel Studio and applies inherited theme,
    /// auto-upload preference, and live room roster.
    @discardableResult
    public func syncFromMac() async -> Bool {
        let base = studioURLString.trimmingCharacters(in: .whitespacesAndNewlines).trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        guard let endpoint = URL(string: "\(base)/api/v1/capture/settings") else {
            syncMessage = "Invalid Studio URL"
            isReachable = false
            return false
        }

        isSyncing = true
        defer { isSyncing = false }

        var req = URLRequest(url: endpoint)
        req.timeoutInterval = 3.5

        do {
            let (data, resp) = try await URLSession.shared.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
                isReachable = false
                syncMessage = "Mac Studio not reachable at \(base)"
                return false
            }
            let decoded = try JSONDecoder().decode(StudioCaptureSettingsResponse.self, from: data)
            isReachable = true
            pairedStudioName = decoded.studioName
            if let houseName = decoded.activeHouseName, !houseName.isEmpty {
                let addr = decoded.activeHouseAddress?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
                pairedProjectLabel = addr.isEmpty ? houseName : "\(houseName) · \(addr)"
            }
            syncedRooms = decoded.rooms

            if inheritMacSettings {
                SentinelThemeManager.shared.select(SentinelPalette.byId(decoded.themeId))
                autoUploadAfterScan = decoded.autoUpload
            }

            let now = Date()
            lastSyncDate = now
            UserDefaults.standard.set(now.timeIntervalSince1970, forKey: Self.lastSyncKey)
            let themeLabel = decoded.themeName ?? decoded.themeId
            syncMessage = "Synced · \(themeLabel) · \(decoded.rooms.count) rooms"
            return true
        } catch {
            isReachable = false
            syncMessage = "Could not reach Mac Studio on LAN"
            return false
        }
    }

    public func unpair() {
        pairedStudioName = ""
        pairedProjectLabel = ""
        isReachable = false
        syncedRooms = []
        syncMessage = "Unpaired from Mac Studio"
    }
}

// MARK: - Homeberry-Style Grouped Settings Row Component

private struct SentinelSettingsRow: View {
    let title: String
    let detail: String?
    let symbol: String
    let tint: Color
    var statusDot: Color? = nil

    var body: some View {
        HStack(spacing: 12) {
            ZStack {
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .fill(tint.opacity(0.16))
                    .frame(width: 32, height: 32)
                Image(systemName: symbol)
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(tint)
            }

            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(title)
                        .font(.system(size: 15, weight: .medium))
                        .foregroundStyle(SentinelTheme.fgBright)
                    if let statusDot {
                        Circle()
                            .fill(statusDot)
                            .frame(width: 7, height: 7)
                    }
                }
                if let detail, !detail.isEmpty {
                    Text(detail)
                        .font(.caption)
                        .foregroundStyle(SentinelTheme.fgMuted)
                        .lineLimit(2)
                }
            }
        }
        .padding(.vertical, 2)
    }
}

// MARK: - Homeberry-Style Settings Screen

public struct SentinelSettingsView: View {
    @Environment(\.dismiss) private var dismiss
    @ObservedObject var packageStore: PackageStore
    @ObservedObject private var pairing = StudioPairingManager.shared
    @ObservedObject private var storage = SentinelStorageManager.shared
    @ObservedObject private var themeManager = SentinelThemeManager.shared

    var onPrepareForCameraModal: (() -> Void)? = nil

    @State private var showQRScanner: Bool = false
    @State private var showFieldGuide: Bool = false

    public init(
        packageStore: PackageStore,
        onPrepareForCameraModal: (() -> Void)? = nil
    ) {
        self.packageStore = packageStore
        self.onPrepareForCameraModal = onPrepareForCameraModal
    }

    public var body: some View {
        NavigationStack {
            Form {
                // Hero Mac Pairing Card (Homeberry-style top section)
                Section {
                    VStack(alignment: .leading, spacing: 14) {
                        HStack(spacing: 12) {
                            ZStack {
                                RoundedRectangle(cornerRadius: 12, style: .continuous)
                                    .fill(SentinelTheme.accent.opacity(0.16))
                                    .frame(width: 46, height: 46)
                                Image(systemName: pairing.isReachable ? "macbook.and.iphone" : "qrcode.viewfinder")
                                    .font(.system(size: 20, weight: .semibold))
                                    .foregroundStyle(SentinelTheme.accent)
                            }

                            VStack(alignment: .leading, spacing: 3) {
                                HStack(spacing: 6) {
                                    Text(pairing.isPaired ? pairing.pairedStudioName : "Pair with Sentinel Studio")
                                        .font(.system(size: 16, weight: .semibold))
                                        .foregroundStyle(SentinelTheme.fgBright)
                                    if pairing.isPaired {
                                        Circle()
                                            .fill(pairing.isReachable ? SentinelTheme.green : SentinelTheme.yellow)
                                            .frame(width: 7, height: 7)
                                    }
                                }
                                Text(
                                    pairing.isPaired
                                        ? (pairing.syncMessage ?? pairing.studioURLString)
                                        : "Scan the QR code in Sentinel Studio › Capture to sync theme, rooms, and Wi-Fi upload."
                                )
                                .font(.caption)
                                .foregroundStyle(SentinelTheme.fgMuted)
                                .lineLimit(2)
                            }
                        }

                        HStack(spacing: 10) {
                            Button {
                                pairing.triggerImpactHaptic(.light)
                                onPrepareForCameraModal?()
                                showQRScanner = true
                            } label: {
                                Label(
                                    pairing.isPaired ? "Scan New QR" : "Scan Mac QR Code",
                                    systemImage: "qrcode.viewfinder"
                                )
                                .font(.system(size: 14, weight: .semibold))
                                .frame(maxWidth: .infinity)
                                .frame(height: 40)
                                .background(SentinelTheme.accent, in: Capsule())
                                .foregroundStyle(SentinelTheme.bgPrimary)
                            }
                            .buttonStyle(.plain)

                            if pairing.isPaired {
                                Button {
                                    pairing.triggerImpactHaptic(.light)
                                    Task { _ = await pairing.syncFromMac() }
                                } label: {
                                    Group {
                                        if pairing.isSyncing {
                                            ProgressView()
                                                .controlSize(.small)
                                                .tint(SentinelTheme.fgBright)
                                        } else {
                                            Image(systemName: "arrow.triangle.2.circlepath")
                                                .font(.system(size: 14, weight: .semibold))
                                        }
                                    }
                                    .foregroundStyle(SentinelTheme.fgBright)
                                    .frame(width: 44, height: 40)
                                    .background(SentinelTheme.bgSurface, in: Capsule())
                                }
                                .buttonStyle(.plain)
                                .disabled(pairing.isSyncing)
                            }
                        }
                    }
                    .padding(.vertical, 4)
                }
                .listRowBackground(SentinelTheme.bgElevated)

                // Section: Studio & Sync
                Section("Studio & Storage") {
                    Toggle(isOn: $pairing.inheritMacSettings) {
                        SentinelSettingsRow(
                            title: "Inherit Mac Settings",
                            detail: "Sync theme, rooms & upload rules from Sentinel Studio",
                            symbol: "arrow.down.circle.fill",
                            tint: SentinelTheme.accent
                        )
                    }
                    .tint(SentinelTheme.accent)
                    .onChange(of: pairing.inheritMacSettings) { _, enabled in
                        if enabled {
                            Task { _ = await pairing.syncFromMac() }
                        }
                    }

                    Toggle(isOn: $pairing.autoUploadAfterScan) {
                        SentinelSettingsRow(
                            title: "Auto-Upload Scans",
                            detail: "Send finished scans to Mac over home Wi-Fi",
                            symbol: "wifi",
                            tint: SentinelTheme.aqua
                        )
                    }
                    .tint(SentinelTheme.accent)

                    NavigationLink {
                        SentinelStorageInlineScreen(packageStore: packageStore)
                    } label: {
                        SentinelSettingsRow(
                            title: "Storage Location",
                            detail: storage.activeLocationSummary,
                            symbol: storage.shortBadgeIcon,
                            tint: SentinelTheme.blue,
                            statusDot: storage.mode == .onDevice ? nil : SentinelTheme.green
                        )
                    }

                    HStack(spacing: 12) {
                        ZStack {
                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                .fill(SentinelTheme.fgMuted.opacity(0.16))
                                .frame(width: 32, height: 32)
                            Image(systemName: "network")
                                .font(.system(size: 14, weight: .semibold))
                                .foregroundStyle(SentinelTheme.fgMuted)
                        }
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Studio LAN URL")
                                .font(.caption2)
                                .foregroundStyle(SentinelTheme.fgMuted)
                            TextField("http://sentinel-studio.local:8765", text: $pairing.studioURLString)
                                .keyboardType(.URL)
                                .autocorrectionDisabled()
                                .textInputAutocapitalization(.never)
                                .font(.system(size: 13, design: .monospaced))
                                .foregroundStyle(SentinelTheme.fgBright)
                        }
                    }
                    .padding(.vertical, 2)
                }
                .listRowBackground(SentinelTheme.bgElevated)

                // Section: Personalize & Controls (Homeberry-style)
                Section("Personalize & Controls") {
                    NavigationLink {
                        SentinelAppearanceScreen()
                    } label: {
                        HStack(spacing: 10) {
                            SentinelSettingsRow(
                                title: "Appearance & Themes",
                                detail: pairing.inheritMacSettings
                                    ? "\(themeManager.active.name) · Following Mac"
                                    : themeManager.active.name,
                                symbol: "paintpalette.fill",
                                tint: SentinelTheme.accent
                            )
                            Spacer()
                            HStack(spacing: 4) {
                                Circle().fill(SentinelTheme.accent).frame(width: 9, height: 9)
                                Circle().fill(SentinelTheme.aqua).frame(width: 9, height: 9)
                                Circle().fill(SentinelTheme.green).frame(width: 9, height: 9)
                            }
                        }
                    }

                    Toggle(isOn: $pairing.hapticsEnabled) {
                        SentinelSettingsRow(
                            title: "Haptics",
                            detail: "Subtle tactile feedback on shutter & mode switch",
                            symbol: "hand.tap.fill",
                            tint: SentinelTheme.green
                        )
                    }
                    .tint(SentinelTheme.accent)
                }
                .listRowBackground(SentinelTheme.bgElevated)

                // Section: Help & About
                Section {
                    Button {
                        showFieldGuide = true
                    } label: {
                        SentinelSettingsRow(
                            title: "Capture Field Guide",
                            detail: "Tips for rooms, 3D objects & exterior walks",
                            symbol: "book.pages.fill",
                            tint: SentinelTheme.yellow
                        )
                    }
                    .buttonStyle(.plain)

                    if pairing.isPaired {
                        Button(role: .destructive) {
                            pairing.unpair()
                        } label: {
                            SentinelSettingsRow(
                                title: "Disconnect Mac Studio",
                                detail: "Keep local scans, clear paired Mac link",
                                symbol: "link.badge.plus",
                                tint: SentinelTheme.red
                            )
                        }
                    }
                } footer: {
                    Text("Sentinel Capture 0.6.0 · M.F. Miller Supply Co.\n\(packageStore.packages.count) saved scans · \(packageStore.totalStorageFormatted)")
                        .font(.caption2)
                        .foregroundStyle(SentinelTheme.fgMuted)
                        .padding(.top, 6)
                }
                .listRowBackground(SentinelTheme.bgElevated)
            }
            .formStyle(.grouped)
            .scrollContentBackground(.hidden)
            .background(SentinelTheme.bgPrimary.ignoresSafeArea())
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                        .fontWeight(.semibold)
                        .foregroundStyle(SentinelTheme.accent)
                }
            }
            .fullScreenCover(isPresented: $showQRScanner) {
                StudioQRCodeScannerView { payload in
                    showQRScanner = false
                    Task {
                        _ = await pairing.handleScannedQRCode(payload)
                    }
                } onCancel: {
                    showQRScanner = false
                }
            }
            .sheet(isPresented: $showFieldGuide) {
                FieldGuideView()
                    .presentationDetents([.large])
                    .presentationBackground(SentinelTheme.bgPrimary)
            }
            .task {
                if pairing.isPaired {
                    _ = await pairing.syncFromMac()
                }
            }
        }
    }
}

// MARK: - Homeberry-Inspired Appearance & Theme Picker Screen

private struct SentinelAppearanceScreen: View {
    @ObservedObject private var themeManager = SentinelThemeManager.shared
    @ObservedObject private var pairing = StudioPairingManager.shared

    var body: some View {
        Form {
            // Live Theme Preview Card
            Section {
                VStack(alignment: .leading, spacing: 10) {
                    HStack {
                        HStack(spacing: 6) {
                            Circle().fill(SentinelTheme.accent).frame(width: 8, height: 8)
                            Text("Sentinel Capture")
                                .font(.system(size: 13, weight: .semibold))
                                .foregroundStyle(SentinelTheme.fgBright)
                        }
                        Spacer()
                        Text(themeManager.active.name)
                            .font(.system(size: 11, weight: .medium, design: .monospaced))
                            .foregroundStyle(SentinelTheme.fgMuted)
                    }

                    HStack(spacing: 8) {
                        Text("Main Bath · 1st Floor")
                            .font(.system(size: 12, weight: .medium))
                            .foregroundStyle(SentinelTheme.fgBright)
                            .padding(.horizontal, 12)
                            .frame(height: 32)
                            .background(SentinelTheme.bgSurface, in: Capsule())
                        Spacer()
                        Text("Scan")
                            .font(.system(size: 12, weight: .semibold))
                            .foregroundStyle(SentinelTheme.bgPrimary)
                            .padding(.horizontal, 16)
                            .frame(height: 32)
                            .background(SentinelTheme.accent, in: Capsule())
                    }
                }
                .padding(.vertical, 6)
            }
            .listRowBackground(SentinelTheme.bgElevated)

            Section {
                Toggle(isOn: $pairing.inheritMacSettings) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Follow Mac Studio Theme")
                            .font(.system(size: 15, weight: .medium))
                            .foregroundStyle(SentinelTheme.fgBright)
                        Text("Automatically match Sentinel Studio whenever synced on Wi-Fi.")
                            .font(.caption)
                            .foregroundStyle(SentinelTheme.fgMuted)
                    }
                }
                .tint(SentinelTheme.accent)
            }
            .listRowBackground(SentinelTheme.bgElevated)

            Section("Palettes") {
                ForEach(SentinelPalette.all) { pal in
                    let isSelected = (themeManager.active.id == pal.id)
                    Button {
                        pairing.triggerSelectionHaptic()
                        withAnimation(.easeInOut(duration: 0.18)) {
                            themeManager.select(pal)
                        }
                    } label: {
                        HStack(spacing: 12) {
                            // Mini palette swatch tile
                            HStack(spacing: 0) {
                                paletteColor(pal.bg0H)
                                paletteColor(pal.bg1)
                                paletteColor(pal.accent)
                            }
                            .frame(width: 36, height: 24)
                            .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: 6, style: .continuous)
                                    .stroke(Color.white.opacity(0.14), lineWidth: 0.75)
                            )

                            VStack(alignment: .leading, spacing: 2) {
                                Text(pal.name)
                                    .font(.system(size: 15, weight: isSelected ? .semibold : .regular))
                                    .foregroundStyle(SentinelTheme.fgBright)
                                Text(pal.id)
                                    .font(.caption2.monospaced())
                                    .foregroundStyle(SentinelTheme.fgMuted)
                            }

                            Spacer()

                            if isSelected {
                                Image(systemName: "checkmark.circle.fill")
                                    .font(.system(size: 16))
                                    .foregroundStyle(SentinelTheme.accent)
                            }
                        }
                        .padding(.vertical, 2)
                    }
                    .buttonStyle(.plain)
                }
            }
            .listRowBackground(SentinelTheme.bgElevated)
        }
        .formStyle(.grouped)
        .scrollContentBackground(.hidden)
        .background(SentinelTheme.bgPrimary.ignoresSafeArea())
        .navigationTitle("Appearance")
        .navigationBarTitleDisplayMode(.inline)
    }

    private func paletteColor(_ hex: UInt32) -> Color {
        Color(
            red: Double((hex >> 16) & 0xFF) / 255.0,
            green: Double((hex >> 8) & 0xFF) / 255.0,
            blue: Double(hex & 0xFF) / 255.0
        )
    }
}

// MARK: - Inline Push Screen for Storage Location inside Settings

private struct SentinelStorageInlineScreen: View {
    @ObservedObject var packageStore: PackageStore
    @ObservedObject private var storage = SentinelStorageManager.shared

    @State private var showFolderPicker: Bool = false
    @State private var pickerError: String? = nil
    @State private var localMigratableCount: Int = 0

    var body: some View {
        Form {
            Section {
                Button {
                    if storage.iCloudAvailable {
                        storage.selectMode(.iCloudDrive)
                        packageStore.refresh()
                        localMigratableCount = storage.countLocalDevicePackages()
                    } else {
                        showFolderPicker = true
                    }
                } label: {
                    HStack {
                        SentinelSettingsRow(
                            title: "iCloud Drive",
                            detail: storage.iCloudAvailable
                                ? "iCloud Drive › Sentinel Capture"
                                : (storage.isCustomFolderInICloud
                                    ? storage.activeLocationSummary
                                    : "Pick any folder in iCloud Drive to sync across devices"),
                            symbol: "icloud.fill",
                            tint: SentinelTheme.blue
                        )
                        Spacer()
                        if storage.mode == .iCloudDrive || (storage.mode == .customFolder && storage.isCustomFolderInICloud) {
                            Image(systemName: "checkmark")
                                .font(.system(size: 13, weight: .semibold))
                                .foregroundStyle(SentinelTheme.accent)
                        }
                    }
                }
                .buttonStyle(.plain)

                Button {
                    storage.selectMode(.onDevice)
                    packageStore.refresh()
                    localMigratableCount = storage.countLocalDevicePackages()
                } label: {
                    HStack {
                        SentinelSettingsRow(
                            title: "On My iPhone",
                            detail: "Files › On My iPhone › Sentinel Capture",
                            symbol: "iphone",
                            tint: SentinelTheme.fgMuted
                        )
                        Spacer()
                        if storage.mode == .onDevice {
                            Image(systemName: "checkmark")
                                .font(.system(size: 13, weight: .semibold))
                                .foregroundStyle(SentinelTheme.accent)
                        }
                    }
                }
                .buttonStyle(.plain)

                Button {
                    showFolderPicker = true
                } label: {
                    HStack {
                        SentinelSettingsRow(
                            title: (storage.customFolderURL != nil && !storage.isCustomFolderInICloud)
                                ? "Folder: \(storage.customFolderDisplayName)"
                                : "Choose Custom Folder…",
                            detail: "Any folder in Files, iCloud Drive, or USB-C SSD",
                            symbol: "folder.fill",
                            tint: SentinelTheme.accent
                        )
                        Spacer()
                        if storage.mode == .customFolder && !storage.isCustomFolderInICloud {
                            Image(systemName: "checkmark")
                                .font(.system(size: 13, weight: .semibold))
                                .foregroundStyle(SentinelTheme.accent)
                        } else {
                            Image(systemName: "chevron.right")
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(SentinelTheme.fgMuted)
                        }
                    }
                }
                .buttonStyle(.plain)
            } header: {
                Text("Destination")
            } footer: {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Active: \(storage.activeLocationSummary)")
                    if let note = storage.statusNote {
                        Text(note).foregroundStyle(SentinelTheme.green)
                    }
                    if let err = pickerError {
                        Text(err).foregroundStyle(SentinelTheme.red)
                    }
                }
            }
            .listRowBackground(SentinelTheme.bgElevated)

            if localMigratableCount > 0 && storage.mode != .onDevice {
                Section {
                    Button {
                        Task {
                            _ = await storage.migrateLocalPackagesToActiveDestination()
                            packageStore.refresh()
                            localMigratableCount = storage.countLocalDevicePackages()
                        }
                    } label: {
                        HStack(spacing: 10) {
                            if storage.isMigrating {
                                ProgressView().controlSize(.small).tint(SentinelTheme.accent)
                            } else {
                                Image(systemName: "arrow.up.forward.app.fill")
                                    .foregroundStyle(SentinelTheme.accent)
                            }
                            Text("Move \(localMigratableCount) Local Scan\(localMigratableCount == 1 ? "" : "s") to \(storage.shortBadgeLabel)")
                                .font(.system(size: 14, weight: .medium))
                                .foregroundStyle(SentinelTheme.fgBright)
                        }
                    }
                    .disabled(storage.isMigrating)
                }
                .listRowBackground(SentinelTheme.bgElevated)
            }
        }
        .formStyle(.grouped)
        .scrollContentBackground(.hidden)
        .background(SentinelTheme.bgPrimary.ignoresSafeArea())
        .navigationTitle("Storage Location")
        .navigationBarTitleDisplayMode(.inline)
        .onAppear {
            storage.refreshCloudAvailability()
            localMigratableCount = storage.countLocalDevicePackages()
        }
        .fileImporter(
            isPresented: $showFolderPicker,
            allowedContentTypes: [.folder],
            allowsMultipleSelection: false
        ) { result in
            pickerError = nil
            switch result {
            case .success(let urls):
                guard let picked = urls.first else { return }
                do {
                    try storage.setCustomFolder(url: picked)
                    packageStore.refresh()
                    localMigratableCount = storage.countLocalDevicePackages()
                } catch {
                    pickerError = "Could not save folder access: \(error.localizedDescription)"
                }
            case .failure(let error):
                pickerError = error.localizedDescription
            }
        }
    }
}

// MARK: - Native AVFoundation QR Code Scanner Sheet (Zero ARKit Collision!)

public struct StudioQRCodeScannerView: View {
    public let onScanned: (String) -> Void
    public let onCancel: () -> Void

    @State private var cameraReady: Bool = false

    public init(onScanned: @escaping (String) -> Void, onCancel: @escaping () -> Void) {
        self.onScanned = onScanned
        self.onCancel = onCancel
    }

    public var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()

            if cameraReady {
                QRScannerCameraRepresentable(onScanned: onScanned)
                    .ignoresSafeArea()
            }

            // Clean centered viewfinder brackets
            VStack(spacing: 18) {
                Spacer()

                RoundedRectangle(cornerRadius: 24, style: .continuous)
                    .stroke(SentinelTheme.accent, lineWidth: 2.5)
                    .frame(width: 240, height: 240)
                    .shadow(color: .black.opacity(0.6), radius: 10)

                Text("Point at the QR code in Sentinel Studio › Capture")
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(SentinelTheme.fgBright)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 8)
                    .sentinelHudPill()

                Spacer()

                Button(action: onCancel) {
                    Text("Cancel")
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(SentinelTheme.fgBright)
                        .padding(.horizontal, 28)
                        .frame(height: 44)
                        .sentinelLiquidGlassCapsule()
                }
                .buttonStyle(.plain)
                .padding(.bottom, 26)
            }
        }
        .task {
            // Brief handoff delay so any background ARKit/RoomPlan session has fully released camera hardware
            try? await Task.sleep(nanoseconds: 350_000_000)
            cameraReady = true
        }
    }
}

private struct QRScannerCameraRepresentable: UIViewControllerRepresentable {
    let onScanned: (String) -> Void

    func makeUIViewController(context: Context) -> QRScannerViewController {
        let vc = QRScannerViewController()
        vc.onScanned = onScanned
        return vc
    }

    func updateUIViewController(_ uiViewController: QRScannerViewController, context: Context) {}
}

private final class QRScannerViewController: UIViewController, AVCaptureMetadataOutputObjectsDelegate {
    var onScanned: ((String) -> Void)?
    private let captureSession = AVCaptureSession()
    private var previewLayer: AVCaptureVideoPreviewLayer?
    private var didDeliverResult = false

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black

        guard let device = AVCaptureDevice.default(for: .video),
              let input = try? AVCaptureDeviceInput(device: device),
              captureSession.canAddInput(input) else {
            return
        }
        captureSession.addInput(input)

        let metadataOutput = AVCaptureMetadataOutput()
        if captureSession.canAddOutput(metadataOutput) {
            captureSession.addOutput(metadataOutput)
            metadataOutput.setMetadataObjectsDelegate(self, queue: .main)
            metadataOutput.metadataObjectTypes = [.qr]
        }

        let layer = AVCaptureVideoPreviewLayer(session: captureSession)
        layer.videoGravity = .resizeAspectFill
        layer.frame = view.bounds
        view.layer.addSublayer(layer)
        self.previewLayer = layer

        let session = captureSession
        DispatchQueue.global(qos: .userInitiated).async {
            session.startRunning()
        }
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        previewLayer?.frame = view.bounds
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        let session = captureSession
        DispatchQueue.global(qos: .userInitiated).async {
            if session.isRunning {
                session.stopRunning()
            }
        }
    }

    nonisolated func metadataOutput(
        _ output: AVCaptureMetadataOutput,
        didOutput metadataObjects: [AVMetadataObject],
        from connection: AVCaptureConnection
    ) {
        guard let obj = metadataObjects.first as? AVMetadataMachineReadableCodeObject,
              let value = obj.stringValue else {
            return
        }
        Task { @MainActor [weak self] in
            guard let self, !self.didDeliverResult else { return }
            self.didDeliverResult = true
            let session = self.captureSession
            DispatchQueue.global(qos: .userInitiated).async {
                session.stopRunning()
            }
            self.onScanned?(value)
        }
    }
}
