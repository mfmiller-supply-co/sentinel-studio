import Foundation
import UIKit
import simd

/// Codable models conforming 1:1 to `schemas/spatial_capture_package.schema.json` (v1.0.0)
/// and `docs/13-spatial-capture-package-spec.md`.
public struct CapturePackageManifest: Codable, Sendable {
    public let schemaVersion: String
    public let packageId: String
    public let captureSessionId: String
    public let captureMode: String
    public let createdAtUtc: String
    public var zoneHint: String
    public var spaceHint: String?
    public let relocalizedFromWorldmapId: String?
    public let device: DeviceMetadata
    public var frames: [FrameObservationRecord]
    public var anchors: [SessionAnchorRecord]
    public var measurements: [MeasurementRecord]
    public var annotations: [AnnotationRecord]
    public var artifacts: [ArtifactChecksumRecord]

    enum CodingKeys: String, CodingKey {
        case schemaVersion = "schema_version"
        case packageId = "package_id"
        case captureSessionId = "capture_session_id"
        case captureMode = "capture_mode"
        case createdAtUtc = "created_at_utc"
        case zoneHint = "zone_hint"
        case spaceHint = "space_hint"
        case relocalizedFromWorldmapId = "relocalized_from_worldmap_id"
        case device, frames, anchors, measurements, annotations, artifacts
    }
}

/// Session-level metadata stored in `session.json` alongside `manifest.json`.
public struct SessionMetadataRecord: Codable, Sendable {
    public let schemaVersion: String
    public let packageId: String
    public let captureSessionId: String
    public let captureMode: String
    public let createdAtUtc: String
    public let finalizedAtUtc: String?
    public let zoneHint: String
    public let spaceHint: String?
    public let relocalizedFromWorldmapId: String?
    public let device: DeviceMetadata
    public let arkitVideoWidth: Int?
    public let arkitVideoHeight: Int?
    public let sceneReconstruction: String?
    public let hasWorldMap: Bool
    public let hasSceneMesh: Bool
    public let environmentProfile: String?
    public let worldAlignment: String?
    public let walkedDistanceM: Double?
    public let gpsTrackPointCount: Int?
    public let fiducialSpec: FiducialSpecRecord?
    public let locationPrior: LocationPriorRecord?

    enum CodingKeys: String, CodingKey {
        case schemaVersion = "schema_version"
        case packageId = "package_id"
        case captureSessionId = "capture_session_id"
        case captureMode = "capture_mode"
        case createdAtUtc = "created_at_utc"
        case finalizedAtUtc = "finalized_at_utc"
        case zoneHint = "zone_hint"
        case spaceHint = "space_hint"
        case relocalizedFromWorldmapId = "relocalized_from_worldmap_id"
        case device
        case arkitVideoWidth = "arkit_video_width"
        case arkitVideoHeight = "arkit_video_height"
        case sceneReconstruction = "scene_reconstruction"
        case hasWorldMap = "has_worldmap"
        case hasSceneMesh = "has_scene_mesh"
        case environmentProfile = "environment_profile"
        case worldAlignment = "world_alignment"
        case walkedDistanceM = "walked_distance_m"
        case gpsTrackPointCount = "gps_track_point_count"
        case fiducialSpec = "fiducial_spec"
        case locationPrior = "location_prior"
    }
}

public struct FiducialSpecRecord: Codable, Sendable {
    public let family: String
    public let blackBorderSizeM: Double
    public let printedIdRange: String

    enum CodingKeys: String, CodingKey {
        case family
        case blackBorderSizeM = "black_border_size_m"
        case printedIdRange = "printed_id_range"
    }

    public static let sentinelAprilTag36h11 = FiducialSpecRecord(
        family: "tag36h11",
        blackBorderSizeM: 0.150,
        printedIdRange: "00-09"
    )
}

public struct DeviceMetadata: Codable, Sendable {
    public let make: String
    public let model: String
    public let osVersion: String?
    public let appVersion: String?

    enum CodingKeys: String, CodingKey {
        case make, model
        case osVersion = "os_version"
        case appVersion = "app_version"
    }

    @MainActor
    public static func current() -> DeviceMetadata {
        let appVer = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0.2.0"
        return DeviceMetadata(
            make: "Apple",
            model: DeviceHardwareInfo.hardwareModelIdentifier(),
            osVersion: UIDevice.current.systemVersion,
            appVersion: appVer
        )
    }
}

