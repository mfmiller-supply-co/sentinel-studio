import Foundation
import SwiftUI
import UniformTypeIdentifiers

/// Where Sentinel Capture saves and reads `.scpkg` capture bundles.
public enum SentinelStorageMode: String, CaseIterable, Identifiable, Sendable {
    case onDevice = "on_device"
    case iCloudDrive = "icloud_drive"
    case customFolder = "custom_folder"

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .onDevice: return "On My iPhone"
        case .iCloudDrive: return "iCloud Drive"
        case .customFolder: return "Custom Folder"
        }
    }

    public var icon: String {
        switch self {
        case .onDevice: return "iphone"
        case .iCloudDrive: return "icloud"
        case .customFolder: return "folder"
        }
    }

    public var subtitle: String {
        switch self {
        case .onDevice:
            return "Files › On My iPhone › Sentinel Capture"
        case .iCloudDrive:
            return "Syncs automatically across iPhone, iPad & Mac"
        case .customFolder:
            return "Any folder in iCloud Drive, Files, or USB-C SSD"
        }
    }
}

/// Manages active storage location (On My iPhone, native iCloud Drive container, or user-chosen
/// Files.app folder via persistent security-scoped bookmarks) with Swift 6 concurrency safety.
@MainActor
public final class SentinelStorageManager: ObservableObject {
    public static let shared = SentinelStorageManager()

    private static let modeKey = "sentinelStorageMode_v1"
    private static let bookmarkKey = "sentinelCustomFolderBookmark_v1"
    private static let customNameKey = "sentinelCustomFolderName_v1"
    private static let ubiquityId = "iCloud.local.sentinel.capture"

    @Published public private(set) var mode: SentinelStorageMode
    @Published public private(set) var iCloudAvailable: Bool = false
    @Published public private(set) var iCloudDocumentsURL: URL? = nil
    @Published public private(set) var customFolderURL: URL? = nil
    @Published public private(set) var customFolderDisplayName: String = "Not Set"
    @Published public private(set) var statusNote: String? = nil
    @Published public private(set) var isMigrating: Bool = false

    private var activeSecurityScopedURL: URL?

    private init() {
        let savedRaw = UserDefaults.standard.string(forKey: Self.modeKey) ?? SentinelStorageMode.onDevice.rawValue
        self.mode = SentinelStorageMode(rawValue: savedRaw) ?? .onDevice
        self.customFolderDisplayName = UserDefaults.standard.string(forKey: Self.customNameKey) ?? "Not Set"

        restoreCustomBookmark()
        refreshCloudAvailability()
    }

    /// Always-available local app Documents directory (`On My iPhone › Sentinel Capture`).
    public nonisolated static var localDocumentsDirectory: URL {
        FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first!
    }

    /// Active directory where all new `.scpkg` scans are written and from which `PackageStore` reads.
    public var activeDirectoryURL: URL {
        switch mode {
        case .onDevice:
            return Self.localDocumentsDirectory
        case .iCloudDrive:
            if let cloudURL = iCloudDocumentsURL {
                ensureDirectoryExists(cloudURL)
                return cloudURL
            }
            return Self.localDocumentsDirectory
        case .customFolder:
            if let customURL = customFolderURL {
                ensureDirectoryExists(customURL)
                return customURL
            }
            return Self.localDocumentsDirectory
        }
    }

    /// Short, clean label suitable for floating glass pills & quick access cards.
    public var shortBadgeLabel: String {
        switch mode {
        case .onDevice:
            return "iPhone"
        case .iCloudDrive:
            return iCloudAvailable ? "iCloud" : "iPhone"
        case .customFolder:
            return customFolderURL != nil ? customFolderDisplayName : "iPhone"
        }
    }

    public var shortBadgeIcon: String {
        switch mode {
        case .onDevice:
            return "iphone"
        case .iCloudDrive:
            return iCloudAvailable ? "icloud" : (isCustomFolderInICloud ? "icloud" : "iphone")
        case .customFolder:
            guard customFolderURL != nil else { return "iphone" }
            return isCustomFolderInICloud ? "icloud" : "folder"
        }
    }

    public var isCustomFolderInICloud: Bool {
        guard let p = customFolderURL?.path else { return false }
        return p.contains("Mobile Documents") || p.contains("com~apple~CloudDocs") || p.contains("CloudDocs")
    }

    /// Full readable path description for the storage picker sheet.
    public var activeLocationSummary: String {
        switch mode {
        case .onDevice:
            return "On My iPhone › Sentinel Capture"
        case .iCloudDrive:
            return iCloudAvailable ? "iCloud Drive › Sentinel Capture" : "iCloud Drive unavailable (falling back to iPhone)"
        case .customFolder:
            if let url = customFolderURL {
                return friendlyPath(for: url)
            }
            return "No folder chosen (falling back to iPhone)"
        }
    }

