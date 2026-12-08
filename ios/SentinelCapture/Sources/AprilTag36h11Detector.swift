import CoreVideo
import Foundation
import Vision

/// Result of a local on-device AprilTag `36h11` detection (`IDs 00-09`, `0.150 m` physical black border).
public struct DetectedAprilTag: Sendable, Identifiable, Equatable {
    public var id: Int { tagId }
    public let tagId: Int
    public let controlPointId: String
    /// Normalized `(0...1, 0...1)` center in `ARFrame.capturedImage` coordinates (top-left origin),
    /// ready to pass directly to `ARFrame.raycastQuery(from:allowing:alignment:)`.
    public let normalizedImageCenter: CGPoint
    public let hammingDistance: Int
    public let physicalBorderMeters: Double
}

/// Zero-dependency, 100% local iOS detector for Sentinel's printed AprilTag `36h11` fiducials (`IDs 00–09`).
/// Uses Apple's Vision `VNDetectRectanglesRequest` for fast quadrilateral localization followed by exact
/// projective homography sampling on the Y-luma plane of `ARFrame.capturedImage`.
public enum AprilTag36h11Detector {

    /// Exact 36-bit payloads (`1` = white, `0` = black, row-major 6x6 inner grid, MSB first)
    /// verified directly against `docs/fiducials/sentinel_apriltag_36h11_150mm_ids_00_09.pdf`.
    private static let canonicalCodes: [(id: Int, code: UInt64)] = [
        (0, 0xd5d628584),
        (1, 0xd97f18b49),
        (2, 0xdd280910e),
        (3, 0xe479e9c98),
        (4, 0xebcbca822),
        (5, 0xf31dab3ac),
        (6, 0x056a5d085),
        (7, 0x054feeac9),
        (8, 0x01eeaee71),
        (9, 0x03e779220),
    ]

    /// Precomputed all 4 90-degree rotations for each of the 10 printed tags.
    private static let rotatedLookup: [(id: Int, code: UInt64)] = {
        var entries: [(Int, UInt64)] = []
        for item in canonicalCodes {
            var c = item.code
            for _ in 0..<4 {
                entries.append((item.id, c))
                c = rotate6x6CW(c)
            }
        }
        return entries
    }()

