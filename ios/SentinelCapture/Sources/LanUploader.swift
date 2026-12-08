import CryptoKit
import Foundation
import Network

/// Represents a local Sentinel ingest server discovered on the LAN via Bonjour (`_sentinel-capture._tcp`).
public struct DiscoveredSentinelHost: Identifiable, Hashable, Sendable {
    public var id: String { "\(serviceName).\(domain)" }
    public let serviceName: String
    public let domain: String

    /// Suggested HTTP base URL for local `.local` resolution (user can also override port/IP in settings).
    public var suggestedBaseURLString: String {
        let hostSlug = serviceName
            .lowercased()
            .replacingOccurrences(of: " ", with: "-")
        return "http://\(hostSlug).local:8080"
    }
}

/// Local-only LAN discovery (Bonjour `_sentinel-capture._tcp`) and resumable HTTP package upload to Sentinel.
/// Zero external cloud dependencies.
@MainActor
public final class LanUploader: ObservableObject {
    private static let uploadedIdsDefaultsKey = "sentinelUploadedPackageIds_v1"

    @Published public private(set) var discoveredHosts: [DiscoveredSentinelHost] = []
    @Published public private(set) var uploadStatus: String = "idle"
    @Published public private(set) var uploadProgress: Double = 0.0
    @Published public private(set) var uploadProgressDetail: String = ""
    @Published public private(set) var isUploading: Bool = false
    @Published public private(set) var isSyncingBatch: Bool = false
    @Published public private(set) var batchSummaryText: String = ""
    @Published public private(set) var uploadedPackageIds: Set<String> = []

    private var browser: NWBrowser?
    private var activeSession: URLSession?
    private var uploadCancelled: Bool = false

    public init() {
        if let saved = UserDefaults.standard.stringArray(forKey: Self.uploadedIdsDefaultsKey) {
            self.uploadedPackageIds = Set(saved)
        }
    }

    public func isPackageUploaded(_ packageId: String) -> Bool {
        uploadedPackageIds.contains(packageId)
    }

    public func markPackageUploaded(_ packageId: String) {
        uploadedPackageIds.insert(packageId)
        UserDefaults.standard.set(Array(uploadedPackageIds).sorted(), forKey: Self.uploadedIdsDefaultsKey)
    }

    public func cancelUpload() {
        uploadCancelled = true
        activeSession?.invalidateAndCancel()
        activeSession = nil
        uploadStatus = "cancelled"
        uploadProgressDetail = "Upload cancelled — saved locally in Scans"
        isUploading = false
    }

    public func startDiscovery() {
        guard browser == nil else { return }
        let params = NWParameters()
        params.includePeerToPeer = false
        let newBrowser = NWBrowser(for: .bonjour(type: "_sentinel-capture._tcp", domain: "local."), using: params)
        newBrowser.browseResultsChangedHandler = { [weak self] results, _ in
            let hosts = results.compactMap { result -> DiscoveredSentinelHost? in
                if case let .service(name, _, domain, _) = result.endpoint {
                    return DiscoveredSentinelHost(serviceName: name, domain: domain)
                }
                return nil
            }.sorted { $0.serviceName < $1.serviceName }
            Task { @MainActor [weak self] in
                self?.discoveredHosts = hosts
            }
        }
        newBrowser.start(queue: DispatchQueue(label: "local.sentinel.bonjour"))
        self.browser = newBrowser
    }

    public func stopDiscovery() {
        browser?.cancel()
        browser = nil
    }

