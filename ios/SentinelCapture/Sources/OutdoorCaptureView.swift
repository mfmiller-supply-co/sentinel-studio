import ARKit
import SceneKit
import SwiftUI
import UIKit

/// Mode 2: Dedicated Outdoor & Property Capture HUD (Gruvbox Dark).
/// Tuned for house exterior photogrammetry (`ext`) and whole-property walks (`site`):
/// - True-North alignment (`ARConfiguration.WorldAlignment.gravityAndHeading`)
/// - Zero indoor mesh RAM bloat (`sceneReconstruction = []`)
/// - Smart near-field LiDAR depth (kept on close-ups, skipped on far yard shots)
/// - Continuous 1 Hz GPS breadcrumb track (`outdoor/gps_track.geojson`) + 1-tap property pins
/// - Photogrammetry-tuned hands-free Auto-Walk (`1.2 m / 15°` for House, `2.5 m / 28°` for Property)
public struct OutdoorCaptureView: View {
    @ObservedObject var manager: CaptureSessionManager
    @ObservedObject var packageStore: PackageStore
    @ObservedObject var uploader: LanUploader
    var onSelectMode: ((SentinelCaptureMode) -> Void)? = nil

    @AppStorage("sentinelStudioBaseURL") private var studioURLString: String = "http://sentinel-studio.local:8765"
    @StateObject private var voiceRecorder = VoiceTagRecorder()
    @State private var selectedProfile: CaptureEnvironmentProfile = .outdoorExterior
    @State private var spaceHint: String = "house-exterior"
    @State private var statusBanner: String = "Tap Auto-Walk or capture manually"
    @State private var shutterFlash: Bool = false
    @State private var shutterPressed: Bool = false
    @State private var showPinSheet: Bool = false
    @State private var showOutdoorSetupSheet: Bool = false
    @State private var showFieldGuide: Bool = false
    @State private var showSessionsSheet: Bool = false
    @State private var showSettingsSheet: Bool = false
    @State private var isRadarExpanded: Bool = false
    @State private var finalizedSummary: FinalizedPackageSummary?

    private var isRecordingOutdoor: Bool {
        manager.isSessionActive && manager.activeProfile.isOutdoor
    }

    public init(
        manager: CaptureSessionManager,
        packageStore: PackageStore,
        uploader: LanUploader,
        onSelectMode: ((SentinelCaptureMode) -> Void)? = nil
    ) {
        self.manager = manager
        self.packageStore = packageStore
        self.uploader = uploader
        self.onSelectMode = onSelectMode
    }

    private var hasUnsavedIndoorSession: Bool {
        manager.isSessionActive && !manager.activeProfile.isOutdoor && manager.capturedFrameCount > 0
    }

