import CryptoKit
import Foundation

/// Parsed summary of a local `.scpkg` bundle saved in the app's Documents directory.
public struct LocalPackageSummary: Identifiable, Sendable {
    public var id: String { packageURL.lastPathComponent }
    public let packageURL: URL
    public let manifest: CapturePackageManifest
    public let totalSizeBytes: Int64
    public let hasWorldMap: Bool
    public let worldMapSizeBytes: Int64
    public let worldMapURL: URL?
    public let hasSceneMesh: Bool
    public let hasRoomPlanUSDZ: Bool
    public let hasGpsTrackGeoJSON: Bool
    public let hasChecksumsFile: Bool
    public let environmentProfile: String?
    public let walkedDistanceM: Double?
    public let normalFrameCount: Int
    public let degradedFrameCount: Int
    public let depthFrameCount: Int
    public let mappedFrameCount: Int

    public var isOutdoor: Bool {
        if let env = environmentProfile {
            return env.hasPrefix("outdoor")
        }
        return manifest.zoneHint == "ext" || manifest.zoneHint == "site" || hasGpsTrackGeoJSON
    }

    public var trackingSummaryText: String {
        let total = manifest.frames.count
        guard total > 0 else {
            return manifest.captureMode == "roomplan_structure" ? "Parametric RoomPlan" : "0 frames"
        }
        if degradedFrameCount == 0 {
            return "\(normalFrameCount)/\(total) normal"
        }
        return "\(normalFrameCount) normal, \(degradedFrameCount) degraded"
    }

    public var formattedSize: String {
        ByteCountFormatter.string(fromByteCount: totalSizeBytes, countStyle: .file)
    }
}

public struct PackageIntegrityReport: Sendable {
    public let verifiedCount: Int
    public let failedPaths: [String]
    public var isValid: Bool { failedPaths.isEmpty && verifiedCount > 0 }
}

/// Manages local `.scpkg` bundles stored in the app's Documents directory (also visible in iOS Files app).
@MainActor
public final class PackageStore: ObservableObject {
    @Published public private(set) var packages: [LocalPackageSummary] = []
    @Published public private(set) var isLoading: Bool = false

    private var storageObserver: NSObjectProtocol?