    /// Detects printed Sentinel AprilTag `36h11` markers (`IDs 00–09`) from an ARKit YCbCr `CVPixelBuffer`.
    /// Safe to invoke on a background queue; locks the pixel buffer read-only for luma sampling.
    public static func detect(in pixelBufferBox: SendablePixelBuffer) -> [DetectedAprilTag] {
        let buffer = pixelBufferBox.buffer
        let request = VNDetectRectanglesRequest()
        request.minimumAspectRatio = 0.45
        request.maximumAspectRatio = 1.0
        request.quadratureTolerance = 35.0
        request.minimumSize = 0.04
        request.minimumConfidence = 0.55
        request.maximumObservations = 10

        let handler = VNImageRequestHandler(cvPixelBuffer: buffer, orientation: .up, options: [:])
        do {
            try handler.perform([request])
        } catch {
            return []
        }

        guard let observations = request.results, !observations.isEmpty else {
            return []
        }

        CVPixelBufferLockBaseAddress(buffer, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }

        let isPlanar = CVPixelBufferIsPlanar(buffer)
        let width: Int
        let height: Int
        let bytesPerRow: Int
        let lumaBase: UnsafePointer<UInt8>

        if isPlanar {
            guard let ptr = CVPixelBufferGetBaseAddressOfPlane(buffer, 0) else { return [] }
            width = CVPixelBufferGetWidthOfPlane(buffer, 0)
            height = CVPixelBufferGetHeightOfPlane(buffer, 0)
            bytesPerRow = CVPixelBufferGetBytesPerRowOfPlane(buffer, 0)
            lumaBase = UnsafePointer(ptr.assumingMemoryBound(to: UInt8.self))
        } else {
            guard let ptr = CVPixelBufferGetBaseAddress(buffer) else { return [] }
            width = CVPixelBufferGetWidth(buffer)
            height = CVPixelBufferGetHeight(buffer)
            bytesPerRow = CVPixelBufferGetBytesPerRow(buffer)
            lumaBase = UnsafePointer(ptr.assumingMemoryBound(to: UInt8.self))
        }

        guard width > 32, height > 32 else { return [] }

        var detectedById: [Int: DetectedAprilTag] = [:]

        for obs in observations {
            // Convert Vision normalized coords (bottom-left origin) to top-left pixel coords.
            let p0 = CGPoint(x: obs.topLeft.x * CGFloat(width), y: (1.0 - obs.topLeft.y) * CGFloat(height))
            let p1 = CGPoint(x: obs.topRight.x * CGFloat(width), y: (1.0 - obs.topRight.y) * CGFloat(height))
            let p2 = CGPoint(x: obs.bottomRight.x * CGFloat(width), y: (1.0 - obs.bottomRight.y) * CGFloat(height))
            let p3 = CGPoint(x: obs.bottomLeft.x * CGFloat(width), y: (1.0 - obs.bottomLeft.y) * CGFloat(height))

            guard let H = QuadHomography(p0: p0, p1: p1, p2: p2, p3: p3) else { continue }

            // Check both scale 1.0 (detected exact 8x8 black border) and inset 0.1..0.9
            // (in case Vision locked onto the 10x10 gray outer cut border on the printed card).
            let scales: [(origin: Double, span: Double)] = [
                (0.0, 1.0),
                (0.1, 0.8),
            ]

            for scale in scales {
                if let match = decodeGrid(
                    homography: H,
                    origin: scale.origin,
                    span: scale.span,
                    lumaBase: lumaBase,
                    width: width,
                    height: height,
                    bytesPerRow: bytesPerRow,
                    isPlanar: isPlanar
                ) {
                    let centerPx = H.map(u: 0.5, v: 0.5)
                    let normCenter = CGPoint(
                        x: min(max(centerPx.x / Double(width), 0.0), 1.0),
                        y: min(max(centerPx.y / Double(height), 0.0), 1.0)
                    )
                    let tag = DetectedAprilTag(
                        tagId: match.id,
                        controlPointId: SentinelCaptureVocabulary.aprilTagControlPointId(match.id),
                        normalizedImageCenter: normCenter,
                        hammingDistance: match.hamming,
                        physicalBorderMeters: SentinelCaptureVocabulary.aprilTagPhysicalBorderM
                    )
                    if let existing = detectedById[tag.tagId] {
                        if tag.hammingDistance < existing.hammingDistance {
                            detectedById[tag.tagId] = tag
                        }
                    } else {
                        detectedById[tag.tagId] = tag
                    }
                    break
                }
            }
        }

        return detectedById.values.sorted { $0.tagId < $1.tagId }
    }

    private static func decodeGrid(
        homography H: QuadHomography,
        origin: Double,
        span: Double,
        lumaBase: UnsafePointer<UInt8>,
        width: Int,
        height: Int,
        bytesPerRow: Int,
        isPlanar: Bool
    ) -> (id: Int, hamming: Int)? {
        var samples = [Double](repeating: 0, count: 64)
        var minVal = 255.0
        var maxVal = 0.0

        for r in 0..<8 {
            for c in 0..<8 {
                let u = origin + span * ((Double(c) + 0.5) / 8.0)
                let v = origin + span * ((Double(r) + 0.5) / 8.0)
                let val = sampleLuma5Pt(
                    homography: H,
                    u: u,
                    v: v,
                    delta: span * 0.02,
                    lumaBase: lumaBase,
                    width: width,
                    height: height,
                    bytesPerRow: bytesPerRow,
                    isPlanar: isPlanar
                )
                samples[r * 8 + c] = val
                if val < minVal { minVal = val }
                if val > maxVal { maxVal = val }
            }
        }

        // Require reasonable black-to-white contrast to reject flat surfaces.
        guard (maxVal - minVal) >= 35.0 else { return nil }
        let threshold = (minVal + maxVal) * 0.5

        // Verify the 28 outer border cells are black (allow at most 2 noisy cells).
        var borderErrors = 0
        for r in 0..<8 {
            for c in 0..<8 {
                if r == 0 || r == 7 || c == 0 || c == 7 {
                    if samples[r * 8 + c] >= threshold {
                        borderErrors += 1
                        if borderErrors > 2 { return nil }
                    }
                }
            }
        }

        // Extract inner 6x6 = 36 bits (1 = white, 0 = black).
        var observedBits: UInt64 = 0
        for r in 1...6 {
            for c in 1...6 {
                let isWhite: UInt64 = samples[r * 8 + c] >= threshold ? 1 : 0
                observedBits = (observedBits << 1) | isWhite
            }
        }

        // Match against all 4 rotations of IDs 00-09 (tag36h11 minimum Hamming distance is 11).
        var bestId: Int = -1
        var bestHamming: Int = 99
        for entry in rotatedLookup {
            let dist = (observedBits ^ entry.code).nonzeroBitCount
            if dist < bestHamming {
                bestHamming = dist
                bestId = entry.id
            }
        }

        guard bestId >= 0, bestHamming <= 2 else { return nil }
        return (bestId, bestHamming)
    }