    public var body: some View {
        ZStack {
            // Subtle bottom-only readability scrim (exact same rhythm as Room & Object!)
            VStack(spacing: 0) {
                if isRecordingOutdoor {
                    LinearGradient(
                        colors: [Color.black.opacity(0.45), Color.clear],
                        startPoint: .top,
                        endPoint: .bottom
                    )
                    .frame(height: 90)
                }
                Spacer()
                LinearGradient(
                    colors: [Color.clear, Color.black.opacity(0.72)],
                    startPoint: .top,
                    endPoint: .bottom
                )
                .frame(height: isRecordingOutdoor ? 220 : 185)
            }
            .ignoresSafeArea()
            .allowsHitTesting(false)

            if shutterFlash {
                SentinelTheme.fgPrimary.opacity(0.32)
                    .ignoresSafeArea()
                    .allowsHitTesting(false)
            }

            // Center optical tilt-guided crosshair (always dead-center on camera frame; lights up green in ideal angle!)
            if manager.cameraErrorMessage == nil && !uploader.isUploading && manager.cameraFeedReady {
                SentinelTiltCrosshairView(
                    pitchDeg: manager.cameraPitchDeg,
                    rollDeg: manager.cameraRollDeg,
                    target: selectedProfile == .outdoorExterior ? .houseExterior : .yardTerrain,
                    isTrackingNormal: manager.trackingStateLabel == "normal",
                    isAutoWalking: manager.isAutoWalkActive
                )
            }

            VStack(spacing: 10) {
                // Only show passive top telemetry whisper while actively recording (zero bars when idle!)
                if isRecordingOutdoor {
                    HStack(alignment: .top, spacing: 8) {
                        VStack(alignment: .leading, spacing: 6) {
                            topTelemetryWhisper
                            if manager.isAutoWalkActive && manager.isMotionTooFast {
                                HStack(spacing: 5) {
                                    Image(systemName: "hand.raised.fill")
                                        .font(.system(size: 10, weight: .bold))
                                    Text("BLUR GUARD · SLOW DOWN")
                                        .font(.system(size: 10, weight: .bold, design: .monospaced))
                                }
                                .foregroundStyle(SentinelTheme.bgPrimary)
                                .padding(.horizontal, 10)
                                .padding(.vertical, 4)
                                .background(SentinelTheme.yellow, in: Capsule())
                            }
                        }
                        Spacer(minLength: 4)
                        YardBreadcrumbRadarView(
                            breadcrumbs: manager.radarBreadcrumbs,
                            waypoints: manager.outdoorWaypoints,
                            currentLocation: manager.latestLocationPrior,
                            isExpanded: $isRadarExpanded
                        )
                    }
                    .padding(.horizontal, 14)
                }

                Spacer()

                if let camErr = manager.cameraErrorMessage {
                    VStack(spacing: 10) {
                        HStack(spacing: 8) {
                            Image(systemName: "video.slash.fill")
                                .foregroundStyle(SentinelTheme.accent)
                            Text(camErr)
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(SentinelTheme.fgBright)
                                .multilineTextAlignment(.center)
                        }
                        Button {
                            manager.retryCameraPreview()
                        } label: {
                            Label("Retry Camera", systemImage: "arrow.clockwise")
                                .font(.caption.bold())
                                .foregroundStyle(SentinelTheme.bgPrimary)
                                .padding(.horizontal, 14)
                                .padding(.vertical, 7)
                                .background(SentinelTheme.accent, in: Capsule())
                        }
                        .buttonStyle(.plain)
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 12)
                    .sentinelGlassDock(cornerRadius: 16)
                    .padding(.horizontal, 24)
                    Spacer()
                } else if isRecordingOutdoor {
                    Spacer()
                }

                // Live upload progress HUD card
                if uploader.isUploading {
                    VStack(spacing: 6) {
                        HStack(spacing: 8) {
                            ProgressView()
                                .controlSize(.small)
                                .tint(SentinelTheme.accent)
                            Text("Uploading · \(Int(uploader.uploadProgress * 100))%")
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(SentinelTheme.fgBright)
                            Spacer()
                            Button("Cancel") {
                                uploader.cancelUpload()
                                statusBanner = "Upload cancelled — saved locally"
                            }
                            .font(.caption2.bold())
                            .foregroundStyle(SentinelTheme.red)
                        }
                        ProgressView(value: uploader.uploadProgress)
                            .tint(SentinelTheme.accent)
                    }
                    .padding(.horizontal, 14)
                    .padding(.vertical, 10)
                    .sentinelGlassDock(cornerRadius: 16)
                    .padding(.horizontal, 16)
                }

                if isRecordingOutdoor {
                    if voiceRecorder.isListening || voiceRecorder.statusError != nil {
                        HStack(spacing: 8) {
                            Circle()
                                .fill(voiceRecorder.isListening ? SentinelTheme.accent : SentinelTheme.red)
                                .frame(width: 8, height: 8)
                            Text(
                                voiceRecorder.statusError
                                    ?? (voiceRecorder.transcript.isEmpty ? "Listening… speak utility / yard note" : voiceRecorder.transcript)
                            )
                            .font(.system(size: 12, weight: .medium))
                            .foregroundStyle(SentinelTheme.fgBright)
                            .lineLimit(2)
                        }
                        .padding(.horizontal, 12)
                        .padding(.vertical, 7)
                        .sentinelHudPill()
                        .padding(.horizontal, 16)
                    }
                    // Active Walk / Capture controls (matches Room's active scan bar 1:1!)
                    outdoorToolsBar
                    outdoorBottomDock
                } else {
                    // Idle state: identical single-row Liquid Glass layout to Room & Object!
                    idleOutdoorDock

                    SentinelThumbDeck(
                        activeMode: .yard,
                        packageCount: packageStore.packages.count,
                        onSelectMode: { next in
                            manager.stopAutoWalk()
                            manager.pauseCameraSession()
                            onSelectMode?(next)
                        },
                        onOpenScans: {
                            packageStore.refresh()
                            showSessionsSheet = true
                        },
                        onOpenSettings: {
                            showSettingsSheet = true
                        }
                    )
                    .padding(.horizontal, 16)
                }
            }
            .padding(.top, 8)
            .padding(.bottom, 12)
        }
        .onAppear {
            UIApplication.shared.isIdleTimerDisabled = true
            packageStore.refresh()
            if manager.isSessionActive && manager.activeProfile.isOutdoor {
                selectedProfile = manager.activeProfile
                spaceHint = manager.activeSpaceHint
            }
        }
        .onDisappear {
            UIApplication.shared.isIdleTimerDisabled = false
            manager.stopAutoWalk()
            manager.pauseCameraSession()
        }
        .sheet(isPresented: $showSettingsSheet, onDismiss: {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) {
                if isRecordingOutdoor {
                    manager.resumeCameraSessionIfActive()
                } else {
                    manager.startOutdoorPreviewOnly()
                }
            }
        }) {
            SentinelSettingsView(
                packageStore: packageStore,
                onPrepareForCameraModal: {
                    manager.stopAutoWalk()
                    manager.pauseCameraSession()
                }
            )
            .presentationBackground(SentinelTheme.bgPrimary)
        }
        .sheet(isPresented: $showSessionsSheet) {
            SessionsBrowserView(
                packageStore: packageStore,
                uploader: uploader,
                onRelocalizeFromWorldMap: { _ in
                    showSessionsSheet = false
                }
            )
            .presentationBackground(SentinelTheme.bgPrimary)
        }
        .sheet(isPresented: $showPinSheet) {
            OutdoorPinSheet(
                location: manager.latestLocationPrior,
                existingWaypoints: manager.outdoorWaypoints,
                onPin: { label, layer, notes in
                    if let wp = manager.dropOutdoorWaypoint(label: label, layer: layer, notes: notes) {
                        triggerHaptic(.success)
                        statusBanner = "Pinned '\(wp.label)' + saved GPS & photo"
                    }
                }
            )
            .presentationDetents([.medium, .large])
            .presentationBackground(SentinelTheme.bgPrimary)
        }
        .sheet(isPresented: $showOutdoorSetupSheet) {
            OutdoorSetupSheet(
                selectedProfile: $selectedProfile,
                spaceHint: $spaceHint,
                onStart: {
                    startOutdoorSession(profile: selectedProfile, customSpace: spaceHint)
                }
            )
            .presentationDetents([.medium])
            .presentationBackground(SentinelTheme.bgPrimary)
        }
        .sheet(isPresented: $showFieldGuide) {
            FieldGuideView()
                .presentationDetents([.large])
                .presentationBackground(SentinelTheme.bgPrimary)
        }
        .alert("Outdoor Package Saved", isPresented: Binding(
            get: { finalizedSummary != nil },
            set: { if !$0 { finalizedSummary = nil } }
        )) {
            if let summary = finalizedSummary {
                Button("Upload to Studio") {
                    finalizedSummary = nil
                    manager.startOutdoorPreviewOnly()
                    Task {
                        statusBanner = "Uploading \(summary.packageId) to Studio..."
                        await uploadOutdoorPackage(packageURL: summary.packageURL)
                    }
                }
            }
            Button("Start Another Walk") {
                finalizedSummary = nil
                startOutdoorSession(profile: selectedProfile, customSpace: nil)
            }
            Button("Done", role: .cancel) {
                finalizedSummary = nil
                manager.startOutdoorPreviewOnly()
            }
        } message: {
            if let s = finalizedSummary {
                Text(
                    """
                    \(s.packageId).scpkg
                    Photos: \(s.frameCount) • Pins: \(s.annotationCount)
                    Walked: \(String(format: "%.0f m (%.0f ft)", s.walkedDistanceM, s.walkedDistanceM * 3.28084))
                    GPS Track GeoJSON: \(s.hasGpsTrack ? "Saved (outdoor/gps_track.geojson)" : "No GPS fix")
                    """
                )
            }
        }
    }

    // MARK: - Passive Top Telemetry Whisper (Zero buttons up high!)

    private var topTelemetryWhisper: some View {
        HStack(spacing: 8) {
            Circle()
                .fill(manager.isAutoWalkActive ? SentinelTheme.accent : gpsQualityColor)
                .frame(width: 6, height: 6)
            Text(selectedProfile == .outdoorExterior ? "House" : "Yard")
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(SentinelTheme.fgBright)
            Text("·")
                .foregroundStyle(SentinelTheme.fgMuted)
            Text(gpsAccuracyShort)
                .font(.system(size: 11, weight: .medium, design: .monospaced))
                .foregroundStyle(SentinelTheme.fgPrimary)
            Text(headingShort)
                .font(.system(size: 11, weight: .medium, design: .monospaced))
                .foregroundStyle(SentinelTheme.fgMuted)
            Text("·")
                .foregroundStyle(SentinelTheme.fgMuted)
            Text("\(manager.capturedFrameCount)")
                .font(.system(size: 11, weight: .semibold, design: .monospaced))
                .foregroundStyle(SentinelTheme.fgBright)
            Text(String(format: "%.0fm", manager.walkedDistanceM))
                .font(.system(size: 11, weight: .medium, design: .monospaced))
                .foregroundStyle(SentinelTheme.fgMuted)
        }
        .padding(.horizontal, 12)
        .frame(height: 30)
        .sentinelHudPill()
    }

    private var unsavedIndoorWarningBanner: some View {
        HStack(spacing: 10) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(SentinelTheme.bgPrimary)
            Text("Indoor session has \(manager.capturedFrameCount) unsaved frames.")
                .font(.caption2.bold())
                .foregroundStyle(SentinelTheme.bgPrimary)
            Spacer()
            Button("Switch Anyway") {
                startOutdoorSession(profile: selectedProfile, customSpace: nil)
            }
            .font(.caption2.bold())
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(SentinelTheme.bgPrimary, in: Capsule())
            .foregroundStyle(SentinelTheme.yellow)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(SentinelTheme.yellow, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .padding(.horizontal, 14)
    }

    // MARK: - Idle Outdoor Dock (Matches Room & Object Idle Dock 1:1!)

    private var idleOutdoorDock: some View {
        HStack(spacing: 10) {
            Button {
                showOutdoorSetupSheet = true
            } label: {
                HStack(spacing: 8) {
                    Image(systemName: selectedProfile == .outdoorExterior ? "house" : "tree")
                        .font(.system(size: 13, weight: .medium))
                        .foregroundStyle(SentinelTheme.accent)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(selectedProfile == .outdoorExterior ? "House Exterior" : "Yard & Terrain")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(SentinelTheme.fgBright)
                            .lineLimit(1)
                        Text("GPS \(gpsAccuracyShort) · \(headingShort)")
                            .font(.system(size: 11, weight: .medium))
                            .foregroundStyle(SentinelTheme.fgMuted)
                    }
                    Spacer(minLength: 4)
                    Image(systemName: "chevron.up.chevron.down")
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(SentinelTheme.fgMuted)
                }
                .padding(.horizontal, 14)
                .frame(height: 44)
                .frame(maxWidth: .infinity)
                .sentinelHudPill()
            }
            .buttonStyle(.plain)

            Button {
                StudioPairingManager.shared.triggerImpactHaptic(.medium)
                startOutdoorSession(profile: selectedProfile, customSpace: spaceHint)
            } label: {
                HStack(spacing: 6) {
                    Circle()
                        .fill(SentinelTheme.bgPrimary)
                        .frame(width: 8, height: 8)
                    Text("Start")
                        .font(.system(size: 14, weight: .semibold))
                }
                .foregroundStyle(SentinelTheme.bgPrimary)
                .padding(.horizontal, 22)
                .frame(height: 44)
                .background(SentinelTheme.accent, in: Capsule())
            }
            .buttonStyle(.plain)
        }
        .padding(.horizontal, 16)
    }

    private var outdoorToolsBar: some View {
        HStack(spacing: 8) {
            Button {
                manager.cancelActiveSession()
            } label: {
                Text("Cancel")
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(SentinelTheme.fgMuted)
                    .padding(.horizontal, 12)
                    .frame(height: 32)
                    .sentinelHudPill()
            }
            .buttonStyle(.plain)

            Button {
                showPinSheet = true
            } label: {
                HStack(spacing: 5) {
                    Image(systemName: "mappin")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(SentinelTheme.accent)
                    Text(manager.outdoorWaypoints.isEmpty ? "Pin" : "Pin (\(manager.outdoorWaypoints.count))")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(SentinelTheme.fgBright)
                }
                .padding(.horizontal, 13)
                .frame(height: 32)
                .sentinelHudPill()
            }
            .buttonStyle(.plain)

            Button {
                if !manager.isSessionActive || !manager.activeProfile.isOutdoor {
                    startOutdoorSession(profile: selectedProfile, customSpace: nil)
                }
                if let wp = manager.dropOutdoorWaypoint(
                    label: "Doorway Bridge",
                    layer: "architectural",
                    notes: "Open exterior doorway tie point linking exterior photogrammetry to interior LiDAR"
                ) {
                    triggerHaptic(.success)
                    statusBanner = "Captured Doorway Bridge (\(wp.frameId ?? "ok"))"
                }
            } label: {
                HStack(spacing: 5) {
                    Image(systemName: "door.left.hand.open")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(SentinelTheme.fgMuted)
                    Text("Door")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(SentinelTheme.fgBright)
                }
                .padding(.horizontal, 13)
                .frame(height: 32)
                .sentinelHudPill()
            }
            .buttonStyle(.plain)

            Button {
                voiceRecorder.toggleListening { spoken in
                    _ = manager.addAnnotation(
                        label: spoken,
                        layer: "voice_note",
                        linkedElementId: nil,
                        notes: "Walk-and-talk voice note",
                        attachToFrame: true,
                        captureFrameNow: true,
                        raycastAtCrosshair: true
                    )
                    triggerHaptic(.success)
                    statusBanner = "Saved voice note"
                }
            } label: {
                HStack(spacing: 5) {
                    Image(systemName: voiceRecorder.isListening ? "stop.circle.fill" : "mic.fill")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(voiceRecorder.isListening ? SentinelTheme.bgPrimary : SentinelTheme.accent)
                    Text(voiceRecorder.isListening ? "Save" : "Voice")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(voiceRecorder.isListening ? SentinelTheme.bgPrimary : SentinelTheme.fgBright)
                }
                .padding(.horizontal, 12)
                .frame(height: 32)
                .background(voiceRecorder.isListening ? SentinelTheme.accent : Color.clear, in: Capsule())
                .sentinelHudPill()
            }
            .buttonStyle(.plain)
        }
        .padding(.horizontal, 16)
    }

    private var outdoorBottomDock: some View {
        HStack {
            // Left: Auto-Walk Toggle
            Button {
                if !manager.isSessionActive || !manager.activeProfile.isOutdoor {
                    startOutdoorSession(profile: selectedProfile, customSpace: nil)
                }
                manager.toggleAutoWalk()
                triggerHaptic(manager.isAutoWalkActive ? .success : .light)
                let spacing = selectedProfile == .outdoorExterior ? "1.2m" : "2.5m"
                statusBanner = manager.isAutoWalkActive
                    ? "Auto-Walk ON (\(spacing))"
                    : "Auto-Walk paused"
            } label: {
                HStack(spacing: 6) {
                    Image(systemName: manager.isAutoWalkActive ? "pause.fill" : "figure.walk")
                        .font(.system(size: 12, weight: .semibold))
                    Text(manager.isAutoWalkActive ? "Pause" : "Walk")
                        .font(.system(size: 13, weight: .semibold))
                }
                .foregroundStyle(manager.isAutoWalkActive ? SentinelTheme.bgPrimary : SentinelTheme.fgBright)
                .padding(.horizontal, 16)
                .frame(height: 38)
                .background(
                    manager.isAutoWalkActive ? SentinelTheme.accent : Color.clear,
                    in: Capsule()
                )
                .sentinelHudPill()
            }
            .buttonStyle(.plain)

            Spacer()

            // Center: Crisp Geotagged Shutter
            Button {
                withAnimation(.easeOut(duration: 0.08)) { shutterPressed = true }
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) {
                    withAnimation(.spring(response: 0.25)) { shutterPressed = false }
                }

                if !manager.isSessionActive || !manager.activeProfile.isOutdoor {
                    startOutdoorSession(profile: selectedProfile, customSpace: nil)
                }
                if let fid = manager.captureSynchronizedPhoto(allowDegradedTracking: true) {
                    triggerHaptic(.medium)
                    withAnimation(.easeOut(duration: 0.1)) { shutterFlash = true }
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) {
                        withAnimation(.easeIn(duration: 0.12)) { shutterFlash = false }
                    }
                    statusBanner = "Frame \(fid) saved"
                }
            } label: {
                ZStack {
                    Circle()
                        .stroke(
                            manager.isAutoWalkActive ? SentinelTheme.accent : Color.white.opacity(0.9),
                            lineWidth: 3
                        )
                        .frame(width: 64, height: 64)

                    Circle()
                        .fill(SentinelTheme.fgBright)
                        .frame(width: 52, height: 52)
                        .scaleEffect(shutterPressed ? 0.88 : 1.0)
                }
            }
            .buttonStyle(.plain)

            Spacer()

            // Right: Done (matches Room's monochrome ivory Done pill — zero garish green button!)
            Button {
                Task {
                    statusBanner = "Saving package…"
                    do {
                        let summary = try await manager.finalizePackage()
                        packageStore.refresh()
                        triggerHaptic(.success)
                        statusBanner = "Saved \(summary.packageId)"
                        finalizedSummary = summary
                    } catch {
                        triggerHaptic(.warning)
                        statusBanner = "Finalize error: \(error.localizedDescription)"
                    }
                }
            } label: {
                HStack(spacing: 5) {
                    if manager.isFinalizing {
                        ProgressView()
                            .controlSize(.small)
                            .tint(SentinelTheme.bgPrimary)
                    }
                    Text(manager.isFinalizing ? "Saving" : "Done")
                        .font(.system(size: 13, weight: .semibold))
                }
                .foregroundStyle(SentinelTheme.bgPrimary)
                .padding(.horizontal, 18)
                .frame(height: 38)
                .background(SentinelTheme.fgBright, in: Capsule())
            }
            .buttonStyle(.plain)
            .disabled(!manager.isSessionActive || !manager.activeProfile.isOutdoor || manager.isFinalizing)
            .opacity((!manager.isSessionActive || !manager.activeProfile.isOutdoor || manager.isFinalizing) ? 0.45 : 1.0)
        }
        .padding(.horizontal, 16)
    }

    // MARK: - Helpers

    private func profileSegmentButton(title: String, icon: String, profile: CaptureEnvironmentProfile) -> some View {
        let isSelected = (selectedProfile == profile)
        return Button {
            selectedProfile = profile
            spaceHint = profile.defaultSpaceHint
            if manager.capturedFrameCount == 0 || !manager.activeProfile.isOutdoor {
                startOutdoorSession(profile: profile, customSpace: nil)
            } else {
                statusBanner = "Selected \(title) — tap slider to restart or Finish current walk"
            }
        } label: {
            Text(title)
                .font(.system(size: 11, weight: isSelected ? .semibold : .medium))
                .padding(.horizontal, 10)
                .frame(height: 26)
                .background(isSelected ? SentinelTheme.fgBright : Color.clear, in: Capsule())
                .foregroundStyle(isSelected ? SentinelTheme.bgPrimary : Color.white.opacity(0.8))
        }
        .buttonStyle(.plain)
    }

    private func startOutdoorSession(profile: CaptureEnvironmentProfile, customSpace: String?) {
        let targetSpace = (customSpace?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == false)
            ? customSpace!
            : profile.defaultSpaceHint
        spaceHint = targetSpace
        do {
            try manager.startSpatialSession(
                zoneHint: profile.defaultZoneHint,
                spaceHint: targetSpace,
                profile: profile
            )
            let desc = profile == .outdoorExterior ? "Exterior (1.2m / 15°)" : "Terrain & Trees (2.5m / 28°)"
            statusBanner = "\(desc) ready • True North + GPS active"
        } catch {
            statusBanner = "Outdoor start error: \(error.localizedDescription)"
        }
    }

    @MainActor
    private func uploadOutdoorPackage(packageURL: URL) async {
        let trimmed = studioURLString.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let url = URL(string: trimmed) else {
            statusBanner = "Saved locally — open Scans to upload over Wi-Fi"
            return
        }
        do {
            try await uploader.uploadPackage(at: packageURL, sentinelBaseURL: url, bearerToken: nil)
            triggerHaptic(.success)
            statusBanner = "Uploaded to Sentinel Studio!"
        } catch {
            triggerHaptic(.warning)
            statusBanner = "Saved locally (Wi-Fi upload: open Scans when inside)"
        }
    }

    private var gpsAccuracyShort: String {
        guard let acc = manager.latestLocationPrior?.horizontalAccuracyM, acc >= 0 else {
            return "WAIT"
        }
        return String(format: "±%.0fm", acc)
    }

    private var gpsQualityColor: Color {
        guard let acc = manager.latestLocationPrior?.horizontalAccuracyM, acc >= 0 else {
            return SentinelTheme.red
        }
        if acc <= 8.0 { return SentinelTheme.green }
        if acc <= 20.0 { return SentinelTheme.yellow }
        return SentinelTheme.orange
    }

    private var headingShort: String {
        guard let rawDeg = manager.latestLocationPrior?.trueHeadingDeg, rawDeg >= 0, rawDeg.isFinite else {
            return "---"
        }
        let normalized = (rawDeg.truncatingRemainder(dividingBy: 360.0) + 360.0).truncatingRemainder(dividingBy: 360.0)
        let cardinals = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"]
        let idx = Int(((normalized + 22.5).truncatingRemainder(dividingBy: 360.0)) / 45.0) % 8
        return String(format: "%@ %03.0f°", cardinals[idx], normalized)
    }

    private func telemetryPill(label: String, value: String, color: Color) -> some View {
        HStack(spacing: 4) {
            Circle()
                .fill(color)
                .frame(width: 6, height: 6)
            Text(label)
                .font(.system(size: 9, weight: .bold, design: .monospaced))
                .foregroundStyle(SentinelTheme.fgMuted)
            Text(value)
                .font(.system(size: 10, weight: .bold, design: .monospaced))
                .foregroundStyle(SentinelTheme.fgPrimary)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 5)
        .sentinelHudPill(border: color.opacity(0.5))
    }

    private enum HapticStyle { case light, medium, success, warning }

    private func triggerHaptic(_ style: HapticStyle) {
        switch style {
        case .light: UIImpactFeedbackGenerator(style: .light).impactOccurred()
        case .medium: UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        case .success: UINotificationFeedbackGenerator().notificationOccurred(.success)
        case .warning: UINotificationFeedbackGenerator().notificationOccurred(.warning)
        }
    }
}