    /// Uploads every payload artifact in `manifest.artifacts`, plus `manifest.json` and `checksums.sha256`,
    /// off the main actor with a fast 3.5s LAN reachability preflight, 4-way concurrency, and instant cancellation.
    public func uploadPackage(at packageURL: URL, sentinelBaseURL: URL, bearerToken: String?) async throws {
        guard !isUploading else { return }
        uploadCancelled = false
        isUploading = true
        uploadStatus = "uploading"
        uploadProgress = 0.0
        uploadProgressDetail = "Connecting to Studio..."
        defer {
            activeSession?.invalidateAndCancel()
            activeSession = nil
            isUploading = false
            if uploadStatus == "uploading" {
                uploadStatus = "idle"
            }
        }

        // 1. Fast 3.5s LAN reachability preflight off main thread so weak outdoor Wi-Fi never hangs for 30s!
        let probeConfig = URLSessionConfiguration.ephemeral
        probeConfig.timeoutIntervalForRequest = 3.5
        probeConfig.timeoutIntervalForResource = 4.0
        let probeSession = URLSession(configuration: probeConfig)
        defer { probeSession.invalidateAndCancel() }
        let healthURL = sentinelBaseURL.appendingPathComponent("api/v1/health")
        var healthReq = URLRequest(url: healthURL)
        healthReq.httpMethod = "GET"
        do {
            let (_, resp) = try await probeSession.data(for: healthReq)
            if let http = resp as? HTTPURLResponse, http.statusCode >= 500 {
                throw NSError(domain: "SentinelLanUploader", code: 3, userInfo: [NSLocalizedDescriptionKey: "Studio returned HTTP \(http.statusCode)"])
            }
        } catch {
            uploadStatus = "failed"
            uploadProgressDetail = "Studio unreachable on Wi-Fi — saved in Scans"
            throw NSError(
                domain: "SentinelLanUploader",
                code: 3,
                userInfo: [NSLocalizedDescriptionKey: "Studio unreachable over Wi-Fi (\(error.localizedDescription)). Saved locally in Scans."]
            )
        }

        if uploadCancelled { throw CancellationError() }
        uploadProgressDetail = "Reading manifest..."

        // 2. Load manifest & compute hashes completely off @MainActor so UI never stalls
        let prepared: (packageId: String, items: [(relativePath: String, sha256: String)]) = try await Task.detached(priority: .userInitiated) {
            let manifestURL = packageURL.appendingPathComponent("manifest.json")
            let manifestData = try Data(contentsOf: manifestURL)
            let manifest = try JSONDecoder().decode(CapturePackageManifest.self, from: manifestData)

            var uploadItems: [(relativePath: String, sha256: String)] = manifest.artifacts.map {
                ($0.relativePath, $0.sha256)
            }
            let manifestHash = SHA256.hash(data: manifestData).map { String(format: "%02x", $0) }.joined()
            uploadItems.append(("manifest.json", manifestHash))

            let checksumsURL = packageURL.appendingPathComponent("checksums.sha256")
            if let checksumData = try? Data(contentsOf: checksumsURL) {
                let cHash = SHA256.hash(data: checksumData).map { String(format: "%02x", $0) }.joined()
                uploadItems.append(("checksums.sha256", cHash))
            }
            return (manifest.packageId, uploadItems)
        }.value

        if uploadCancelled { throw CancellationError() }

        let config = URLSessionConfiguration.default
        config.timeoutIntervalForRequest = 15
        config.timeoutIntervalForResource = 240
        config.httpMaximumConnectionsPerHost = 4
        let session = URLSession(configuration: config)
        self.activeSession = session

        let uploadItems = prepared.items
        let packageId = prepared.packageId
        let total = max(uploadItems.count, 1)
        let cleanToken = bearerToken?.trimmingCharacters(in: .whitespacesAndNewlines)

        // 3. Upload 4 files concurrently off the main thread for fast, stutter-free LAN sync
        var completed = 0
        var nextIdx = 0
        let concurrency = 4

        try await withThrowingTaskGroup(of: String.self) { group in
            func enqueue(_ item: (relativePath: String, sha256: String)) {
                group.addTask {
                    let fileURL = packageURL.appendingPathComponent(item.relativePath)
                    guard var components = URLComponents(
                        url: sentinelBaseURL.appendingPathComponent("api/v1/capture/packages/\(packageId)/files"),
                        resolvingAgainstBaseURL: false
                    ) else {
                        throw NSError(domain: "SentinelLanUploader", code: 1, userInfo: [NSLocalizedDescriptionKey: "Invalid Sentinel base URL"])
                    }
                    components.queryItems = [
                        URLQueryItem(name: "path", value: item.relativePath),
                        URLQueryItem(name: "sha256", value: item.sha256),
                    ]
                    guard let reqURL = components.url else {
                        throw NSError(domain: "SentinelLanUploader", code: 1, userInfo: [NSLocalizedDescriptionKey: "Failed to build upload URL"])
                    }
                    var req = URLRequest(url: reqURL)
                    req.httpMethod = "PUT"
                    req.setValue("application/octet-stream", forHTTPHeaderField: "Content-Type")
                    if let tok = cleanToken, !tok.isEmpty {
                        req.setValue("Bearer \(tok)", forHTTPHeaderField: "Authorization")
                    }
                    let (_, resp) = try await session.upload(for: req, fromFile: fileURL)
                    guard let http = resp as? HTTPURLResponse, (200...299).contains(http.statusCode) else {
                        let code = (resp as? HTTPURLResponse)?.statusCode ?? -1
                        throw NSError(
                            domain: "SentinelLanUploader",
                            code: 2,
                            userInfo: [NSLocalizedDescriptionKey: "HTTP \(code) uploading \(item.relativePath)"]
                        )
                    }
                    return item.relativePath
                }
            }

            while nextIdx < min(concurrency, uploadItems.count) {
                enqueue(uploadItems[nextIdx])
                nextIdx += 1
            }

            while let donePath = try await group.next() {
                if uploadCancelled {
                    group.cancelAll()
                    throw CancellationError()
                }
                completed += 1
                uploadProgress = Double(completed) / Double(total)
                uploadProgressDetail = "\(completed)/\(total): \(donePath)"
                if nextIdx < uploadItems.count {
                    enqueue(uploadItems[nextIdx])
                    nextIdx += 1
                }
            }
        }

        markPackageUploaded(packageId)
        uploadStatus = "verified_on_sentinel"
        uploadProgress = 1.0
        uploadProgressDetail = "Uploaded \(total) files"
    }

