import ARKit
import Foundation
import simd

/// Thread-safe, `Sendable` snapshot of a single `ARMeshAnchor` extracted before pausing `ARSession`.
public struct MeshAnchorSnapshot: Sendable {
    public let anchorId: String
    public let transform: simd_float4x4
    public let vertices: [SIMD3<Float>]
    public let triangleIndices: [UInt32]
    public let faceClassifications: [UInt8]
}

/// Exports ARKit's reconstructed LiDAR `ARMeshAnchor` geometry into a standard Wavefront `.obj`
/// plus classification metadata in the ARKit session coordinate frame (meters, Y-up).
public enum SceneMeshExporter {

    /// Copies vertex, index, and face classification Metal buffers into Sendable value arrays.
    /// Call while the `ARSession` is still active so underlying `MTLBuffer`s are guaranteed valid.
    public static func snapshotMeshAnchors(_ anchors: [ARMeshAnchor]) -> [MeshAnchorSnapshot] {
        var snapshots: [MeshAnchorSnapshot] = []
        snapshots.reserveCapacity(anchors.count)

        for anchor in anchors {
            let geom = anchor.geometry
            let verts = geom.vertices
            let faces = geom.faces

            guard verts.count > 0, faces.count > 0, faces.indexCountPerPrimitive == 3 else {
                continue
            }

            var vertexArray: [SIMD3<Float>] = []
            vertexArray.reserveCapacity(verts.count)
            let vertBase = verts.buffer.contents()
            for i in 0..<verts.count {
                let ptr = vertBase.advanced(by: verts.offset + verts.stride * i)
                vertexArray.append(ptr.assumingMemoryBound(to: SIMD3<Float>.self).pointee)
            }

            var indexArray: [UInt32] = []
            indexArray.reserveCapacity(faces.count * 3)
            let indexBase = faces.buffer.contents()
            let bytesPerIndex = faces.bytesPerIndex
            for f in 0..<faces.count {
                for corner in 0..<3 {
                    let offset = (f * 3 + corner) * bytesPerIndex
                    let raw: UInt32
                    if bytesPerIndex == 4 {
                        raw = indexBase.advanced(by: offset).assumingMemoryBound(to: UInt32.self).pointee
                    } else {
                        raw = UInt32(indexBase.advanced(by: offset).assumingMemoryBound(to: UInt16.self).pointee)
                    }
                    indexArray.append(raw)
                }
            }

            var classArray: [UInt8] = []
            if let classification = geom.classification, classification.count == faces.count {
                classArray.reserveCapacity(classification.count)
                let classBase = classification.buffer.contents()
                for f in 0..<classification.count {
                    let ptr = classBase.advanced(by: classification.offset + classification.stride * f)
                    classArray.append(ptr.assumingMemoryBound(to: UInt8.self).pointee)
                }
            }

            snapshots.append(
                MeshAnchorSnapshot(
                    anchorId: anchor.identifier.uuidString,
                    transform: anchor.transform,
                    vertices: vertexArray,
                    triangleIndices: indexArray,
                    faceClassifications: classArray
                )
            )
        }
        return snapshots
    }

    /// Streams `.obj` geometry to disk and returns a `MeshClassificationsRecord` summary.
    public static func exportSnapshots(
        _ snapshots: [MeshAnchorSnapshot],
        to objURL: URL
    ) throws -> MeshClassificationsRecord {
        FileManager.default.createFile(atPath: objURL.path, contents: nil)
        let handle = try FileHandle(forWritingTo: objURL)
        defer { try? handle.close() }

        var buffer = String()
        buffer.reserveCapacity(65_536)
        buffer.append("# Sentinel Capture ARMeshAnchor Export (ARKit Session Frame, meters, Y-up)\n")

        func flushIfNeeded(force: Bool = false) throws {
            if force || buffer.utf8.count >= 65_536 {
                if let data = buffer.data(using: .utf8), !data.isEmpty {
                    try handle.write(contentsOf: data)
                }
                buffer.removeAll(keepingCapacity: true)
            }
        }

        var vertexOffset: UInt32 = 1
        var totalVertices = 0
        var totalTriangles = 0
        var classCounts: [String: Int] = [:]

        for snapshot in snapshots {
            let transform = snapshot.transform
            buffer.append("o mesh_\(snapshot.anchorId.prefix(8))\n")

            for localPos in snapshot.vertices {
                let world4 = transform * SIMD4<Float>(localPos.x, localPos.y, localPos.z, 1.0)
                buffer.append(String(format: "v %.5f %.5f %.5f\n", world4.x, world4.y, world4.z))
            }
            totalVertices += snapshot.vertices.count
            try flushIfNeeded()

            let triCount = snapshot.triangleIndices.count / 3
            for t in 0..<triCount {
                let i0 = snapshot.triangleIndices[t * 3] + vertexOffset
                let i1 = snapshot.triangleIndices[t * 3 + 1] + vertexOffset
                let i2 = snapshot.triangleIndices[t * 3 + 2] + vertexOffset
                buffer.append("f \(i0) \(i1) \(i2)\n")
            }
            totalTriangles += triCount

            for rawClass in snapshot.faceClassifications {
                let label = classificationName(rawClass)
                classCounts[label, default: 0] += 1
            }

            vertexOffset += UInt32(snapshot.vertices.count)
            try flushIfNeeded()
        }

        try flushIfNeeded(force: true)

        return MeshClassificationsRecord(
            coordinateFrame: "arkit_session_y_up_meters",
            meshAnchorCount: snapshots.count,
            totalVertices: totalVertices,
            totalTriangles: totalTriangles,
            faceClassCounts: classCounts
        )
    }

    /// Convenience wrapper accepting live `[ARMeshAnchor]` directly.
    public static func exportMeshAnchors(_ anchors: [ARMeshAnchor], to objURL: URL) throws -> MeshClassificationsRecord {
        let snapshots = snapshotMeshAnchors(anchors)
        return try exportSnapshots(snapshots, to: objURL)
    }

    private static func classificationName(_ raw: UInt8) -> String {
        switch ARMeshClassification(rawValue: Int(raw)) {
        case .wall: return "wall"
        case .floor: return "floor"
        case .ceiling: return "ceiling"
        case .table: return "table"
        case .seat: return "seat"
        case .window: return "window"
        case .door: return "door"
        case .some(.none): return "none"
        default: return "unknown_\(raw)"
        }
    }
}