// MARK: - Live Yard GPS Breadcrumb & Pin Coverage Mini-Map Radar

private struct YardBreadcrumbRadarView: View {
    let breadcrumbs: [GpsBreadcrumbPoint]
    let waypoints: [OutdoorWaypointRecord]
    let currentLocation: LocationPriorRecord?
    @Binding var isExpanded: Bool

    private var size: CGFloat { isExpanded ? 210 : 84 }

    var body: some View {
        Button {
            withAnimation(.spring(response: 0.28, dampingFraction: 0.8)) {
                isExpanded.toggle()
            }
        } label: {
            ZStack {
                RoundedRectangle(cornerRadius: isExpanded ? 20 : 18, style: .continuous)
                    .fill(.ultraThinMaterial)
                    .background(
                        Color.black.opacity(0.55),
                        in: RoundedRectangle(cornerRadius: isExpanded ? 20 : 18, style: .continuous)
                    )

                Canvas { ctx, canvasSize in
                    let w = canvasSize.width
                    let h = canvasSize.height
                    let cx = w * 0.5
                    let cy = h * 0.5
                    let pad: CGFloat = isExpanded ? 22 : 12

                    // Subtle range rings
                    for frac in [0.42, 0.78] as [CGFloat] {
                        let r = min(w, h) * 0.5 * frac
                        let ring = Path(ellipseIn: CGRect(x: cx - r, y: cy - r, width: r * 2, height: r * 2))
                        ctx.stroke(ring, with: .color(.white.opacity(0.10)), lineWidth: 0.75)
                    }

                    // Reference origin (first breadcrumb or current GPS fix)
                    let refLat = breadcrumbs.first?.latitudeDeg ?? currentLocation?.latitudeDeg
                    let refLon = breadcrumbs.first?.longitudeDeg ?? currentLocation?.longitudeDeg
                    guard let lat0 = refLat, let lon0 = refLon else { return }
                    let cosLat = cos(lat0 * .pi / 180.0)

                    func toLocalMeters(lat: Double, lon: Double) -> CGPoint {
                        let eastM = (lon - lon0) * 111_320.0 * cosLat
                        let northM = (lat - lat0) * 111_132.0
                        return CGPoint(x: eastM, y: northM)
                    }

                    var ptsM: [CGPoint] = breadcrumbs.map { toLocalMeters(lat: $0.latitudeDeg, lon: $0.longitudeDeg) }
                    let curPtM: CGPoint? = currentLocation.map { toLocalMeters(lat: $0.latitudeDeg, lon: $0.longitudeDeg) }
                    if let c = curPtM { ptsM.append(c) }
                    let wpPtsM: [(CGPoint, OutdoorWaypointRecord)] = waypoints.compactMap { wp in
                        guard let lat = wp.latitudeDeg, let lon = wp.longitudeDeg else { return nil }
                        return (toLocalMeters(lat: lat, lon: lon), wp)
                    }

                    let allPts = ptsM + wpPtsM.map(\.0)
                    let maxExtent = max(
                        12.0,
                        allPts.reduce(0.0) { acc, p in
                            max(acc, max(abs(Double(p.x)), abs(Double(p.y))))
                        } * 1.18
                    )
                    let scale = (min(w, h) * 0.5 - pad) / CGFloat(maxExtent)

                    func project(_ p: CGPoint) -> CGPoint {
                        CGPoint(x: cx + p.x * scale, y: cy - p.y * scale)
                    }

                    // Breadcrumb path polyline
                    if ptsM.count >= 2 {
                        var trail = Path()
                        trail.move(to: project(ptsM[0]))
                        for p in ptsM.dropFirst() {
                            trail.addLine(to: project(p))
                        }
                        ctx.stroke(
                            trail,
                            with: .color(SentinelTheme.aqua.opacity(0.9)),
                            style: StrokeStyle(lineWidth: isExpanded ? 2.4 : 1.7, lineCap: .round, lineJoin: .round)
                        )
                    }

                    // Start dot
                    if let first = ptsM.first {
                        let sp = project(first)
                        ctx.fill(
                            Path(ellipseIn: CGRect(x: sp.x - 3, y: sp.y - 3, width: 6, height: 6)),
                            with: .color(.white.opacity(0.65))
                        )
                    }

                    // Dropped pins
                    for (ptM, _) in wpPtsM {
                        let pp = project(ptM)
                        let r: CGFloat = isExpanded ? 4.2 : 3.0
                        ctx.fill(
                            Path(ellipseIn: CGRect(x: pp.x - r, y: pp.y - r, width: r * 2, height: r * 2)),
                            with: .color(SentinelTheme.accent)
                        )
                        ctx.stroke(
                            Path(ellipseIn: CGRect(x: pp.x - r, y: pp.y - r, width: r * 2, height: r * 2)),
                            with: .color(.black.opacity(0.75)),
                            lineWidth: 0.9
                        )
                    }

                    // Live user position + heading cone
                    if let cM = curPtM {
                        let cp = project(cM)
                        if let hdg = currentLocation?.trueHeadingDeg, hdg >= 0 {
                            let rad = (hdg - 90.0) * .pi / 180.0
                            let coneLen: CGFloat = isExpanded ? 22 : 13
                            let spread: Double = 0.42
                            var cone = Path()
                            cone.move(to: cp)
                            cone.addLine(to: CGPoint(x: cp.x + CGFloat(cos(rad - spread)) * coneLen, y: cp.y + CGFloat(sin(rad - spread)) * coneLen))
                            cone.addLine(to: CGPoint(x: cp.x + CGFloat(cos(rad + spread)) * coneLen, y: cp.y + CGFloat(sin(rad + spread)) * coneLen))
                            cone.closeSubpath()
                            ctx.fill(cone, with: .color(SentinelTheme.green.opacity(0.32)))
                        }
                        let ur: CGFloat = isExpanded ? 5.0 : 3.8
                        ctx.fill(
                            Path(ellipseIn: CGRect(x: cp.x - ur, y: cp.y - ur, width: ur * 2, height: ur * 2)),
                            with: .color(SentinelTheme.green)
                        )
                        ctx.stroke(
                            Path(ellipseIn: CGRect(x: cp.x - ur, y: cp.y - ur, width: ur * 2, height: ur * 2)),
                            with: .color(.white),
                            lineWidth: 1.2
                        )
                    }
                }
                .clipShape(RoundedRectangle(cornerRadius: isExpanded ? 20 : 18, style: .continuous))

                // North indicator at top edge
                VStack {
                    HStack {
                        if isExpanded {
                            Text("\(breadcrumbs.count) pts · \(waypoints.count) pins")
                                .font(.system(size: 9, weight: .semibold, design: .monospaced))
                                .foregroundStyle(SentinelTheme.fgMuted)
                                .padding(.leading, 8)
                        }
                        Spacer()
                        Text("N")
                            .font(.system(size: 8, weight: .bold, design: .monospaced))
                            .foregroundStyle(SentinelTheme.accent)
                            .padding(.trailing, 7)
                    }
                    .padding(.top, 5)
                    Spacer()
                    if isExpanded {
                        Text("Tap to collapse")
                            .font(.system(size: 9, weight: .medium))
                            .foregroundStyle(SentinelTheme.fgMuted)
                            .padding(.bottom, 5)
                    }
                }
            }
            .frame(width: size, height: size)
            .overlay(
                RoundedRectangle(cornerRadius: isExpanded ? 20 : 18, style: .continuous)
                    .stroke(SentinelTheme.glassRimGradient, lineWidth: 0.9)
            )
            .shadow(color: Color.black.opacity(0.35), radius: 10, y: 4)
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Yard GPS Breadcrumb Radar")
    }
}

// MARK: - 1-Tap Outdoor Property Pin Sheet

private struct OutdoorPinSheet: View {
    @Environment(\.dismiss) private var dismiss
    let location: LocationPriorRecord?
    let existingWaypoints: [OutdoorWaypointRecord]
    let onPin: (String, String, String?) -> Void