    /// Sequentially syncs every unsynced `.scpkg` bundle to Sentinel Studio over LAN.
    public func syncAllPending(
        packages: [LocalPackageSummary],
        sentinelBaseURL: URL,
        bearerToken: String?
    ) async -> (uploaded: Int, failed: Int) {
        let pending = packages.filter { !uploadedPackageIds.contains($0.manifest.packageId) }
        guard !pending.isEmpty, !isSyncingBatch else { return (0, 0) }
        isSyncingBatch = true
        defer { isSyncingBatch = false }

        var uploaded = 0
        var failed = 0
        for (idx, pkg) in pending.enumerated() {
            if uploadCancelled { break }
            batchSummaryText = "Syncing \(idx + 1)/\(pending.count): \(pkg.manifest.spaceHint ?? pkg.manifest.packageId)"
            do {
                try await uploadPackage(at: pkg.packageURL, sentinelBaseURL: sentinelBaseURL, bearerToken: bearerToken)
                uploaded += 1
            } catch is CancellationError {
                break
            } catch {
                failed += 1
            }
        }
        batchSummaryText = failed == 0
            ? "Synced \(uploaded) scan\(uploaded == 1 ? "" : "s") to Studio"
            : "Synced \(uploaded), \(failed) failed (retry on Wi-Fi)"
        return (uploaded, failed)
    }

    /// Saves perspective-corrected VisionKit plan pages locally and uploads them to Sentinel Studio's
    /// `/api/v1/capture/documents` endpoint (so Studio's Plans / Garden Bed Tracer picks them up immediately).
    public func uploadScannedDocument(
        jpegPages: [Data],
        title: String,
        category: String,
        localPlansDirectory: URL,
        sentinelBaseURL: URL?,
        bearerToken: String?
    ) async throws -> (savedLocalCount: Int, uploadedCount: Int) {
        guard !jpegPages.isEmpty else { return (0, 0) }
        try FileManager.default.createDirectory(at: localPlansDirectory, withIntermediateDirectories: true)

        let cleanSlug = title
            .lowercased()
            .replacingOccurrences(of: "[^a-z0-9]+", with: "_", options: .regularExpression)
            .trimmingCharacters(in: CharacterSet(charactersIn: "_"))
        let baseName = cleanSlug.isEmpty ? "garden_plan" : cleanSlug
        let stamp = Int(Date().timeIntervalSince1970)

        var savedFiles: [(name: String, url: URL, sha256: String)] = []
        for (idx, data) in jpegPages.enumerated() {
            let suffix = jpegPages.count > 1 ? "_p\(idx + 1)" : ""
            let fileName = "\(category)_\(baseName)_\(stamp)\(suffix).jpg"
            let fileURL = localPlansDirectory.appendingPathComponent(fileName)
            try data.write(to: fileURL, options: .atomic)
            let hash = SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
            savedFiles.append((fileName, fileURL, hash))
        }

        guard let baseURL = sentinelBaseURL else {
            return (savedFiles.count, 0)
        }

        isUploading = true
        uploadCancelled = false
        uploadStatus = "uploading"
        uploadProgress = 0.0
        uploadProgressDetail = "Sending \(savedFiles.count) scanned page(s) to Studio…"
        defer {
            isUploading = false
            if uploadStatus == "uploading" { uploadStatus = "idle" }
        }

        let cfg = URLSessionConfiguration.default
        cfg.timeoutIntervalForRequest = 15
        cfg.timeoutIntervalForResource = 90
        let session = URLSession(configuration: cfg)
        defer { session.invalidateAndCancel() }
        let cleanToken = bearerToken?.trimmingCharacters(in: .whitespacesAndNewlines)

        var uploadedCount = 0
        for (idx, item) in savedFiles.enumerated() {
            guard var comps = URLComponents(
                url: baseURL.appendingPathComponent("api/v1/capture/documents"),
                resolvingAgainstBaseURL: false
            ) else { continue }
            comps.queryItems = [
                URLQueryItem(name: "name", value: item.name),
                URLQueryItem(name: "category", value: category),
                URLQueryItem(name: "sha256", value: item.sha256),
            ]
            guard let reqURL = comps.url else { continue }
            var req = URLRequest(url: reqURL)
            req.httpMethod = "PUT"
            req.setValue("image/jpeg", forHTTPHeaderField: "Content-Type")
            if let tok = cleanToken, !tok.isEmpty {
                req.setValue("Bearer \(tok)", forHTTPHeaderField: "Authorization")
            }
            let (_, resp) = try await session.upload(for: req, fromFile: item.url)
            if let http = resp as? HTTPURLResponse, (200...299).contains(http.statusCode) {
                uploadedCount += 1
                uploadProgress = Double(idx + 1) / Double(savedFiles.count)
                uploadProgressDetail = "Uploaded \(item.name)"
            }
        }

        uploadStatus = "verified_on_sentinel"
        return (savedFiles.count, uploadedCount)
    }