public enum DeviceHardwareInfo {
    /// Returns the Apple hardware identifier (e.g. "iPhone19,2" for iPhone 18 Pro).
    public static func hardwareModelIdentifier() -> String {
        var systemInfo = utsname()
        uname(&systemInfo)
        let mirror = Mirror(reflecting: systemInfo.machine)
        let identifier = mirror.children.reduce(into: "") { acc, element in
            guard let value = element.value as? Int8, value != 0 else { return }
            acc.append(Character(UnicodeScalar(UInt8(value))))
        }
        return identifier.isEmpty ? "iPhone" : identifier
    }
}

public struct FrameObservationRecord: Codable, Sendable, Identifiable {
    public var id: String { frameId }
    public let frameId: String
    public let imagePath: String
    public let capturedAtUtc: String
    public let arkitMonotonicTimestampS: Double?
    public let imageWidth: Int
    public let imageHeight: Int
    public let exifOrientation: Int
    public let trackingState: String?
    public let worldMappingStatus: String?
    public let frameConvention: String?
    public let cameraToSession4x4: [Double]?
    public let intrinsics: CameraIntrinsicsRecord?
    public let depth: DepthArtifactRecord?
    public let locationPrior: LocationPriorRecord?

    enum CodingKeys: String, CodingKey {
        case frameId = "frame_id"
        case imagePath = "image_path"
        case capturedAtUtc = "captured_at_utc"
        case arkitMonotonicTimestampS = "arkit_monotonic_timestamp_s"
        case imageWidth = "image_width"
        case imageHeight = "image_height"
        case exifOrientation = "exif_orientation"
        case trackingState = "tracking_state"
        case worldMappingStatus = "world_mapping_status"
        case frameConvention = "frame_convention"
        case cameraToSession4x4 = "camera_to_session_4x4"
        case intrinsics, depth
        case locationPrior = "location_prior"
    }
}

public struct CameraIntrinsicsRecord: Codable, Sendable {
    public let fx: Double
    public let fy: Double
    public let cx: Double
    public let cy: Double
    public let distortionModel: String?
    public let distortionCoeffs: [Double]
    public let source: String

    enum CodingKeys: String, CodingKey {
        case fx, fy, cx, cy, source
        case distortionModel = "distortion_model"
        case distortionCoeffs = "distortion_coeffs"
    }
}

public struct DepthArtifactRecord: Codable, Sendable {
    public let depthPath: String
    public let confidencePath: String?
    public let width: Int
    public let height: Int
    public let encoding: String

    enum CodingKeys: String, CodingKey {
        case depthPath = "depth_path"
        case confidencePath = "confidence_path"
        case width, height, encoding
    }
}

public struct LocationPriorRecord: Codable, Sendable {
    public let latitudeDeg: Double
    public let longitudeDeg: Double
    public let altitudeM: Double?
    public let horizontalAccuracyM: Double?
    public let verticalAccuracyM: Double?
    public let trueHeadingDeg: Double?
    public let headingAccuracyDeg: Double?

    enum CodingKeys: String, CodingKey {
        case latitudeDeg = "latitude_deg"
        case longitudeDeg = "longitude_deg"
        case altitudeM = "altitude_m"
        case horizontalAccuracyM = "horizontal_accuracy_m"
        case verticalAccuracyM = "vertical_accuracy_m"
        case trueHeadingDeg = "true_heading_deg"
        case headingAccuracyDeg = "heading_accuracy_deg"
    }
}

public struct SessionAnchorRecord: Codable, Sendable, Identifiable {
    public var id: String { anchorId }
    public let anchorId: String
    public let name: String
    public let controlPointId: String?
    public let anchorKind: String
    public let transform4x4: [Double]

    enum CodingKeys: String, CodingKey {
        case anchorId = "anchor_id"
        case name
        case controlPointId = "control_point_id"
        case anchorKind = "anchor_kind"
        case transform4x4 = "transform_4x4"
    }
}

public struct MeasurementRecord: Codable, Sendable, Identifiable {
    public var id: String { measurementId }
    public let measurementId: String
    public let label: String
    public let method: String
    public let pointASession: [Double]?
    public let pointBSession: [Double]?
    public let distanceM: Double
    public let estimatedAccuracyMm: Double?

    enum CodingKeys: String, CodingKey {
        case measurementId = "measurement_id"
        case label, method
        case pointASession = "point_a_session"
        case pointBSession = "point_b_session"
        case distanceM = "distance_m"
        case estimatedAccuracyMm = "estimated_accuracy_mm"
    }
}

public struct AnnotationRecord: Codable, Sendable, Identifiable {
    public var id: String { annotationId }
    public let annotationId: String
    public let frameId: String?
    public let layer: String?
    public let label: String
    public let linkedElementId: String?
    public let positionSession: [Double]?
    public let notes: String?