    @State private var customLabel: String = ""
    @State private var customNotes: String = ""
    @State private var treeIsSapling: Bool = false
    @State private var treeNotes: String = ""

    private let treeSpeciesQuickPins: [(label: String, icon: String)] = [
        ("Oak", "tree.fill"),
        ("Norway Maple", "leaf.fill"),
        ("Red Maple", "leaf.fill"),
        ("Pitch Pine", "tree.fill"),
        ("White Pine", "tree.fill"),
        ("Redbud", "camera.macro"),
        ("Black Locust", "leaf.fill"),
        ("Dogwood", "camera.macro"),
    ]

    private let cols = [
        GridItem(.flexible(), spacing: 10),
        GridItem(.flexible(), spacing: 10),
    ]

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    if let loc = location {
                        HStack(spacing: 8) {
                            Image(systemName: "location.fill")
                                .foregroundStyle(SentinelTheme.green)
                            Text(String(format: "%.6f, %.6f  (±%.1f m)", loc.latitudeDeg, loc.longitudeDeg, loc.horizontalAccuracyM ?? 0))
                                .font(.caption2.monospaced())
                                .foregroundStyle(SentinelTheme.fgPrimary)
                            Spacer()
                        }
                        .padding(10)
                        .sentinelCard(highlight: SentinelTheme.green)
                    }