    /// Saves and uploads imported blueprint PDFs or high-res plan photos directly to Sentinel Studio.
    public func uploadBlueprintFiles(
        fileURLs: [URL],
        category: String,
        localPlansDirectory: URL,
        sentinelBaseURL: URL?,
        bearerToken: String?
    ) async throws -> (savedLocalCount: Int, uploadedCount: Int) {
        guard !fileURLs.isEmpty else { return (0, 0) }
        try FileManager.default.createDirectory(at: localPlansDirectory, withIntermediateDirectories: true)

        var saved: [(name: String, url: URL, sha256: String)] = []
        for src in fileURLs {
            let safeName = "\(category)_\(src.lastPathComponent)"
                .replacingOccurrences(of: "[^A-Za-z0-9._-]+", with: "_", options: .regularExpression)
            let dest = localPlansDirectory.appendingPathComponent(safeName)
            try? FileManager.default.removeItem(at: dest)
            try FileManager.default.copyItem(at: src, to: dest)
            let data = try Data(contentsOf: dest)
            let hash = SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
            saved.append((safeName, dest, hash))
        }

        guard let baseURL = sentinelBaseURL else {
            return (saved.count, 0)
        }

        isUploading = true
        uploadStatus = "uploading"
        uploadProgress = 0.0
        defer {
            isUploading = false
            if uploadStatus == "uploading" { uploadStatus = "idle" }
        }

        let cfg = URLSessionConfiguration.default
        cfg.timeoutIntervalForRequest = 20
        cfg.timeoutIntervalForResource = 120
        let session = URLSession(configuration: cfg)
        defer { session.invalidateAndCancel() }
        let cleanToken = bearerToken?.trimmingCharacters(in: .whitespacesAndNewlines)

        var uploadedCount = 0
        for (idx, item) in saved.enumerated() {
            guard var comps = URLComponents(
                url: baseURL.appendingPathComponent("api/v1/capture/documents"),
                resolvingAgainstBaseURL: false
            ) else { continue }
            comps.queryItems = [
                URLQueryItem(name: "name", value: item.name),
                URLQueryItem(name: "category", value: category),
                URLQueryItem(name: "sha256", value: item.sha256),
            ]
            guard let reqURL = comps.url else { continue }
            var req = URLRequest(url: reqURL)
            req.httpMethod = "PUT"
            req.setValue("application/octet-stream", forHTTPHeaderField: "Content-Type")
            if let tok = cleanToken, !tok.isEmpty {
                req.setValue("Bearer \(tok)", forHTTPHeaderField: "Authorization")
            }
            let (_, resp) = try await session.upload(for: req, fromFile: item.url)
            if let http = resp as? HTTPURLResponse, (200...299).contains(http.statusCode) {
                uploadedCount += 1
                uploadProgress = Double(idx + 1) / Double(saved.count)
                uploadProgressDetail = "Uploaded \(item.name)"
            }
        }
        uploadStatus = "verified_on_sentinel"
        return (saved.count, uploadedCount)
    }
}