    enum CodingKeys: String, CodingKey {
        case annotationId = "annotation_id"
        case frameId = "frame_id"
        case layer, label
        case linkedElementId = "linked_element_id"
        case positionSession = "position_session"
        case notes
    }
}

public struct ArtifactChecksumRecord: Codable, Sendable {
    public let relativePath: String
    public let sha256: String
    public let sizeBytes: Int

    enum CodingKeys: String, CodingKey {
        case relativePath = "relative_path"
        case sha256
        case sizeBytes = "size_bytes"
    }
}

public struct MeshClassificationsRecord: Codable, Sendable {
    public let coordinateFrame: String
    public let meshAnchorCount: Int
    public let totalVertices: Int
    public let totalTriangles: Int
    public let faceClassCounts: [String: Int]

    enum CodingKeys: String, CodingKey {
        case coordinateFrame = "coordinate_frame"
        case meshAnchorCount = "mesh_anchor_count"
        case totalVertices = "total_vertices"
        case totalTriangles = "total_triangles"
        case faceClassCounts = "face_class_counts"
    }
}

/// Continuous GPS breadcrumb sample captured during Outdoor / Property walks.
public struct GpsBreadcrumbPoint: Codable, Sendable {
    public let timestampUtc: String
    public let latitudeDeg: Double
    public let longitudeDeg: Double
    public let altitudeM: Double?
    public let horizontalAccuracyM: Double?
    public let verticalAccuracyM: Double?
    public let trueHeadingDeg: Double?

    enum CodingKeys: String, CodingKey {
        case timestampUtc = "timestamp_utc"
        case latitudeDeg = "latitude_deg"
        case longitudeDeg = "longitude_deg"
        case altitudeM = "altitude_m"
        case horizontalAccuracyM = "horizontal_accuracy_m"
        case verticalAccuracyM = "vertical_accuracy_m"
        case trueHeadingDeg = "true_heading_deg"
    }
}

/// Outdoor / Property feature waypoint pinned with 1 tap while walking.
public struct OutdoorWaypointRecord: Codable, Sendable, Identifiable {
    public var id: String { waypointId }
    public let waypointId: String
    public let timestampUtc: String
    public let label: String
    public let layer: String
    public let frameId: String?
    public let latitudeDeg: Double?
    public let longitudeDeg: Double?
    public let altitudeM: Double?
    public let horizontalAccuracyM: Double?
    public let trueHeadingDeg: Double?
    public let notes: String?

    enum CodingKeys: String, CodingKey {
        case waypointId = "waypoint_id"
        case timestampUtc = "timestamp_utc"
        case label, layer
        case frameId = "frame_id"
        case latitudeDeg = "latitude_deg"
        case longitudeDeg = "longitude_deg"
        case altitudeM = "altitude_m"
        case horizontalAccuracyM = "horizontal_accuracy_m"
        case trueHeadingDeg = "true_heading_deg"
        case notes
    }
}

/// Canonical vocabulary constants aligned with `inventory/naming_conventions.md` and printed AprilTag 36h11 cards.
public enum SentinelCaptureVocabulary {
    public static let zonePresets: [String] = [
        "fl00", "fl01", "fl02", "fl03",
        "fl00-fl01", "fl01-fl02",
        "garage", "attic", "ext", "site"
    ]

    public static let spacePresets: [String] = [
        "hall-main", "kitchen", "living-room", "dining-room",
        "office", "primary-bedroom", "bedroom-2", "bedroom-3",
        "bathroom-1", "bathroom-2", "mechanical-room", "laundry",
        "mudroom", "stair-main", "garage", "basement-main"
    ]

    public static let annotationLayers: [String] = [
        "electrical", "plumbing", "hvac", "networking",
        "security", "structural", "architectural"
    ]

    public static let annotationQuickLabels: [(layer: String, label: String)] = [
        ("electrical", "Main Electrical Panel"),
        ("plumbing", "Main Water Shutoff"),
        ("hvac", "HVAC Air Handler"),
        ("networking", "Network Rack / Patch Panel"),
        ("plumbing", "Water Heater / Manifold"),
        ("security", "Security / Sensor Node"),
        ("structural", "Load-Bearing Column / Beam"),
        ("architectural", "Primary Doorway Bridge")
    ]

    public static let landmarkCornerPresets: [String] = [
        "door_jamb_ne", "door_jamb_nw", "wall_corner_ne", "wall_corner_nw",
        "wall_corner_se", "wall_corner_sw", "window_sill_left", "stair_landing_corner"
    ]