    public func refreshCloudAvailability() {
        let id = Self.ubiquityId
        Task.detached(priority: .utility) {
            let container = FileManager.default.url(forUbiquityContainerIdentifier: id)
                ?? FileManager.default.url(forUbiquityContainerIdentifier: nil)
            let docs = container?.appendingPathComponent("Documents", isDirectory: true)
            if let docs {
                try? FileManager.default.createDirectory(at: docs, withIntermediateDirectories: true)
            }
            await MainActor.run { [weak self] in
                guard let self else { return }
                self.iCloudDocumentsURL = docs
                self.iCloudAvailable = (docs != nil)
            }
        }
    }

    public func selectMode(_ newMode: SentinelStorageMode) {
        statusNote = nil
        if newMode == .iCloudDrive && !iCloudAvailable {
            refreshCloudAvailability()
        }
        mode = newMode
        UserDefaults.standard.set(newMode.rawValue, forKey: Self.modeKey)
        NotificationCenter.default.post(name: .sentinelStorageLocationDidChange, object: nil)
    }

    /// Stores a persistent security-scoped bookmark for any user-selected folder (iCloud Drive, Files, USB-C SSD).
    public func setCustomFolder(url: URL) throws {
        stopAccessingCurrentBookmark()

        let didStart = url.startAccessingSecurityScopedResource()
        defer {
            // Keep security-scoped access open while this folder is active!
            if !didStart {
                // Non-scoped URL (rare)
            }
        }

        let bookmark = try url.bookmarkData(
            options: .minimalBookmark,
            includingResourceValuesForKeys: nil,
            relativeTo: nil
        )
        UserDefaults.standard.set(bookmark, forKey: Self.bookmarkKey)

        let display = url.lastPathComponent.isEmpty ? "Custom Folder" : url.lastPathComponent
        UserDefaults.standard.set(display, forKey: Self.customNameKey)

        if didStart {
            activeSecurityScopedURL = url
        }
        customFolderURL = url
        customFolderDisplayName = display
        mode = .customFolder
        UserDefaults.standard.set(SentinelStorageMode.customFolder.rawValue, forKey: Self.modeKey)
        statusNote = "Saving scans to \(friendlyPath(for: url))"
        NotificationCenter.default.post(name: .sentinelStorageLocationDidChange, object: nil)
    }

    /// Counts how many `.scpkg` bundles currently live in `On My iPhone` when using another destination.
    public func countLocalDevicePackages() -> Int {
        let local = Self.localDocumentsDirectory
        guard local.standardizedFileURL != activeDirectoryURL.standardizedFileURL else { return 0 }
        let items = (try? FileManager.default.contentsOfDirectory(at: local, includingPropertiesForKeys: nil)) ?? []
        return items.filter { $0.pathExtension == "scpkg" }.count
    }

    /// Safely copies/moves `.scpkg` bundles from `On My iPhone` into the active iCloud / Custom Folder destination.
    public func migrateLocalPackagesToActiveDestination() async -> (moved: Int, failed: Int) {
        let sourceDir = Self.localDocumentsDirectory
        let destDir = activeDirectoryURL
        guard sourceDir.standardizedFileURL != destDir.standardizedFileURL else {
            return (0, 0)
        }
        isMigrating = true
        statusNote = "Moving scans to \(shortBadgeLabel)…"
        defer { isMigrating = false }

        let result = await Task.detached(priority: .userInitiated) { () -> (Int, Int) in
            let fm = FileManager.default
            try? fm.createDirectory(at: destDir, withIntermediateDirectories: true)
            let items = (try? fm.contentsOfDirectory(at: sourceDir, includingPropertiesForKeys: nil)) ?? []
            let packages = items.filter { $0.pathExtension == "scpkg" }
            var moved = 0
            var failed = 0
            for src in packages {
                let dst = destDir.appendingPathComponent(src.lastPathComponent, isDirectory: true)
                do {
                    if fm.fileExists(atPath: dst.path) {
                        moved += 1
                        continue
                    }
                    try fm.copyItem(at: src, to: dst)
                    try? fm.removeItem(at: src)
                    moved += 1
                } catch {
                    failed += 1
                }
            }
            return (moved, failed)
        }.value

        if result.1 == 0 {
            statusNote = result.0 == 0 ? "All scans are already here." : "Moved \(result.0) scan\(result.0 == 1 ? "" : "s") to \(shortBadgeLabel)."
        } else {
            statusNote = "Moved \(result.0), \(result.1) could not be copied."
        }
        NotificationCenter.default.post(name: .sentinelStorageLocationDidChange, object: nil)
        return result
    }