                    Text("Tap any feature to snap a photo + lock its exact GPS & compass heading:")
                        .font(.caption)
                        .foregroundStyle(SentinelTheme.fgMuted)

                    LazyVGrid(columns: cols, spacing: 10) {
                        ForEach(SentinelCaptureVocabulary.outdoorQuickPins, id: \.label) { item in
                            Button {
                                onPin(item.label, item.layer, nil)
                                dismiss()
                            } label: {
                                HStack(spacing: 8) {
                                    Image(systemName: item.icon)
                                        .font(.subheadline)
                                        .foregroundStyle(SentinelTheme.layerColor(item.layer))
                                        .frame(width: 22)
                                    Text(item.label)
                                        .font(.caption.bold())
                                        .foregroundStyle(SentinelTheme.fgPrimary)
                                        .multilineTextAlignment(.leading)
                                        .lineLimit(2)
                                    Spacer(minLength: 0)
                                }
                                .padding(12)
                                .frame(maxWidth: .infinity, minHeight: 54, alignment: .leading)
                                .sentinelCard(highlight: SentinelTheme.layerColor(item.layer))
                            }
                        }
                    }

                    // 1-Tap Botanical Tree Species & Sapling Picker
                    VStack(alignment: .leading, spacing: 10) {
                        HStack {
                            Label("Pin Tree by Species", systemImage: "tree.fill")
                                .font(.caption.bold())
                                .foregroundStyle(SentinelTheme.green)
                            Spacer()
                            Picker("Stage", selection: $treeIsSapling) {
                                Text("Mature").tag(false)
                                Text("Sapling").tag(true)
                            }
                            .pickerStyle(.segmented)
                            .frame(width: 155)
                        }

                        LazyVGrid(columns: cols, spacing: 8) {
                            ForEach(treeSpeciesQuickPins, id: \.label) { sp in
                                Button {
                                    let fullLabel = treeIsSapling ? "\(sp.label) Sapling" : "\(sp.label) Tree"
                                    let trimmedNote = treeNotes.trimmingCharacters(in: .whitespacesAndNewlines)
                                    onPin(fullLabel, "environmental", trimmedNote.isEmpty ? nil : trimmedNote)
                                    dismiss()
                                } label: {
                                    HStack(spacing: 7) {
                                        Image(systemName: sp.icon)
                                            .font(.caption)
                                            .foregroundStyle(SentinelTheme.green)
                                            .frame(width: 18)
                                        Text(treeIsSapling ? "\(sp.label) Sapling" : sp.label)
                                            .font(.caption.bold())
                                            .foregroundStyle(SentinelTheme.fgPrimary)
                                            .lineLimit(1)
                                            .minimumScaleFactor(0.8)
                                        Spacer(minLength: 0)
                                    }
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 10)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .background(SentinelTheme.bgSurface, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                                            .strokeBorder(SentinelTheme.green.opacity(0.45), lineWidth: 1)
                                    )
                                }
                            }
                        }

