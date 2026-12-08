import ARKit
import SceneKit
import SwiftUI
import UIKit

/// Native `ARSCNView` host for Yard / Outdoor ARKit capture.
/// Keeps `ARSCNView`'s own freshly created `ARSession` (never reassigning `view.session` across
/// destroyed views), which avoids both `ARKitCore`'s `-[ARSession setViewLayer:]` lock crash and
/// detached/black `ARSCNCameraBackground` feeds when switching Room ↔ Object ↔ Yard.
public final class SentinelARSCNView: ARSCNView {
    var onAttachedToWindow: (() -> Void)?
    private var didNotifyAttached = false

    public override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil {
            isPlaying = true
            if !didNotifyAttached {
                didNotifyAttached = true
                DispatchQueue.main.async { [weak self] in
                    guard let self, self.window != nil else { return }
                    self.isPlaying = true
                    self.onAttachedToWindow?()
                }
            }
        }
    }
}

public struct SharedARCameraView: UIViewRepresentable {
    let manager: CaptureSessionManager
    let markers: [SceneOverlayMarker]
    let segments: [MeasurementOverlaySegment]
    let showMarkers: Bool
    let showFeaturePoints: Bool
    var onViewReady: (() -> Void)?

    public init(
        manager: CaptureSessionManager,
        markers: [SceneOverlayMarker],
        segments: [MeasurementOverlaySegment],
        showMarkers: Bool,
        showFeaturePoints: Bool,
        onViewReady: (() -> Void)? = nil
    ) {
        self.manager = manager
        self.markers = markers
        self.segments = segments
        self.showMarkers = showMarkers
        self.showFeaturePoints = showFeaturePoints
        self.onViewReady = onViewReady
    }

    public func makeCoordinator() -> Coordinator {
        Coordinator(manager: manager)
    }

    public func makeUIView(context: Context) -> SentinelARSCNView {
        let view = SentinelARSCNView(frame: CGRect(x: 0, y: 0, width: 393, height: 852))
        view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.backgroundColor = .black
        view.automaticallyUpdatesLighting = true
        view.antialiasingMode = .multisampling2X
        view.rendersCameraGrain = false
        view.rendersMotionBlur = false
        view.isPlaying = true

        // Bind ARSCNView's own native ARSession directly to CaptureSessionManager so SceneKit's
        // Metal camera feed background stays natively attached on every mount.
        manager.attachCameraSession(view.session)
        let readyCallback = onViewReady
        view.onAttachedToWindow = {
            readyCallback?()
        }
        return view
    }

    public func updateUIView(_ uiView: SentinelARSCNView, context: Context) {
        if uiView.window != nil && !uiView.isPlaying {
            uiView.isPlaying = true
        }
        uiView.debugOptions = (showMarkers && showFeaturePoints) ? [.showFeaturePoints] : []
        context.coordinator.sync(
            markers: showMarkers ? markers : [],
            segments: showMarkers ? segments : [],
            in: uiView.scene.rootNode
        )
    }

    public static func dismantleUIView(_ uiView: SentinelARSCNView, coordinator: Coordinator) {
        uiView.onAttachedToWindow = nil
        uiView.isPlaying = false
        uiView.session.pause()
        coordinator.manager.detachCameraSession(uiView.session)
    }

    public final class Coordinator {
        let manager: CaptureSessionManager
        private var markerNodes: [String: SCNNode] = [:]
        private var segmentNodes: [String: SCNNode] = [:]

        init(manager: CaptureSessionManager) {
            self.manager = manager
        }

        func sync(
            markers: [SceneOverlayMarker],
            segments: [MeasurementOverlaySegment],
            in rootNode: SCNNode
        ) {
            let wantedMarkerIds = Set(markers.map(\.id))
            for (id, node) in markerNodes where !wantedMarkerIds.contains(id) {
                node.removeFromParentNode()
                markerNodes.removeValue(forKey: id)
            }

            for marker in markers where markerNodes[marker.id] == nil {
                let sphere = SCNSphere(radius: marker.kind == .apriltag ? 0.018 : 0.014)
                let mat = SCNMaterial()
                mat.diffuse.contents = color(for: marker.kind)
                mat.lightingModel = .constant
                sphere.materials = [mat]
                let node = SCNNode(geometry: sphere)
                node.simdPosition = marker.position
                rootNode.addChildNode(node)
                markerNodes[marker.id] = node
            }

            let wantedSegmentIds = Set(segments.map(\.id))
            for (id, node) in segmentNodes where !wantedSegmentIds.contains(id) {
                node.removeFromParentNode()
                segmentNodes.removeValue(forKey: id)
            }

            for seg in segments where segmentNodes[seg.id] == nil {
                let node = makeLineNode(from: seg.start, to: seg.end)
                rootNode.addChildNode(node)
                segmentNodes[seg.id] = node
            }
        }

        private func color(for kind: SceneOverlayMarker.Kind) -> UIColor {
            switch kind {
            case .apriltag: return UIColor(red: 0.557, green: 0.753, blue: 0.486, alpha: 1.0)
            case .landmark: return UIColor(red: 0.980, green: 0.741, blue: 0.184, alpha: 1.0)
            case .annotation: return UIColor(red: 0.827, green: 0.525, blue: 0.608, alpha: 1.0)
            case .measurePending: return UIColor(red: 0.996, green: 0.502, blue: 0.098, alpha: 1.0)
            case .measurePoint: return UIColor(red: 0.722, green: 0.733, blue: 0.149, alpha: 1.0)
            }
        }

        private func makeLineNode(from start: SIMD3<Float>, to end: SIMD3<Float>) -> SCNNode {
            let delta = end - start
            let length = simd_length(delta)
            guard length > 0.001 else { return SCNNode() }
            let cylinder = SCNCylinder(radius: 0.003, height: CGFloat(length))
            let mat = SCNMaterial()
            mat.diffuse.contents = UIColor(red: 0.722, green: 0.733, blue: 0.149, alpha: 1.0)
            mat.lightingModel = .constant
            cylinder.materials = [mat]
            let node = SCNNode(geometry: cylinder)
            node.simdPosition = (start + end) * 0.5
            let up = SIMD3<Float>(0, 1, 0)
            let dir = simd_normalize(delta)
            node.simdOrientation = simd_quatf(from: up, to: dir)
            return node
        }
    }
}
