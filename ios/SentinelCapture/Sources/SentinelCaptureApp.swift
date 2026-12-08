import SwiftUI

@main
public struct SentinelCaptureApp: App {
    @ObservedObject private var themeManager = SentinelThemeManager.shared

    public init() {}

    public var body: some Scene {
        WindowGroup {
            RootShellView()
                .preferredColorScheme(.dark)
                .tint(SentinelTheme.accent)
                .environment(\.sentinelThemeId, themeManager.active.id)
                .onOpenURL { url in
                    Task {
                        _ = await StudioPairingManager.shared.handleScannedQRCode(url.absoluteString)
                    }
                }
        }
    }
}

private struct SentinelThemeIdKey: EnvironmentKey {
    static let defaultValue: String = SentinelPalette.millerSlate.id
}

private extension EnvironmentValues {
    var sentinelThemeId: String {
        get { self[SentinelThemeIdKey.self] }
        set { self[SentinelThemeIdKey.self] = newValue }
    }
}

/// Root single-screen camera shell with serialized hardware camera handoff among
/// Room (RoomPlan), Object (ObjectCapture), and Yard (ARKit + GPS) — preventing
/// iOS 27 / iPhone 18 Pro `AVCapturePhotoOutput` collisions when switching modes.
private struct RootShellView: View {
    @ObservedObject private var themeManager = SentinelThemeManager.shared
    @ObservedObject private var pairing = StudioPairingManager.shared
    @StateObject private var packageStore = PackageStore()
    @StateObject private var uploader = LanUploader()
    @StateObject private var outdoorManager = CaptureSessionManager()

    @State private var captureMode: SentinelCaptureMode = .room
    @State private var isTransitioningCamera: Bool = false
    @State private var transitionTask: Task<Void, Never>? = nil
    #if targetEnvironment(simulator)
    @State private var simDemoScreen: String? = {
        let args = ProcessInfo.processInfo.arguments
        if let idx = args.firstIndex(of: "--demo-screen"), idx + 1 < args.count {
            return args[idx + 1]
        }
        return nil
    }()
    #endif

    var body: some View {
        ZStack {
            SentinelTheme.bgPrimary.ignoresSafeArea()

            #if targetEnvironment(simulator)
            if simDemoScreen == "sessions" {
                SessionsBrowserView(
                    packageStore: packageStore,
                    uploader: uploader,
                    onRelocalizeFromWorldMap: { _ in }
                )
            } else if simDemoScreen == "settings" {
                SentinelSettingsView(packageStore: packageStore)
            } else {
                simCameraShell
            }
            #else
            cameraShell
            #endif
        }
        .onAppear {
            #if targetEnvironment(simulator)
            if simDemoScreen == "yard" {
                captureMode = .yard
            }
            packageStore.refresh()
            if simDemoScreen == nil {
                Task {
                    await pairing.syncFromMacIfPaired()
                }
            }
            #else
            packageStore.refresh()
            Task {
                await pairing.syncFromMacIfPaired()
            }
            #endif
        }
    }

    #if targetEnvironment(simulator)
    @ViewBuilder
    private var simCameraShell: some View {
        cameraShell
    }
    #endif

    @ViewBuilder
    private var cameraShell: some View {
            if !isTransitioningCamera {
                switch captureMode {
                case .room:
                    UnifiedRoomScannerView(
                        packageStore: packageStore,
                        uploader: uploader,
                        onSelectMode: switchMode
                    )
                case .object:
                    ObjectScannerView(
                        packageStore: packageStore,
                        uploader: uploader,
                        onSelectMode: switchMode
                    )
                case .yard:
                    ZStack {
                        #if targetEnvironment(simulator)
                        if let img = UIImage(contentsOfFile: packageStore.documentsDirectory.appendingPathComponent("demo_yard_backdrop.png").path) {
                            Color.clear
                                .background(
                                    Image(uiImage: img)
                                        .resizable()
                                        .scaledToFill()
                                )
                                .clipped()
                                .ignoresSafeArea()
                                .overlay(Color.black.opacity(0.18).ignoresSafeArea())
                            SentinelTiltCrosshairView(
                                pitchDeg: -3.0,
                                rollDeg: 0.2,
                                target: .houseExterior,
                                isTrackingNormal: true,
                                isAutoWalking: true
                            )
                        } else {
                            SharedARCameraView(
                                manager: outdoorManager,
                                markers: outdoorManager.sceneMarkers,
                                segments: outdoorManager.measurementSegments,
                                showMarkers: true,
                                showFeaturePoints: false,
                                onViewReady: {}
                            )
                            .ignoresSafeArea()
                        }
                        #else
                        SharedARCameraView(
                            manager: outdoorManager,
                            markers: outdoorManager.sceneMarkers,
                            segments: outdoorManager.measurementSegments,
                            showMarkers: true,
                            showFeaturePoints: false,
                            onViewReady: {
                                if outdoorManager.isSessionActive && outdoorManager.activeProfile.isOutdoor {
                                    outdoorManager.resumeCameraSessionIfActive()
                                } else {
                                    outdoorManager.startOutdoorPreviewOnly()
                                }
                            }
                        )
                        .ignoresSafeArea()
                        #endif

                        OutdoorCaptureView(
                            manager: outdoorManager,
                            packageStore: packageStore,
                            uploader: uploader,
                            onSelectMode: { next in
                                switchMode(next)
                            }
                        )
                    }
                }
            } else {
                // Clean brief hardware handoff veil (prevents overlapping ARSession / RoomPlan / ObjectCapture)
                VStack(spacing: 10) {
                    ProgressView()
                        .tint(SentinelTheme.accent)
                }
            }
    }

    private func switchMode(_ next: SentinelCaptureMode) {
        guard next != captureMode else { return }
        transitionTask?.cancel()
        // Unmount outgoing camera immediately without animating CAMetalLayer opacity so
        // RoomPlan / ObjectCapture / ARKit cleanly release AVCaptureSession before mount.
        isTransitioningCamera = true
        captureMode = next
        transitionTask = Task { @MainActor in
            try? await Task.sleep(nanoseconds: 550_000_000)
            guard !Task.isCancelled else { return }
            isTransitioningCamera = false
        }
    }
}