    public static let outdoorSpacePresets: [String] = [
        "house-exterior", "property-walk", "front-yard", "back-yard",
        "driveway", "lot-perimeter", "deck-patio", "outbuilding"
    ]

    public static let outdoorQuickPins: [(layer: String, label: String, icon: String)] = [
        ("site", "Tree / Tree Line", "tree.fill"),
        ("site", "Slope / Grade Break", "mountain.2.fill"),
        ("architectural", "Deck / Patio / Porch", "sun.max.fill"),
        ("architectural", "Doorway Bridge", "door.left.hand.open"),
        ("site", "Driveway / Gate", "road.lanes"),
        ("site", "Property Corner / Pin", "mappin.and.ellipse"),
        ("site", "Fence / Hedge", "rectangle.split.3x1.fill"),
        ("electrical", "Electric Meter / Mast", "bolt.fill"),
        ("hvac", "HVAC Condenser", "wind"),
        ("plumbing", "Well Head / Spigot", "drop.fill"),
        ("plumbing", "Septic / Cleanout", "cylinder.split.1x2.fill"),
        ("structural", "Outbuilding / Shed", "house.lodge.fill"),
        ("site", "Drainage / Culvert", "water.waves"),
        ("security", "Exterior Camera / Light", "video.fill"),
    ]

    public static let aprilTagIds: [Int] = Array(0...9)
    public static let aprilTagPhysicalBorderM: Double = 0.150

    public static func aprilTagControlPointId(_ tagId: Int) -> String {
        String(format: "cp_tag_%02d", tagId)
    }

    public static func aprilTagAnchorName(_ tagId: Int) -> String {
        String(format: "apriltag_36h11_id_%02d_150mm", tagId)
    }

    /// Sanitizes user-entered slugs to strictly satisfy `^[a-zA-Z0-9_-]{8,100}$` when composed into `package_id`.
    public static func sanitizeSlug(_ raw: String, fallback: String = "zone") -> String {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let allowed = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyz0123456789-_")
        let mapped = trimmed.unicodeScalars.map { scalar -> Character in
            if allowed.contains(scalar) {
                return Character(scalar)
            }
            return "-"
        }
        var result = String(mapped)
        while result.contains("--") {
            result = result.replacingOccurrences(of: "--", with: "-")
        }
        result = result.trimmingCharacters(in: CharacterSet(charactersIn: "-_"))
        return result.isEmpty ? fallback : String(result.prefix(32))
    }

    /// Builds a deterministic `package_id` guaranteed to match `^[a-zA-Z0-9_-]{8,100}$`.
    public static func makePackageId(timestamp: String, zoneHint: String, sessionId: String) -> String {
        let safeZone = sanitizeSlug(zoneHint, fallback: "zone")
        let safeSession = sanitizeSlug(sessionId, fallback: "sess0000")
        let raw = "\(timestamp)_\(safeZone)_\(safeSession)"
        return String(raw.prefix(100))
    }
}

/// Converts Apple's column-major `simd_float4x4` to explicit row-major `[Double]` (16 elements).
public func simdToRowMajor16(_ m: simd_float4x4) -> [Double] {
    [
        Double(m.columns.0.x), Double(m.columns.1.x), Double(m.columns.2.x), Double(m.columns.3.x),
        Double(m.columns.0.y), Double(m.columns.1.y), Double(m.columns.2.y), Double(m.columns.3.y),
        Double(m.columns.0.z), Double(m.columns.1.z), Double(m.columns.2.z), Double(m.columns.3.z),
        Double(m.columns.0.w), Double(m.columns.1.w), Double(m.columns.2.w), Double(m.columns.3.w),
    ]
}

/// Extracts the translation `[x, y, z]` from a row-major 4x4 matrix.
public func rowMajor16Translation(_ m: [Double]) -> simd_float3? {
    guard m.count == 16 else { return nil }
    return simd_float3(Float(m[3]), Float(m[7]), Float(m[11]))
}

public extension ISO8601DateFormatter {
    static func sentinelUtcString(from date: Date = Date(), fractionalSeconds: Bool = false) -> String {
        let f = ISO8601DateFormatter()
        f.timeZone = TimeZone(secondsFromGMT: 0)
        f.formatOptions = fractionalSeconds
            ? [.withInternetDateTime, .withFractionalSeconds]
            : [.withInternetDateTime]
        return f.string(from: date)
    }

    static func sentinelCompactTimestamp(from date: Date = Date()) -> String {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = "yyyyMMdd'T'HHmmss'Z'"
        f.timeZone = TimeZone(secondsFromGMT: 0)
        return f.string(from: date)
    }
}