    private static func sampleLuma5Pt(
        homography H: QuadHomography,
        u: Double,
        v: Double,
        delta: Double,
        lumaBase: UnsafePointer<UInt8>,
        width: Int,
        height: Int,
        bytesPerRow: Int,
        isPlanar: Bool
    ) -> Double {
        let offsets: [(Double, Double)] = [
            (0, 0), (-delta, 0), (delta, 0), (0, -delta), (0, delta)
        ]
        var sum = 0.0
        for (du, dv) in offsets {
            let pt = H.map(u: u + du, v: v + dv)
            let x = min(max(Int(pt.x.rounded()), 0), width - 1)
            let y = min(max(Int(pt.y.rounded()), 0), height - 1)
            if isPlanar {
                sum += Double(lumaBase[y * bytesPerRow + x])
            } else {
                // Fallback BGRA/RGBA luma approximation
                let idx = y * bytesPerRow + x * 4
                let b = Double(lumaBase[idx])
                let g = Double(lumaBase[idx + 1])
                let r = Double(lumaBase[idx + 2])
                sum += 0.299 * r + 0.587 * g + 0.114 * b
            }
        }
        return sum / 5.0
    }

    /// Rotates a 36-bit 6x6 grid 90 degrees clockwise.
    private static func rotate6x6CW(_ code: UInt64) -> UInt64 {
        var out: UInt64 = 0
        for r in 0..<6 {
            for c in 0..<6 {
                let srcR = 5 - c
                let srcC = r
                let srcBitIdx = 35 - (srcR * 6 + srcC)
                let bit = (code >> srcBitIdx) & 1
                out = (out << 1) | bit
            }
        }
        return out
    }

    /// Exact closed-form projective homography mapping unit square `[0,1] x [0,1]` to 4 image corners.
    private struct QuadHomography {
        let a, b, c, d, e, f, g, h: Double

        init?(p0: CGPoint, p1: CGPoint, p2: CGPoint, p3: CGPoint) {
            let x0 = Double(p0.x), y0 = Double(p0.y)
            let x1 = Double(p1.x), y1 = Double(p1.y)
            let x2 = Double(p2.x), y2 = Double(p2.y)
            let x3 = Double(p3.x), y3 = Double(p3.y)

            let dx1 = x1 - x2
            let dx2 = x3 - x2
            let dx3 = x0 - x1 + x2 - x3
            let dy1 = y1 - y2
            let dy2 = y3 - y2
            let dy3 = y0 - y1 + y2 - y3

            let det = dx1 * dy2 - dx2 * dy1
            guard abs(det) > 1e-6 else { return nil }

            self.g = (dx3 * dy2 - dx2 * dy3) / det
            self.h = (dx1 * dy3 - dx3 * dy1) / det
            self.a = x1 - x0 + g * x1
            self.b = x3 - x0 + h * x3
            self.c = x0
            self.d = y1 - y0 + g * y1
            self.e = y3 - y0 + h * y3
            self.f = y0
        }

        func map(u: Double, v: Double) -> (x: Double, y: Double) {
            let w = g * u + h * v + 1.0
            return ((a * u + b * v + c) / w, (d * u + e * v + f) / w)
        }
    }
}
