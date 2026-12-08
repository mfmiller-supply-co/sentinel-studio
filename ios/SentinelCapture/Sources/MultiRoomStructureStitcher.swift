import CryptoKit
import Foundation
import RoomPlan

/// Result of stitching multiple scanned RoomPlan rooms into a single unified multi-room structure
/// using Apple's native `RoomPlan.StructureBuilder`.
public struct MergedStructureResult: Sendable {
    public let packageId: String
    public let packageURL: URL
    public let roomsMerged: Int
    public let wallCount: Int
    public let doorCount: Int
    public let windowCount: Int
}

/// Stitches 2+ RoomPlan `.scpkg` packages (each containing `roomplan/room.json`) into one
/// aligned multi-room `CapturedStructure` using `RoomPlan.StructureBuilder`, exporting both
/// `roomplan/structure.usdz` and parametric `roomplan/structure.json` for Sentinel Studio's
/// universal parametric house builder.
public enum MultiRoomStructureStitcher {
    public static func mergeRoomPackages(
        _ packages: [LocalPackageSummary],
        houseTitle: String = "Unified House",
        destinationDirectory: URL
    ) async throws -> MergedStructureResult {
        #if !targetEnvironment(simulator)
        var capturedRooms: [CapturedRoom] = []
        let decoder = JSONDecoder()

        for pkg in packages {
            let roomJsonURL = pkg.packageURL.appendingPathComponent("roomplan/room.json")
            guard FileManager.default.fileExists(atPath: roomJsonURL.path),
                  let data = try? Data(contentsOf: roomJsonURL),
                  let room = try? decoder.decode(CapturedRoom.self, from: data) else {
                continue
            }
            capturedRooms.append(room)
        }

        guard capturedRooms.count >= 2 else {
            throw NSError(
                domain: "SentinelStructureStitcher",
                code: 1,
                userInfo: [
                    NSLocalizedDescriptionKey:
                        "Need at least 2 scanned rooms with RoomPlan data (found \(capturedRooms.count))."
                ]
            )
        }

        let builder = StructureBuilder(options: [.beautifyObjects])
        let structure = try await builder.capturedStructure(from: capturedRooms)

        let tsFormatter = DateFormatter()
        tsFormatter.locale = Locale(identifier: "en_US_POSIX")
        tsFormatter.timeZone = TimeZone(secondsFromGMT: 0)
        tsFormatter.dateFormat = "yyyyMMdd'T'HHmmss'Z'"
        let stamp = tsFormatter.string(from: Date())
        let isoNow = ISO8601DateFormatter().string(from: Date())
        let shortId = String(UUID().uuidString.prefix(8)).lowercased()
        let packageId = "\(stamp)_fl01_merged_\(shortId)"

        let pkgDir = destinationDirectory.appendingPathComponent("\(packageId).scpkg", isDirectory: true)
        let rpDir = pkgDir.appendingPathComponent("roomplan", isDirectory: true)
        try FileManager.default.createDirectory(at: rpDir, withIntermediateDirectories: true)

        let usdzURL = rpDir.appendingPathComponent("structure.usdz")
        let jsonURL = rpDir.appendingPathComponent("structure.json")

        try structure.export(to: usdzURL, exportOptions: .parametric)

        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        let structData = try encoder.encode(structure)
        try structData.write(to: jsonURL)

        let relPaths = ["roomplan/structure.usdz", "roomplan/structure.json"]
        var artifacts: [ArtifactChecksumRecord] = []
        var checksumLines: [String] = []
        for rel in relPaths {
            let url = pkgDir.appendingPathComponent(rel)
            let data = try Data(contentsOf: url)
            let sha = SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
            artifacts.append(ArtifactChecksumRecord(relativePath: rel, sha256: sha, sizeBytes: data.count))
            checksumLines.append("\(sha)  \(rel)")
        }

        let deviceMeta = await MainActor.run { DeviceMetadata.current() }
        let manifest = CapturePackageManifest(
            schemaVersion: "1.0.0",
            packageId: packageId,
            captureSessionId: "merge_\(shortId)",
            captureMode: "roomplan_structure",
            createdAtUtc: isoNow,
            zoneHint: "fl01",
            spaceHint: houseTitle,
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

        return MergedStructureResult(
            packageId: packageId,
            packageURL: pkgDir,
            roomsMerged: capturedRooms.count,
            wallCount: structure.walls.count,
            doorCount: structure.doors.count,
            windowCount: structure.windows.count
        )
        #else
        throw NSError(
            domain: "SentinelStructureStitcher",
            code: 2,
            userInfo: [NSLocalizedDescriptionKey: "RoomPlan StructureBuilder requires a physical iPhone Pro."]
        )
        #endif
    }
}