    public init() {
        storageObserver = NotificationCenter.default.addObserver(
            forName: .sentinelStorageLocationDidChange,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.refresh()
            }
        }
    }

    public var documentsDirectory: URL {
        SentinelStorageManager.shared.activeDirectoryURL
    }

    public var totalStorageFormatted: String {
        let bytes = packages.reduce(Int64(0)) { $0 + $1.totalSizeBytes }
        return ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file)
    }

    /// Returns the set of space slugs already captured in a given zone (e.g. "fl01")
    /// so the Next Room picker automatically checkmarks finished rooms.
    public func scannedSpaces(in zone: String) -> Set<String> {
        let target = zone.lowercased()
        return Set(
            packages
                .filter { $0.manifest.zoneHint.lowercased() == target }
                .compactMap { $0.manifest.spaceHint?.lowercased() }
        )
    }

    public func refresh() {
        isLoading = true
        let docs = documentsDirectory
        Task.detached(priority: .userInitiated) {
            let loaded = Self.scanPackages(in: docs)
            await MainActor.run { [weak self] in
                self?.packages = loaded
                self?.isLoading = false
            }
        }
    }

    public func deletePackage(_ summary: LocalPackageSummary) throws {
        try FileManager.default.removeItem(at: summary.packageURL)
        packages.removeAll { $0.id == summary.id }
    }

    /// Re-hashes every artifact listed in `checksums.sha256` on-device via CryptoKit SHA-256.
    public func verifyChecksums(for summary: LocalPackageSummary) async -> PackageIntegrityReport {
        let pkgURL = summary.packageURL
        return await Task.detached(priority: .userInitiated) {
            let checksumURL = pkgURL.appendingPathComponent("checksums.sha256")
            guard let text = try? String(contentsOf: checksumURL, encoding: .utf8) else {
                return PackageIntegrityReport(verifiedCount: 0, failedPaths: ["checksums.sha256 (missing)"])
            }
            var verified = 0
            var failures: [String] = []
            for rawLine in text.split(whereSeparator: \.isNewline) {
                let line = String(rawLine)
                guard let splitRange = line.range(of: "  ") else { continue }
                let expectedHash = String(line[..<splitRange.lowerBound]).trimmingCharacters(in: .whitespaces)
                let relPath = String(line[splitRange.upperBound...]).trimmingCharacters(in: .whitespaces)
                let fileURL = pkgURL.appendingPathComponent(relPath)
                guard let data = try? Data(contentsOf: fileURL) else {
                    failures.append("\(relPath) (missing)")
                    continue
                }
                let actualHash = SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
                if actualHash == expectedHash {
                    verified += 1
                } else {
                    failures.append("\(relPath) (hash mismatch)")
                }
            }
            return PackageIntegrityReport(verifiedCount: verified, failedPaths: failures)
        }.value
    }

    /// Uses Apple's built-in `NSFileCoordinator` (`.forUploading`) to create a standards-compliant
    /// `.scpkg.zip` archive in temp storage suitable for 1-tap AirDrop or Files sharing.
    public func createShareableZipArchive(for summary: LocalPackageSummary) async throws -> URL {
        let pkgURL = summary.packageURL
        let exportName = "\(summary.manifest.packageId).scpkg.zip"
        return try await Task.detached(priority: .userInitiated) {
            let tempDir = FileManager.default.temporaryDirectory
                .appendingPathComponent("SentinelExports", isDirectory: true)
            try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
            let destURL = tempDir.appendingPathComponent(exportName)
            if FileManager.default.fileExists(atPath: destURL.path) {
                try FileManager.default.removeItem(at: destURL)
            }

            var coordinatorError: NSError?
            var copyError: Error?
            let coordinator = NSFileCoordinator()
            coordinator.coordinate(readingItemAt: pkgURL, options: [.forUploading], error: &coordinatorError) { zippedURL in
                do {
                    try FileManager.default.copyItem(at: zippedURL, to: destURL)
                } catch {
                    copyError = error
                }
            }
            if let err = coordinatorError { throw err }
            if let err = copyError { throw err }
            return destURL
        }.value
    }

    private nonisolated static func scanPackages(in directory: URL) -> [LocalPackageSummary] {
        let fm = FileManager.default
        guard let items = try? fm.contentsOfDirectory(
            at: directory,
            includingPropertiesForKeys: [.isDirectoryKey, .contentModificationDateKey],
            options: [.skipsHiddenFiles]
        ) else {
            return []
        }

        var results: [LocalPackageSummary] = []
        let decoder = JSONDecoder()

        for url in items where url.pathExtension == "scpkg" {
            let manifestURL = url.appendingPathComponent("manifest.json")
            if !fm.fileExists(atPath: manifestURL.path) {
                // Trigger iCloud download if this .scpkg lives in iCloud Drive as a placeholder
                try? fm.startDownloadingUbiquitousItem(at: url)
                try? fm.startDownloadingUbiquitousItem(at: manifestURL)
            }
            guard let data = try? Data(contentsOf: manifestURL),
                  let manifest = try? decoder.decode(CapturePackageManifest.self, from: data) else {
                continue
            }

            let totalSize = directorySizeBytes(at: url)
            let worldMapURL = url.appendingPathComponent("worldmap/session.arworldmap")
            let hasWorldMap = fm.fileExists(atPath: worldMapURL.path)
            let wmSize: Int64
            if hasWorldMap,
               let attrs = try? fm.attributesOfItem(atPath: worldMapURL.path),
               let sz = attrs[.size] as? NSNumber {
                wmSize = sz.int64Value
            } else {
                wmSize = 0
            }

            let hasMesh = fm.fileExists(atPath: url.appendingPathComponent("mesh/scene_mesh.obj").path)
            let hasRoomPlan = fm.fileExists(atPath: url.appendingPathComponent("roomplan/room.usdz").path)
            let hasGpsTrack = fm.fileExists(atPath: url.appendingPathComponent("outdoor/gps_track.geojson").path)
            let hasChecksums = fm.fileExists(atPath: url.appendingPathComponent("checksums.sha256").path)

            var envProfile: String? = nil
            var walkedM: Double? = nil
            if let sessData = try? Data(contentsOf: url.appendingPathComponent("session.json")),
               let sess = try? decoder.decode(SessionMetadataRecord.self, from: sessData) {
                envProfile = sess.environmentProfile
                walkedM = sess.walkedDistanceM
            }

            var normalCount = 0
            var degradedCount = 0
            var depthCount = 0
            var mappedCount = 0

            for frame in manifest.frames {
                if frame.trackingState == "normal" {
                    normalCount += 1
                } else {
                    degradedCount += 1
                }
                if frame.depth != nil {
                    depthCount += 1
                }
                if frame.worldMappingStatus == "mapped" {
                    mappedCount += 1
                }
            }

            results.append(
                LocalPackageSummary(
                    packageURL: url,
                    manifest: manifest,
                    totalSizeBytes: totalSize,
                    hasWorldMap: hasWorldMap,
                    worldMapSizeBytes: wmSize,
                    worldMapURL: hasWorldMap ? worldMapURL : nil,
                    hasSceneMesh: hasMesh,
                    hasRoomPlanUSDZ: hasRoomPlan,
                    hasGpsTrackGeoJSON: hasGpsTrack,
                    hasChecksumsFile: hasChecksums,
                    environmentProfile: envProfile,
                    walkedDistanceM: walkedM,
                    normalFrameCount: normalCount,
                    degradedFrameCount: degradedCount,
                    depthFrameCount: depthCount,
                    mappedFrameCount: mappedCount
                )
            )
        }

        return results.sorted { $0.manifest.createdAtUtc > $1.manifest.createdAtUtc }
    }

    private nonisolated static func directorySizeBytes(at url: URL) -> Int64 {
        let fm = FileManager.default
        guard let enumerator = fm.enumerator(
            at: url,
            includingPropertiesForKeys: [.fileSizeKey, .isRegularFileKey],
            options: []
        ) else {
            return 0
        }
        var total: Int64 = 0
        for case let fileURL as URL in enumerator {
            guard let values = try? fileURL.resourceValues(forKeys: [.fileSizeKey, .isRegularFileKey]),
                  values.isRegularFile == true,
                  let sz = values.fileSize else {
                continue
            }
            total += Int64(sz)
        }
        return total
    }
}