                        TextField("Optional tree description (e.g. multi-stem, leaning, near patio)", text: $treeNotes)
                            .font(.caption)
                            .padding(9)
                            .background(SentinelTheme.bgSurface, in: RoundedRectangle(cornerRadius: 9, style: .continuous))
                            .foregroundStyle(SentinelTheme.fgPrimary)
                    }
                    .padding(12)
                    .sentinelCard(highlight: SentinelTheme.green)

                    // Custom outdoor pin
                    VStack(alignment: .leading, spacing: 8) {
                        Text("Custom Property Feature")
                            .font(.caption.bold())
                            .foregroundStyle(SentinelTheme.fgMuted)
                        TextField("e.g. Fence Gate West, Propane Tank, Creek Culvert", text: $customLabel)
                            .padding(10)
                            .background(SentinelTheme.bgSurface, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                            .foregroundStyle(SentinelTheme.fgPrimary)
                        TextField("Notes (optional)", text: $customNotes)
                            .padding(10)
                            .background(SentinelTheme.bgSurface, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                            .foregroundStyle(SentinelTheme.fgPrimary)
                        Button {
                            guard !customLabel.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
                            onPin(customLabel, "site", customNotes)
                            dismiss()
                        } label: {
                            Label("Snap Photo & Drop Custom Pin", systemImage: "mappin.and.ellipse")
                                .font(.caption.bold())
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 12)
                                .background(SentinelTheme.orange, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                                .foregroundStyle(SentinelTheme.bgPrimary)
                        }
                        .disabled(customLabel.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }
                    .padding(12)
                    .sentinelCard()

                    if !existingWaypoints.isEmpty {
                        VStack(alignment: .leading, spacing: 6) {
                            Text("Pinned This Walk (\(existingWaypoints.count))")
                                .font(.caption.bold())
                                .foregroundStyle(SentinelTheme.fgMuted)
                            ForEach(existingWaypoints) { wp in
                                HStack {
                                    Text(wp.label)
                                        .font(.caption.bold())
                                        .foregroundStyle(SentinelTheme.fgPrimary)
                                    Spacer()
                                    if let fid = wp.frameId {
                                        Text("frame \(fid)")
                                            .font(.caption2.monospaced())
                                            .foregroundStyle(SentinelTheme.aqua)
                                    }
                                }
                                .padding(8)
                                .background(SentinelTheme.bgSurface.opacity(0.6), in: RoundedRectangle(cornerRadius: 8))
                            }
                        }
                        .padding(12)
                        .sentinelCard()
                    }
                }
                .padding(16)
            }
            .background(SentinelTheme.bgPrimary.ignoresSafeArea())
            .navigationTitle("Pin Outdoor Feature")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close") { dismiss() }
                }
            }
        }
    }
}