    // MARK: - Private Helpers

    private func restoreCustomBookmark() {
        guard let data = UserDefaults.standard.data(forKey: Self.bookmarkKey) else { return }
        var isStale = false
        guard let resolved = try? URL(
            resolvingBookmarkData: data,
            options: [],
            relativeTo: nil,
            bookmarkDataIsStale: &isStale
        ) else {
            return
        }
        if resolved.startAccessingSecurityScopedResource() {
            activeSecurityScopedURL = resolved
        }
        customFolderURL = resolved
        if !resolved.lastPathComponent.isEmpty {
            customFolderDisplayName = resolved.lastPathComponent
        }
        if isStale,
           let refreshed = try? resolved.bookmarkData(
               options: .minimalBookmark,
               includingResourceValuesForKeys: nil,
               relativeTo: nil
           )
        {
            UserDefaults.standard.set(refreshed, forKey: Self.bookmarkKey)
        }
    }

    private func stopAccessingCurrentBookmark() {
        activeSecurityScopedURL?.stopAccessingSecurityScopedResource()
        activeSecurityScopedURL = nil
    }

    private func ensureDirectoryExists(_ url: URL) {
        if !FileManager.default.fileExists(atPath: url.path) {
            try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        }
    }

    private func friendlyPath(for url: URL) -> String {
        let p = url.path
        let name = url.lastPathComponent
        if p.contains("Mobile Documents") || p.contains("com~apple~CloudDocs") {
            return "iCloud Drive › \(name)"
        }
        if p.contains("/File Provider Storage/") {
            return "Files › \(name)"
        }
        return name.isEmpty ? "Custom Folder" : name
    }
}

public extension Notification.Name {
    static let sentinelStorageLocationDidChange = Notification.Name("sentinelStorageLocationDidChange")
}

// MARK: - Storage Location & iCloud Picker Sheet

public struct SentinelStorageSheet: View {
    @Environment(\.dismiss) private var dismiss
    @ObservedObject private var storage = SentinelStorageManager.shared
    @ObservedObject var packageStore: PackageStore
    @AppStorage("sentinelStudioBaseURL") private var studioURLString: String = "http://sentinel-studio.local:8765"

    @State private var showFolderPicker: Bool = false
    @State private var pickerError: String? = nil
    @State private var localMigratableCount: Int = 0

    public init(packageStore: PackageStore) {
        self.packageStore = packageStore
    }

    public var body: some View {
        NavigationStack {
            List {
                Section {
                    // 1. iCloud Drive (uses native container if provisioned, or persistent iCloud Drive folder via Files!)
                    storageRow(
                        mode: storage.iCloudAvailable ? .iCloudDrive : .customFolder,
                        title: "iCloud Drive",
                        subtitle: storage.iCloudAvailable
                            ? "iCloud Drive › Sentinel Capture (automatic sync)"
                            : (storage.isCustomFolderInICloud
                                ? storage.activeLocationSummary
                                : "Choose any folder in iCloud Drive to sync across devices"),
                        icon: "icloud",
                        enabled: true,
                        forceSelected: storage.mode == .iCloudDrive || (storage.mode == .customFolder && storage.isCustomFolderInICloud)
                    ) {
                        if storage.iCloudAvailable {
                            storage.selectMode(.iCloudDrive)
                            packageStore.refresh()
                            localMigratableCount = storage.countLocalDevicePackages()
                        } else {
                            showFolderPicker = true
                        }
                    }

                    // 2. On My iPhone
                    storageRow(
                        mode: .onDevice,
                        title: "On My iPhone",
                        subtitle: "Files › On My iPhone › Sentinel Capture",
                        icon: "iphone",
                        enabled: true
                    ) {
                        storage.selectMode(.onDevice)
                        packageStore.refresh()
                        localMigratableCount = storage.countLocalDevicePackages()
                    }

                    // 3. Choose Any Folder (On My iPhone, iCloud Drive subfolder, USB-C SSD, SMB NAS)
                    Button {
                        showFolderPicker = true
                    } label: {
                        HStack(spacing: 12) {
                            Image(systemName: "folder.badge.plus")
                                .font(.system(size: 16, weight: .medium))
                                .foregroundStyle(
                                    (storage.mode == .customFolder && !storage.isCustomFolderInICloud)
                                        ? SentinelTheme.accent
                                        : SentinelTheme.fgMuted
                                )
                                .frame(width: 24)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(
                                    (storage.customFolderURL != nil && !storage.isCustomFolderInICloud)
                                        ? "Folder: \(storage.customFolderDisplayName)"
                                        : "Choose Device or External Folder…"
                                )
                                .font(.system(size: 15, weight: (storage.mode == .customFolder && !storage.isCustomFolderInICloud) ? .semibold : .regular))
                                .foregroundStyle(SentinelTheme.fgBright)
                                Text(
                                    (storage.mode == .customFolder && !storage.isCustomFolderInICloud)
                                        ? storage.activeLocationSummary
                                        : "Pick any location in Files, On My iPhone, or USB-C drive"
                                )
                                .font(.caption)
                                .foregroundStyle(SentinelTheme.fgMuted)
                                .lineLimit(2)
                            }
                            Spacer()
                            if storage.mode == .customFolder && !storage.isCustomFolderInICloud {
                                Image(systemName: "checkmark")
                                    .font(.system(size: 13, weight: .semibold))
                                    .foregroundStyle(SentinelTheme.accent)
                            } else {
                                Image(systemName: "chevron.right")
                                    .font(.system(size: 12, weight: .semibold))
                                    .foregroundStyle(SentinelTheme.fgMuted)
                            }
                        }
                        .padding(.vertical, 2)
                    }
                    .listRowBackground(SentinelTheme.bgElevated)
                } header: {
                    Text("Scan Storage Location")
                } footer: {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Active: \(storage.activeLocationSummary)")
                        if let note = storage.statusNote {
                            Text(note)
                                .foregroundStyle(SentinelTheme.green)
                        }
                        if let err = pickerError {
                            Text(err)
                                .foregroundStyle(SentinelTheme.red)
                        }
                    }
                }

                if localMigratableCount > 0 && storage.mode != .onDevice {
                    Section {
                        Button {
                            Task {
                                _ = await storage.migrateLocalPackagesToActiveDestination()
                                packageStore.refresh()
                                localMigratableCount = storage.countLocalDevicePackages()
                            }
                        } label: {
                            HStack {
                                if storage.isMigrating {
                                    ProgressView()
                                        .controlSize(.small)
                                        .tint(SentinelTheme.accent)
                                } else {
                                    Image(systemName: "arrow.up.forward.app")
                                        .foregroundStyle(SentinelTheme.accent)
                                }
                                Text("Move \(localMigratableCount) Local Scan\(localMigratableCount == 1 ? "" : "s") to \(storage.shortBadgeLabel)")
                                    .font(.system(size: 14, weight: .medium))
                                    .foregroundStyle(SentinelTheme.fgBright)
                            }
                        }
                        .disabled(storage.isMigrating)
                        .listRowBackground(SentinelTheme.bgElevated)
                    }
                }

                Section {
                    HStack(spacing: 10) {
                        Image(systemName: "network")
                            .foregroundStyle(SentinelTheme.fgMuted)
                        TextField("http://sentinel-studio.local:8765", text: $studioURLString)
                            .keyboardType(.URL)
                            .autocorrectionDisabled()
                            .textInputAutocapitalization(.never)
                            .font(.system(size: 13, design: .monospaced))
                            .foregroundStyle(SentinelTheme.fgBright)
                    }
                    .listRowBackground(SentinelTheme.bgElevated)
                } header: {
                    Text("Sentinel Studio LAN Server")
                } footer: {
                    Text("Packages save locally or to iCloud immediately, and upload to Sentinel Studio over Wi-Fi.")
                }
            }
            .scrollContentBackground(.hidden)
            .background(SentinelTheme.bgPrimary.ignoresSafeArea())
            .navigationTitle("Storage & Sync")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Done") { dismiss() }
                        .foregroundStyle(SentinelTheme.accent)
                }
            }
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

    private func storageRow(
        mode: SentinelStorageMode,
        title: String,
        subtitle: String,
        icon: String,
        enabled: Bool,
        forceSelected: Bool? = nil,
        action: @escaping () -> Void
    ) -> some View {
        let selected = forceSelected ?? (storage.mode == mode)
        return Button(action: action) {
            HStack(spacing: 12) {
                Image(systemName: icon)
                    .font(.system(size: 16, weight: .medium))
                    .foregroundStyle(selected ? SentinelTheme.accent : (enabled ? SentinelTheme.fgMuted : SentinelTheme.fgMuted.opacity(0.45)))
                    .frame(width: 24)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(.system(size: 15, weight: selected ? .semibold : .regular))
                        .foregroundStyle(enabled ? SentinelTheme.fgBright : SentinelTheme.fgMuted)
                    Text(subtitle)
                        .font(.caption)
                        .foregroundStyle(SentinelTheme.fgMuted)
                        .lineLimit(2)
                }
                Spacer()
                if selected {
                    Image(systemName: "checkmark")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(SentinelTheme.accent)
                }
            }
            .padding(.vertical, 2)
        }
        .disabled(!enabled)
        .listRowBackground(SentinelTheme.bgElevated)
    }
}