// MARK: - Outdoor Session Setup Sheet

private struct OutdoorSetupSheet: View {
    @Environment(\.dismiss) private var dismiss
    @Binding var selectedProfile: CaptureEnvironmentProfile
    @Binding var spaceHint: String
    let onStart: () -> Void

    var body: some View {
        NavigationStack {
            Form {
                Section("Outdoor Capture Profile") {
                    Picker("Mode", selection: $selectedProfile) {
                        Text("House Exterior (1.2m / 15° photogrammetry)").tag(CaptureEnvironmentProfile.outdoorExterior)
                        Text("Property Walk (2.5m / 28° wide lot + GPS)").tag(CaptureEnvironmentProfile.outdoorProperty)
                    }
                    .pickerStyle(.inline)
                }

                Section("Area Label") {
                    TextField("Space slug (e.g. house-exterior, front-yard)", text: $spaceHint)
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.never)

                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            ForEach(SentinelCaptureVocabulary.outdoorSpacePresets, id: \.self) { preset in
                                Button(preset) { spaceHint = preset }
                                    .font(.caption2.monospaced())
                                    .padding(.horizontal, 9)
                                    .padding(.vertical, 5)
                                    .background(SentinelTheme.bgSurface, in: Capsule())
                                    .foregroundStyle(SentinelTheme.fgPrimary)
                            }
                        }
                    }
                }

                Section {
                    Button("Start Fresh Outdoor Walk") {
                        onStart()
                        dismiss()
                    }
                    .foregroundStyle(SentinelTheme.orange)
                }
            }
            .scrollContentBackground(.hidden)
            .background(SentinelTheme.bgPrimary)
            .navigationTitle("Outdoor Setup")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }
}
