import ARKit
import SceneKit
import SwiftUI
import UIKit

/// Mode 1: Spatial Capture HUD for Sentinel Capture (Phase 1).
/// Precision dark telemetry HUD over live ARKit + LiDAR camera preview.
public struct CaptureView: View {
    @ObservedObject var manager: CaptureSessionManager
    @ObservedObject var packageStore: PackageStore
    @ObservedObject var uploader: LanUploader

    @State private var zoneHint: String = "fl01"
    @State private var spaceHint: String = "mechanical-room"
    @State private var statusBanner: String = "Move slowly until VIO is NORMAL"
    @State private var shutterFlash: Bool = false
    @State private var shutterPressed: Bool = false

    // Modal sheets
    @State private var showSessionSetupSheet: Bool = false
    @State private var showAnchorSheet: Bool = false
    @State private var showAnnotationSheet: Bool = false
    @State private var showManualMeasureSheet: Bool = false
    @State private var showFieldGuide: Bool = false
    @State private var showNextRoomSheet: Bool = false
    @State private var finalizedSummary: FinalizedPackageSummary?

    public init(
        manager: CaptureSessionManager,
        packageStore: PackageStore,
        uploader: LanUploader
    ) {
        self.manager = manager
        self.packageStore = packageStore
        self.uploader = uploader
    }

    public var body: some View {
        ZStack {
            // Subtle top & bottom gradient scrims so HUD text stays razor-sharp against bright rooms.
            VStack(spacing: 0) {
                LinearGradient(
                    colors: [Color.black.opacity(0.62), Color.clear],
                    startPoint: .top,
                    endPoint: .bottom
                )
                .frame(height: 140)
                Spacer()
                LinearGradient(
                    colors: [Color.clear, Color.black.opacity(0.72)],
                    startPoint: .top,
                    endPoint: .bottom
                )
                .frame(height: 260)
            }
            .ignoresSafeArea()
            .allowsHitTesting(false)

            if shutterFlash {
                Color.white.opacity(0.32)
                    .ignoresSafeArea()
                    .allowsHitTesting(false)
            }

            VStack(spacing: 8) {
                topTelemetryBar
                zoneAndInventoryBar

                // Drift-guard pacing coach banner when indoor room scan passes 1:45 / 2:30
                if manager.isSessionActive && !manager.activeProfile.isOutdoor && manager.indoorTimerStage >= 1 {
                    HStack(spacing: 8) {
                        Image(systemName: manager.indoorTimerStage == 2 ? "clock.badge.exclamationmark.fill" : "clock.fill")
                            .font(.caption)
                        Text(
                            manager.indoorTimerStage == 2
                                ? "2:30+ — Finish this room now to prevent drift"
                                : "Wrap up soon & return to doorway"
                        )
                        .font(.caption2.bold())
                        Spacer(minLength: 4)
                        Button("Finish") {
                            triggerFinalize()
                        }
                        .font(.caption2.bold())
                        .padding(.horizontal, 9)
                        .padding(.vertical, 4)
                        .background(SentinelTheme.bgPrimary, in: Capsule())
                        .foregroundStyle(manager.indoorTimerStage == 2 ? SentinelTheme.red : SentinelTheme.yellow)
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 7)
                    .background(
                        manager.indoorTimerStage == 2 ? SentinelTheme.red : SentinelTheme.yellow,
                        in: Capsule()
                    )
                    .foregroundStyle(SentinelTheme.bgPrimary)
                    .padding(.horizontal, 14)
                }

                if let dist = manager.lastMeasurementM {
                    HStack(spacing: 6) {
                        Image(systemName: "ruler.fill")
                            .font(.caption2)
                            .foregroundStyle(SentinelTheme.emerald)
                        Text(String(format: "%.3f m  •  %.1f in", dist, dist * 39.3701))
                            .font(.caption.bold().monospacedDigit())
                            .foregroundStyle(.white)
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 5)
                    .sentinelHudPill(border: SentinelTheme.emerald.opacity(0.45))
                }

                if manager.isAwaitingSecondMeasurePoint {
                    HStack(spacing: 10) {
                        Label("Point A locked — aim at Point B", systemImage: "scope")
                            .font(.caption.bold())
                        Button("Cancel") {
                            manager.cancelPendingMeasurement()
                            statusBanner = "Measurement cancelled"
                        }
                        .font(.caption.bold())
                        .padding(.horizontal, 8)
                        .padding(.vertical, 3)
                        .background(Color.black.opacity(0.35), in: Capsule())
                    }
                    .padding(.horizontal, 14)
                    .padding(.vertical, 7)
                    .background(SentinelTheme.amber, in: Capsule())
                    .foregroundStyle(.black)
                }

                Spacer()

                // Precision Gruvbox viewfinder reticle
                SentinelReticleView(
                    isLocked: manager.trackingStateLabel == "normal",
                    isTagDetected: !manager.detectedAprilTags.isEmpty,
                    isAutoWalking: manager.isAutoWalkActive
                )

                // Pulsing Auto-Walk banner when hands-free recording is active
                if manager.isAutoWalkActive {
                    HStack(spacing: 8) {
                        Circle()
                            .fill(SentinelTheme.orange)
                            .frame(width: 9, height: 9)
                            .shadow(color: SentinelTheme.orange, radius: 5)
                        Text("AUTO-WALKING  •  \(manager.capturedFrameCount) FRAMES  •  \(manager.droppedAnchors.count) TAGS")
                            .font(.caption2.bold().monospaced())
                            .foregroundStyle(SentinelTheme.fgPrimary)
                    }
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
                    .sentinelHudPill(border: SentinelTheme.orange.opacity(0.85))
                    .padding(.top, 10)
                }

                // Live local AprilTag 36h11 auto-detection banner
                if let tag = manager.detectedAprilTags.first {
                    Button {
                        if let rec = manager.dropAprilTagAnchor(
                            tagId: tag.tagId,
                            normalizedImagePoint: tag.normalizedImageCenter
                        ) {
                            triggerHaptic(.success)
                            statusBanner = "Anchored \(rec.controlPointId ?? rec.name) (0.150 m)"
                        } else {
                            triggerHaptic(.warning)
                            statusBanner = "Tag \(String(format: "%02d", tag.tagId)) seen — move slightly closer for LiDAR hit"
                        }
                    } label: {
                        HStack(spacing: 8) {
                            Image(systemName: "qrcode.viewfinder")
                                .font(.subheadline.bold())
                            Text(String(format: "TAG %02d  •  %@  •  TAP TO ANCHOR", tag.tagId, tag.controlPointId))
                                .font(.caption2.bold().monospaced())
                            if manager.droppedAprilTagIds.contains(tag.tagId) {
                                Image(systemName: "checkmark.circle.fill")
                            }
                        }
                        .padding(.horizontal, 14)
                        .padding(.vertical, 9)
                        .background(SentinelTheme.emerald, in: Capsule())
                        .foregroundStyle(.black)
                        .shadow(color: SentinelTheme.emerald.opacity(0.45), radius: 10)
                    }
                    .padding(.top, 10)
                }

                Spacer()

                // Compact live status line
                Text(manager.autoWalkEventText ?? statusBanner)
                    .font(.caption2.weight(.semibold))
                    .foregroundStyle(SentinelTheme.fgPrimary)
                    .lineLimit(1)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 5)
                    .sentinelHudPill(border: manager.isAutoWalkActive ? SentinelTheme.orange.opacity(0.5) : SentinelTheme.borderSubtle)

                // Instrument tool strip
                quickToolsBar

                // Primary shutter & finalize bar (spaced cleanly above floating mode dock)
                bottomShutterDock
                    .padding(.bottom, 66)
            }
            .padding(.top, 6)
        }
        .onAppear {
            if manager.isSessionActive && !manager.activeProfile.isOutdoor {
                zoneHint = manager.activeZoneHint
                spaceHint = manager.activeSpaceHint
                manager.resumeCameraSessionIfActive()
            } else if !manager.isSessionActive || manager.capturedFrameCount == 0 {
                startFreshSession()
            }
            uploader.startDiscovery()
        }
        .sheet(isPresented: $showSessionSetupSheet) {
            SessionSetupSheet(
                zoneHint: $zoneHint,
                spaceHint: $spaceHint,
                showFeaturePoints: $manager.showMeshWireframe,
                autoAprilTagEnabled: $manager.autoAprilTagDetectionEnabled,
                isSessionActive: manager.isSessionActive,
                relocalizedMapId: manager.relocalizedWorldMapId,
                onApplyHints: {
                    manager.updateSessionHints(zoneHint: zoneHint, spaceHint: spaceHint)
                    statusBanner = "Updated session: \(zoneHint) / \(spaceHint)"
                },
                onStartFreshSession: {
                    startFreshSession()
                }
            )
            .presentationDetents([.medium, .large])
            .presentationBackground(SentinelTheme.bgPrimary)
        }
        .sheet(isPresented: $showAnchorSheet) {
            AnchorTaggingSheet(
                manager: manager,
                zoneHint: manager.activeZoneHint,
                spaceHint: manager.activeSpaceHint,
                onAnchored: { message in
                    triggerHaptic(.success)
                    statusBanner = message
                },
                onFailed: { message in
                    triggerHaptic(.warning)
                    statusBanner = message
                }
            )
            .presentationDetents([.medium, .large])
            .presentationBackground(SentinelTheme.bgPrimary)
        }
        .sheet(isPresented: $showAnnotationSheet) {
            AnnotationEntrySheet(
                lastFrameId: manager.lastCapturedFrameId,
                onSave: { label, layer, elementId, notes, attachFrame, captureNow, raycast in
                    if let rec = manager.addAnnotation(
                        label: label,
                        layer: layer,
                        linkedElementId: elementId,
                        notes: notes,
                        attachToFrame: attachFrame,
                        captureFrameNow: captureNow,
                        raycastAtCrosshair: raycast
                    ) {
                        triggerHaptic(.success)
                        let frameNote = rec.frameId.map { "frame \($0)" } ?? "session"
                        statusBanner = "Annotated '\(rec.label)' (\(frameNote))"
                    } else {
                        statusBanner = "Annotation not saved"
                    }
                }
            )
            .presentationDetents([.medium, .large])
            .presentationBackground(SentinelTheme.bgPrimary)
        }
        .sheet(isPresented: $showManualMeasureSheet) {
            ManualMeasurementSheet(
                onSave: { label, method, meters, accuracyMm in
                    manager.addManualMeasurement(
                        label: label,
                        method: method,
                        distanceMeters: meters,
                        estimatedAccuracyMm: accuracyMm
                    )
                    triggerHaptic(.success)
                    statusBanner = String(format: "Logged %@: %.3f m", label, meters)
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
        .sheet(isPresented: $showNextRoomSheet) {
            NextRoomPickerSheet(
                savedSummary: finalizedSummary,
                packageStore: packageStore,
                initialZone: zoneHint,
                currentSpace: spaceHint,
                onSelectRoom: { newZone, newSpace, autoStartWalk in
                    zoneHint = newZone
                    spaceHint = newSpace
                    finalizedSummary = nil
                    startFreshSession(autoStartWalk: autoStartWalk)
                },
                onDismissOnly: {
                    finalizedSummary = nil
                }
            )
            .presentationDetents([.large])
            .presentationBackground(SentinelTheme.bgPrimary)
        }
    }

    // MARK: - Top HUD Bars

    private var topTelemetryBar: some View {
        HStack(spacing: 6) {
            telemetryDotPill(
                label: "VIO",
                value: shortTrackingLabel.uppercased(),
                color: manager.trackingStateLabel == "normal" ? SentinelTheme.emerald : SentinelTheme.amber
            )

            telemetryDotPill(
                label: "MAP",
                value: manager.worldMappingLabel.uppercased(),
                color: manager.worldMappingLabel == "mapped"
                    ? SentinelTheme.emerald
                    : (manager.worldMappingLabel == "extending" ? SentinelTheme.cyan : SentinelTheme.amber)
            )

            if manager.relocalizedWorldMapId != nil {
                telemetryDotPill(
                    label: "LOC",
                    value: manager.isRelocalized ? "LOCKED" : "SEEKING",
                    color: manager.isRelocalized ? SentinelTheme.emerald : SentinelTheme.amber
                )
            }

            if manager.thermalState != .nominal {
                telemetryDotPill(
                    label: "TEMP",
                    value: thermalShortLabel,
                    color: manager.thermalState == .fair ? SentinelTheme.amber : SentinelTheme.coral
                )
            }

            Spacer()

            // Live indoor room timer (sweet spot <= 2:30)
            HStack(spacing: 4) {
                Image(systemName: "timer")
                    .font(.system(size: 10, weight: .bold))
                    .foregroundStyle(indoorTimerColor)
                Text(formattedElapsed(manager.sessionElapsedSeconds))
                    .font(.caption2.bold().monospacedDigit())
                    .foregroundStyle(indoorTimerColor)
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
            .sentinelHudPill(border: indoorTimerColor.opacity(0.55))

            HStack(spacing: 8) {
                HStack(spacing: 3) {
                    Image(systemName: "square.grid.3x3")
                        .font(.system(size: 10))
                        .foregroundStyle(SentinelTheme.cyan)
                    Text("\(manager.meshAnchorCount)")
                        .font(.caption2.bold().monospacedDigit())
                }
                Divider().frame(height: 10).overlay(.white.opacity(0.25))
                HStack(spacing: 3) {
                    Image(systemName: "camera.fill")
                        .font(.system(size: 10))
                        .foregroundStyle(.white)
                    Text("\(manager.capturedFrameCount)")
                        .font(.caption2.bold().monospacedDigit())
                }
            }
            .foregroundStyle(.white)
            .padding(.horizontal, 9)
            .padding(.vertical, 6)
            .sentinelHudPill()
        }
        .padding(.horizontal, 14)
    }

    private var zoneAndInventoryBar: some View {
        HStack(spacing: 8) {
            Button {
                zoneHint = manager.activeZoneHint
                spaceHint = manager.activeSpaceHint
                showSessionSetupSheet = true
            } label: {
                HStack(spacing: 6) {
                    Image(systemName: "building.2.fill")
                        .font(.caption2)
                        .foregroundStyle(SentinelTheme.cyan)
                    Text(manager.activeZoneHint.uppercased())
                        .font(.caption2.bold().monospaced())
                        .foregroundStyle(SentinelTheme.cyan)
                    Text("/")
                        .font(.caption2)
                        .foregroundStyle(.white.opacity(0.4))
                    Text(manager.activeSpaceHint.isEmpty ? "unspecified" : manager.activeSpaceHint)
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.white)
                        .lineLimit(1)
                    Image(systemName: "chevron.down")
                        .font(.system(size: 9, weight: .bold))
                        .foregroundStyle(.white.opacity(0.6))
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 7)
                .sentinelHudPill(border: SentinelTheme.borderGlow)
            }

            Button {
                zoneHint = manager.activeZoneHint
                spaceHint = manager.activeSpaceHint
                finalizedSummary = nil
                showNextRoomSheet = true
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: "plus.rectangle.on.folder.fill")
                        .font(.caption2)
                    Text("Room")
                        .font(.caption2.bold())
                }
                .foregroundStyle(SentinelTheme.orange)
                .padding(.horizontal, 9)
                .padding(.vertical, 6)
                .sentinelHudPill(border: SentinelTheme.orange.opacity(0.5))
            }

            Spacer()

            HStack(spacing: 6) {
                inventoryChip(icon: "mappin.and.ellipse", count: manager.droppedAnchors.count, color: SentinelTheme.cyan)
                inventoryChip(icon: "ruler", count: manager.measurements.count, color: SentinelTheme.emerald)
                inventoryChip(icon: "tag.fill", count: manager.annotations.count, color: SentinelTheme.indigo)
                Button {
                    showFieldGuide = true
                } label: {
                    Image(systemName: "book.fill")
                        .font(.caption2.bold())
                        .foregroundStyle(SentinelTheme.yellow)
                        .padding(7)
                        .sentinelHudPill(border: SentinelTheme.yellow.opacity(0.5))
                }
            }
        }
        .padding(.horizontal, 14)
    }

    private var quickToolsBar: some View {
        HStack(spacing: 8) {
            instrumentButton(
                title: "Tags",
                icon: "qrcode",
                tint: SentinelTheme.cyan,
                badge: manager.droppedAnchors.count > 0 ? "\(manager.droppedAnchors.count)" : nil
            ) {
                showAnchorSheet = true
            }

            instrumentButton(
                title: "Note",
                icon: "tag.fill",
                tint: SentinelTheme.indigo,
                badge: manager.annotations.count > 0 ? "\(manager.annotations.count)" : nil
            ) {
                showAnnotationSheet = true
            }

            instrumentButton(
                title: manager.isAwaitingSecondMeasurePoint ? "Pt B" : "Ruler",
                icon: "ruler",
                tint: manager.isAwaitingSecondMeasurePoint ? SentinelTheme.amber : SentinelTheme.emerald,
                active: manager.isAwaitingSecondMeasurePoint
            ) {
                let idx = manager.measurements.count + 1
                let space = manager.activeSpaceHint.isEmpty ? "room" : manager.activeSpaceHint
                let label = "\(manager.activeZoneHint)_\(space)_span_\(idx)"
                if let dist = manager.tapMeasurementPoint(label: label) {
                    triggerHaptic(.success)
                    statusBanner = String(format: "Measured %.3f m (%.1f in)", dist, dist * 39.3701)
                } else if manager.isAwaitingSecondMeasurePoint {
                    triggerHaptic(.light)
                    statusBanner = "Point A locked — aim at Point B & tap Pt B"
                } else {
                    triggerHaptic(.warning)
                    statusBanner = "No LiDAR surface hit — aim at a solid wall or corner"
                }
            }

            instrumentButton(
                title: "+Laser",
                icon: "plus.square",
                tint: .white
            ) {
                showManualMeasureSheet = true
            }
        }
        .padding(.horizontal, 14)
    }

    private var bottomShutterDock: some View {
        HStack(spacing: 0) {
            // Left: 1-Tap Hands-Free Auto-Walk Toggle
            Button {
                if !manager.isSessionActive {
                    startFreshSession()
                }
                manager.toggleAutoWalk()
                triggerHaptic(manager.isAutoWalkActive ? .success : .light)
                statusBanner = manager.isAutoWalkActive
                    ? "Auto-Walk ON — walk slowly around the room"
                    : "Auto-Walk paused"
            } label: {
                VStack(spacing: 4) {
                    ZStack {
                        Circle()
                            .fill(manager.isAutoWalkActive ? SentinelTheme.orange : SentinelTheme.bgSurface)
                            .frame(width: 46, height: 46)
                            .overlay(
                                Circle().stroke(
                                    manager.isAutoWalkActive ? SentinelTheme.yellow : SentinelTheme.orange.opacity(0.6),
                                    lineWidth: 1.5
                                )
                            )
                        Image(systemName: manager.isAutoWalkActive ? "pause.fill" : "figure.walk")
                            .font(.body.bold())
                            .foregroundStyle(manager.isAutoWalkActive ? SentinelTheme.bgPrimary : SentinelTheme.orange)
                    }
                    Text(manager.isAutoWalkActive ? "Pause" : "Auto-Walk")
                        .font(.system(size: 10, weight: .bold))
                        .foregroundStyle(manager.isAutoWalkActive ? SentinelTheme.orange : SentinelTheme.fgPrimary)
                }
                .frame(maxWidth: .infinity)
            }

            // Center: Tactile Manual Shutter Button (always available for close-ups!)
            Button {
                withAnimation(.easeOut(duration: 0.08)) { shutterPressed = true }
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) {
                    withAnimation(.spring(response: 0.25)) { shutterPressed = false }
                }

                if let frameId = manager.captureSynchronizedPhoto() {
                    triggerHaptic(.medium)
                    withAnimation(.easeOut(duration: 0.1)) { shutterFlash = true }
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) {
                        withAnimation(.easeIn(duration: 0.12)) { shutterFlash = false }
                    }
                    statusBanner = "Frame \(frameId) saved • RGB + 6-DoF + K + LiDAR"
                } else if !manager.isSessionActive {
                    startFreshSession()
                } else {
                    triggerHaptic(.warning)
                    statusBanner = "VIO \(shortTrackingLabel) — hold steady until green"
                }
            } label: {
                ZStack {
                    Circle()
                        .stroke(
                            manager.isAutoWalkActive
                                ? SentinelTheme.orange
                                : (manager.trackingStateLabel == "normal" ? SentinelTheme.green : SentinelTheme.yellow),
                            lineWidth: 3.5
                        )
                        .frame(width: 74, height: 74)
                        .shadow(
                            color: (manager.isAutoWalkActive ? SentinelTheme.orange : SentinelTheme.green).opacity(0.45),
                            radius: 8
                        )

                    Circle()
                        .fill(SentinelTheme.fgPrimary)
                        .frame(width: 60, height: 60)
                        .scaleEffect(shutterPressed ? 0.88 : 1.0)
                }
            }
            .frame(maxWidth: .infinity)

            // Right: Finish & Export .scpkg
            Button {
                triggerFinalize()
            } label: {
                VStack(spacing: 4) {
                    ZStack {
                        Circle()
                            .fill(SentinelTheme.green)
                            .frame(width: 46, height: 46)
                        if manager.isFinalizing {
                            ProgressView().tint(SentinelTheme.bgPrimary)
                        } else {
                            Image(systemName: "checkmark")
                                .font(.body.bold())
                                .foregroundStyle(SentinelTheme.bgPrimary)
                        }
                    }
                    Text("Finish")
                        .font(.system(size: 10, weight: .bold))
                        .foregroundStyle(SentinelTheme.green)
                }
                .frame(maxWidth: .infinity)
            }
            .disabled(!manager.isSessionActive || manager.isFinalizing)
            .opacity((!manager.isSessionActive || manager.isFinalizing) ? 0.45 : 1.0)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .background(SentinelTheme.hudGlass, in: RoundedRectangle(cornerRadius: 24, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 24, style: .continuous)
                .stroke(manager.isAutoWalkActive ? SentinelTheme.orange.opacity(0.65) : SentinelTheme.borderSubtle, lineWidth: 1)
        )
        .padding(.horizontal, 16)
    }

    // MARK: - Helpers

    private func triggerFinalize() {
        Task {
            statusBanner = "Exporting mesh, ARWorldMap & SHA-256..."
            do {
                let summary = try await manager.finalizePackage()
                packageStore.refresh()
                triggerHaptic(.success)
                statusBanner = "Saved \(summary.packageId).scpkg"
                finalizedSummary = summary
                showNextRoomSheet = true
            } catch {
                triggerHaptic(.warning)
                statusBanner = "Finalize error: \(error.localizedDescription)"
            }
        }
    }

    private func startFreshSession(autoStartWalk: Bool = false) {
        do {
            try manager.startSpatialSession(
                zoneHint: zoneHint,
                spaceHint: spaceHint.isEmpty ? nil : spaceHint,
                profile: .indoorSpatial
            )
            if autoStartWalk {
                manager.startAutoWalk()
                statusBanner = "Auto-Walk ON • \(zoneHint) / \(spaceHint)"
            } else {
                statusBanner = "Session active • \(zoneHint) / \(spaceHint)"
            }
        } catch {
            statusBanner = "Session start failed: \(error.localizedDescription)"
        }
    }

    private var indoorTimerColor: Color {
        switch manager.indoorTimerStage {
        case 2: return SentinelTheme.red
        case 1: return SentinelTheme.yellow
        default: return SentinelTheme.aqua
        }
    }

    private func formattedElapsed(_ seconds: Int) -> String {
        String(format: "%02d:%02d", seconds / 60, seconds % 60)
    }

    private var shortTrackingLabel: String {
        switch manager.trackingStateLabel {
        case "normal": return "normal"
        case "limited_initializing": return "init"
        case "limited_relocalizing": return "reloc"
        case "limited_excessive_motion": return "motion"
        case "limited_insufficient_features": return "low-feat"
        default: return manager.trackingStateLabel
        }
    }

    private var thermalShortLabel: String {
        switch manager.thermalState {
        case .fair: return "FAIR"
        case .serious: return "WARM"
        case .critical: return "HOT"
        default: return "OK"
        }
    }

    private func telemetryDotPill(label: String, value: String, color: Color) -> some View {
        HStack(spacing: 5) {
            Circle()
                .fill(color)
                .frame(width: 7, height: 7)
                .shadow(color: color.opacity(0.8), radius: 3)
            Text(label)
                .font(.system(size: 9, weight: .bold, design: .monospaced))
                .foregroundStyle(.white.opacity(0.6))
            Text(value)
                .font(.system(size: 10, weight: .bold, design: .monospaced))
                .foregroundStyle(.white)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 5)
        .sentinelHudPill(border: color.opacity(0.45))
    }

    private func inventoryChip(icon: String, count: Int, color: Color) -> some View {
        HStack(spacing: 3) {
            Image(systemName: icon)
                .font(.system(size: 10))
                .foregroundStyle(color)
            Text("\(count)")
                .font(.caption2.bold().monospacedDigit())
                .foregroundStyle(.white)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 5)
        .sentinelHudPill()
    }

    private func instrumentButton(
        title: String,
        icon: String,
        tint: Color,
        badge: String? = nil,
        active: Bool = false,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            HStack(spacing: 5) {
                Image(systemName: icon)
                    .font(.caption2.bold())
                    .foregroundStyle(active ? .black : tint)
                Text(title)
                    .font(.caption.bold())
                    .foregroundStyle(active ? .black : .white)
                if let badge {
                    Text(badge)
                        .font(.system(size: 10, weight: .bold, design: .monospaced))
                        .padding(.horizontal, 5)
                        .padding(.vertical, 1)
                        .background(tint.opacity(0.25), in: Capsule())
                        .foregroundStyle(tint)
                }
            }
            .frame(maxWidth: .infinity)
            .padding(.vertical, 9)
            .background(
                active ? tint : SentinelTheme.hudGlass,
                in: Capsule()
            )
            .overlay(
                Capsule().stroke(active ? tint : SentinelTheme.borderSubtle, lineWidth: 1)
            )
        }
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

// MARK: - Session Setup Sheet

private struct SessionSetupSheet: View {
    @Environment(\.dismiss) private var dismiss
    @Binding var zoneHint: String
    @Binding var spaceHint: String
    @Binding var showFeaturePoints: Bool
    @Binding var autoAprilTagEnabled: Bool
    let isSessionActive: Bool
    let relocalizedMapId: String?
    let onApplyHints: () -> Void
    let onStartFreshSession: () -> Void

    var body: some View {
        NavigationStack {
            Form {
                Section("Zone & Space Hints") {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            ForEach(SentinelCaptureVocabulary.zonePresets, id: \.self) { z in
                                Button(z) { zoneHint = z }
                                    .font(.caption.bold().monospaced())
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 6)
                                    .background(zoneHint == z ? SentinelTheme.cyan : SentinelTheme.bgSurface, in: Capsule())
                                    .foregroundStyle(zoneHint == z ? .black : .white)
                            }
                        }
                    }

                    TextField("Custom Zone (e.g. fl01, fl01-fl02)", text: $zoneHint)
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.never)

                    TextField("Space Slug (e.g. mechanical-room)", text: $spaceHint)
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.never)

                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            ForEach(SentinelCaptureVocabulary.spacePresets, id: \.self) { preset in
                                Button(preset) { spaceHint = preset }
                                    .font(.caption2.monospaced())
                                    .padding(.horizontal, 9)
                                    .padding(.vertical, 5)
                                    .background(SentinelTheme.bgSurface, in: Capsule())
                                    .foregroundStyle(.secondary)
                            }
                        }
                    }
                }

                Section("Telemetry Overlay") {
                    Toggle("Auto-Detect AprilTag 36h11 (00–09)", isOn: $autoAprilTagEnabled)
                    Toggle("Show ARKit Visual Feature Points", isOn: $showFeaturePoints)
                }

                if let wm = relocalizedMapId {
                    Section("Relocalization Source") {
                        LabeledContent("ARWorldMap", value: wm)
                    }
                }

                Section {
                    if isSessionActive {
                        Button("Update Active Session Hints") {
                            onApplyHints()
                            dismiss()
                        }
                        .foregroundStyle(SentinelTheme.cyan)
                    }

                    Button("Start New Spatial Session", role: .destructive) {
                        onStartFreshSession()
                        dismiss()
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(SentinelTheme.bgPrimary)
            .navigationTitle("Session Setup")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }
}

// MARK: - AprilTag & Architectural Landmark Tagging Sheet

private struct AnchorTaggingSheet: View {
    @Environment(\.dismiss) private var dismiss
    @ObservedObject var manager: CaptureSessionManager
    let zoneHint: String
    let spaceHint: String
    let onAnchored: (String) -> Void
    let onFailed: (String) -> Void

    @State private var selectedTab: Int = 0
    @State private var customAnchorName: String = ""
    @State private var customControlPointId: String = ""
    @State private var customAnchorKind: String = "architectural_landmark"

    private let tagColumns = Array(repeating: GridItem(.flexible(), spacing: 10), count: 5)

    var body: some View {
        NavigationStack {
            VStack(spacing: 14) {
                Picker("Anchor Mode", selection: $selectedTab) {
                    Text("AprilTag 00–09").tag(0)
                    Text("Landmarks").tag(1)
                    Text("Dropped (\(manager.droppedAnchors.count))").tag(2)
                }
                .pickerStyle(.segmented)
                .padding(.horizontal)

                if selectedTab == 0 {
                    ScrollView {
                        VStack(alignment: .leading, spacing: 14) {
                            Text("Aim the reticle at the center of a printed 150.0 mm AprilTag 36h11 card and tap its ID to bind a 3D raycast ARAnchor.")
                                .font(.caption)
                                .foregroundStyle(.secondary)

                            LazyVGrid(columns: tagColumns, spacing: 10) {
                                ForEach(SentinelCaptureVocabulary.aprilTagIds, id: \.self) { tagId in
                                    let isDropped = manager.droppedAprilTagIds.contains(tagId)
                                    Button {
                                        if let rec = manager.dropAprilTagAnchor(tagId: tagId) {
                                            onAnchored("Anchored \(rec.controlPointId ?? rec.name) (0.150 m)")
                                            dismiss()
                                        } else {
                                            onFailed("No LiDAR hit at reticle — move closer to Tag \(String(format: "%02d", tagId))")
                                        }
                                    } label: {
                                        VStack(spacing: 4) {
                                            Text(String(format: "%02d", tagId))
                                                .font(.title3.bold().monospacedDigit())
                                            Text("TAG")
                                                .font(.system(size: 9, weight: .bold, design: .monospaced))
                                                .foregroundStyle(.secondary)
                                            if isDropped {
                                                Image(systemName: "checkmark.circle.fill")
                                                    .font(.caption2)
                                                    .foregroundStyle(SentinelTheme.emerald)
                                            }
                                        }
                                        .frame(maxWidth: .infinity)
                                        .padding(.vertical, 12)
                                        .background(
                                            isDropped ? SentinelTheme.emerald.opacity(0.16) : SentinelTheme.bgElevated,
                                            in: RoundedRectangle(cornerRadius: 12, style: .continuous)
                                        )
                                        .overlay(
                                            RoundedRectangle(cornerRadius: 12, style: .continuous)
                                                .stroke(isDropped ? SentinelTheme.emerald : SentinelTheme.cyan.opacity(0.55), lineWidth: 1.5)
                                        )
                                    }
                                    .foregroundStyle(.white)
                                }
                            }

                            HStack(spacing: 8) {
                                Image(systemName: "qrcode")
                                    .foregroundStyle(SentinelTheme.cyan)
                                Text("Family: tag36h11 • Black border: 0.150 m • anchor_kind: apriltag")
                                    .font(.caption2.monospaced())
                                    .foregroundStyle(.secondary)
                            }
                            .padding(10)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .sentinelCard()
                        }
                        .padding(.horizontal)
                    }
                } else if selectedTab == 1 {
                    Form {
                        Section("Architectural Corner Presets") {
                            ForEach(SentinelCaptureVocabulary.landmarkCornerPresets, id: \.self) { preset in
                                Button {
                                    let safeSpace = SentinelCaptureVocabulary.sanitizeSlug(spaceHint, fallback: "room")
                                    let cpId = "cp_\(zoneHint)_\(safeSpace)_\(preset)"
                                    if let rec = manager.dropLandmarkAnchor(
                                        name: preset,
                                        controlPointId: cpId,
                                        kind: "architectural_landmark"
                                    ) {
                                        onAnchored("Anchored \(rec.controlPointId ?? rec.name)")
                                        dismiss()
                                    } else {
                                        onFailed("No surface hit at reticle for \(preset)")
                                    }
                                } label: {
                                    HStack {
                                        Text(preset)
                                            .font(.subheadline.monospaced())
                                            .foregroundStyle(.white)
                                        Spacer()
                                        Text("Drop")
                                            .font(.caption.bold())
                                            .foregroundStyle(SentinelTheme.cyan)
                                    }
                                }
                            }
                        }

                        Section("Custom Anchor") {
                            TextField("Name (e.g. panel_corner_top_left)", text: $customAnchorName)
                                .autocorrectionDisabled()
                                .textInputAutocapitalization(.never)
                            TextField("Control Point ID (optional)", text: $customControlPointId)
                                .autocorrectionDisabled()
                                .textInputAutocapitalization(.never)
                            Picker("Anchor Kind", selection: $customAnchorKind) {
                                Text("architectural_landmark").tag("architectural_landmark")
                                Text("equipment").tag("equipment")
                                Text("apriltag").tag("apriltag")
                                Text("custom").tag("custom")
                            }
                            Button("Drop Custom Anchor") {
                                let name = customAnchorName.trimmingCharacters(in: .whitespacesAndNewlines)
                                guard !name.isEmpty else { return }
                                let cp = customControlPointId.trimmingCharacters(in: .whitespacesAndNewlines)
                                if let rec = manager.dropLandmarkAnchor(
                                    name: name,
                                    controlPointId: cp.isEmpty ? nil : cp,
                                    kind: customAnchorKind
                                ) {
                                    onAnchored("Anchored \(rec.controlPointId ?? rec.name)")
                                    dismiss()
                                } else {
                                    onFailed("No surface hit at reticle")
                                }
                            }
                            .disabled(customAnchorName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        }
                    }
                    .scrollContentBackground(.hidden)
                } else {
                    List {
                        if manager.droppedAnchors.isEmpty {
                            Text("No anchors dropped yet in this session.")
                                .foregroundStyle(.secondary)
                        } else {
                            ForEach(manager.droppedAnchors) { anchor in
                                VStack(alignment: .leading, spacing: 3) {
                                    Text(anchor.controlPointId ?? anchor.name)
                                        .font(.subheadline.bold().monospaced())
                                        .foregroundStyle(anchor.anchorKind == "apriltag" ? SentinelTheme.cyan : SentinelTheme.amber)
                                    Text("\(anchor.anchorKind) • \(anchor.name)")
                                        .font(.caption)
                                        .foregroundStyle(.secondary)
                                }
                                .swipeActions(edge: .trailing) {
                                    Button("Remove", role: .destructive) {
                                        manager.removeAnchor(id: anchor.anchorId)
                                    }
                                }
                            }
                        }
                    }
                    .scrollContentBackground(.hidden)
                }
            }
            .background(SentinelTheme.bgPrimary.ignoresSafeArea())
            .navigationTitle("Control Points & AprilTags")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close") { dismiss() }
                }
            }
        }
    }
}

// MARK: - Equipment / Infrastructure Annotation Sheet

private struct AnnotationEntrySheet: View {
    @Environment(\.dismiss) private var dismiss
    let lastFrameId: String?
    let onSave: (String, String, String?, String?, Bool, Bool, Bool) -> Void

    @State private var layer: String = "electrical"
    @State private var label: String = ""
    @State private var linkedElementId: String = ""
    @State private var notes: String = ""
    @State private var attachToLastFrame: Bool = true
    @State private var captureFreshFrame: Bool = false
    @State private var raycastAtCrosshair: Bool = true

    var body: some View {
        NavigationStack {
            Form {
                Section("Quick Equipment Presets") {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) {
                            ForEach(SentinelCaptureVocabulary.annotationQuickLabels, id: \.label) { preset in
                                Button {
                                    layer = preset.layer
                                    label = preset.label
                                } label: {
                                    Label(preset.label, systemImage: SentinelTheme.layerIcon(preset.layer))
                                        .font(.caption.bold())
                                        .padding(.horizontal, 10)
                                        .padding(.vertical, 6)
                                        .background(SentinelTheme.layerColor(preset.layer).opacity(0.18), in: Capsule())
                                        .foregroundStyle(SentinelTheme.layerColor(preset.layer))
                                }
                            }
                        }
                    }
                }

                Section("Annotation Details") {
                    Picker("Layer", selection: $layer) {
                        ForEach(SentinelCaptureVocabulary.annotationLayers, id: \.self) { item in
                            Label(item.capitalized, systemImage: SentinelTheme.layerIcon(item)).tag(item)
                        }
                    }

                    TextField("Label (e.g. Main Water Shutoff)", text: $label)
                    TextField("Linked Sentinel Element ID (optional)", text: $linkedElementId)
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.never)
                    TextField("Notes (circuit #, model, rating...)", text: $notes, axis: .vertical)
                        .lineLimit(2...4)
                }

                Section("Spatial & Frame Binding") {
                    Toggle("Raycast 3D point at reticle", isOn: $raycastAtCrosshair)
                    Toggle("Capture fresh pose-synced photo now", isOn: $captureFreshFrame)
                    if !captureFreshFrame {
                        Toggle(
                            lastFrameId.map { "Link to last frame (\($0))" } ?? "Link to last frame (none yet)",
                            isOn: $attachToLastFrame
                        )
                        .disabled(lastFrameId == nil)
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(SentinelTheme.bgPrimary)
            .navigationTitle("Add Annotation")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        onSave(label, layer, linkedElementId, notes, attachToLastFrame, captureFreshFrame, raycastAtCrosshair)
                        dismiss()
                    }
                    .disabled(label.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }
    }
}

// MARK: - Manual Laser / Steel Tape Reference Measurement Sheet

private struct ManualMeasurementSheet: View {
    @Environment(\.dismiss) private var dismiss
    let onSave: (String, String, Double, Double?) -> Void

    @State private var label: String = "room_length"
    @State private var method: String = "laser_meter"
    @State private var valueText: String = ""
    @State private var unit: String = "m"

    private let quickLabels = [
        "room_length",
        "room_width",
        "ceiling_height",
        "doorway_width",
        "doorway_wall_thickness",
    ]

    var body: some View {
        NavigationStack {
            Form {
                Section("Ground-Truth Reference Measurement") {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            ForEach(quickLabels, id: \.self) { preset in
                                Button(preset) { label = preset }
                                    .font(.caption2.bold().monospaced())
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 6)
                                    .background(label == preset ? SentinelTheme.emerald : SentinelTheme.bgSurface, in: Capsule())
                                    .foregroundStyle(label == preset ? .black : .white)
                            }
                        }
                    }

                    TextField("Label", text: $label)
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.never)

                    Picker("Instrument", selection: $method) {
                        Text("Laser Meter (±2 mm)").tag("laser_meter")
                        Text("Steel Tape (±3 mm)").tag("steel_tape")
                    }
                    .pickerStyle(.segmented)

                    HStack {
                        TextField("Distance", text: $valueText)
                            .keyboardType(.decimalPad)
                        Picker("Unit", selection: $unit) {
                            Text("m").tag("m")
                            Text("in").tag("in")
                            Text("ft").tag("ft")
                        }
                        .pickerStyle(.segmented)
                        .frame(width: 120)
                    }

                    if let meters = parsedMeters {
                        Text(String(format: "Stored in schema as %.4f m (%.2f in)", meters, meters * 39.3701))
                            .font(.caption.monospacedDigit())
                            .foregroundStyle(SentinelTheme.emerald)
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(SentinelTheme.bgPrimary)
            .navigationTitle("Log Reference Measure")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        guard let meters = parsedMeters else { return }
                        let acc: Double = (method == "laser_meter") ? 2.0 : 3.0
                        onSave(label, method, meters, acc)
                        dismiss()
                    }
                    .disabled(parsedMeters == nil || label.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }
    }

    private var parsedMeters: Double? {
        guard let v = Double(valueText.replacingOccurrences(of: ",", with: ".")), v > 0 else {
            return nil
        }
        switch unit {
        case "in": return v * 0.0254
        case "ft": return v * 0.3048
        default: return v
        }
    }
}

// MARK: - 1-Tap Next Room Picker & Post-Finish Summary Sheet

private struct NextRoomPickerSheet: View {
    @Environment(\.dismiss) private var dismiss
    let savedSummary: FinalizedPackageSummary?
    @ObservedObject var packageStore: PackageStore
    let initialZone: String
    let currentSpace: String
    let onSelectRoom: (String, String, Bool) -> Void
    let onDismissOnly: () -> Void

    @State private var selectedZone: String = "fl01"
    @State private var customRoomName: String = ""
    @State private var autoStartWalk: Bool = true

    private let columns = [
        GridItem(.flexible(), spacing: 10),
        GridItem(.flexible(), spacing: 10),
    ]

    private let indoorZones = ["fl00", "fl01", "fl02", "fl03", "fl00-fl01", "fl01-fl02", "garage", "attic"]

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    if let s = savedSummary {
                        savedBannerCard(s)
                    }

                    // Floor / Zone quick pills
                    VStack(alignment: .leading, spacing: 8) {
                        Text("1. Select Floor / Zone")
                            .font(.caption.bold())
                            .foregroundStyle(SentinelTheme.fgMuted)
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 8) {
                                ForEach(indoorZones, id: \.self) { z in
                                    let selected = (selectedZone == z)
                                    Button {
                                        selectedZone = z
                                    } label: {
                                        Text(z.uppercased())
                                            .font(.caption.bold().monospaced())
                                            .padding(.horizontal, 12)
                                            .padding(.vertical, 8)
                                            .background(selected ? SentinelTheme.orange : SentinelTheme.bgElevated, in: Capsule())
                                            .overlay(Capsule().stroke(selected ? SentinelTheme.orange : SentinelTheme.borderSubtle, lineWidth: 1))
                                            .foregroundStyle(selected ? SentinelTheme.bgPrimary : SentinelTheme.fgPrimary)
                                    }
                                }
                            }
                        }
                    }

                    Toggle(isOn: $autoStartWalk) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Start Auto-Walk Immediately")
                                .font(.subheadline.bold())
                                .foregroundStyle(SentinelTheme.fgPrimary)
                            Text("Tap a room below and start walking — hands-free capture turns on automatically.")
                                .font(.caption2)
                                .foregroundStyle(SentinelTheme.fgMuted)
                        }
                    }
                    .tint(SentinelTheme.orange)
                    .padding(12)
                    .sentinelCard()

                    // Room grid with automatic checkmarks for already-scanned rooms!
                    let doneSpaces = packageStore.scannedSpaces(in: selectedZone)
                    VStack(alignment: .leading, spacing: 8) {
                        HStack {
                            Text("2. Tap Next Room to Scan")
                                .font(.caption.bold())
                                .foregroundStyle(SentinelTheme.fgMuted)
                            Spacer()
                            if !doneSpaces.isEmpty {
                                Text("\(doneSpaces.count) done on \(selectedZone.uppercased())")
                                    .font(.caption2.bold().monospaced())
                                    .foregroundStyle(SentinelTheme.green)
                            }
                        }

                        LazyVGrid(columns: columns, spacing: 10) {
                            ForEach(SentinelCaptureVocabulary.spacePresets, id: \.self) { room in
                                let isDone = doneSpaces.contains(room)
                                Button {
                                    onSelectRoom(selectedZone, room, autoStartWalk)
                                    dismiss()
                                } label: {
                                    HStack(spacing: 8) {
                                        Image(systemName: isDone ? "checkmark.circle.fill" : "plus.circle")
                                            .foregroundStyle(isDone ? SentinelTheme.green : SentinelTheme.orange)
                                        Text(room.replacingOccurrences(of: "-", with: " ").capitalized)
                                            .font(.caption.bold())
                                            .foregroundStyle(SentinelTheme.fgPrimary)
                                            .lineLimit(1)
                                            .minimumScaleFactor(0.8)
                                        Spacer(minLength: 0)
                                    }
                                    .padding(12)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .background(
                                        isDone ? SentinelTheme.green.opacity(0.12) : SentinelTheme.bgElevated,
                                        in: RoundedRectangle(cornerRadius: 12, style: .continuous)
                                    )
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 12, style: .continuous)
                                            .stroke(isDone ? SentinelTheme.green.opacity(0.55) : SentinelTheme.borderSubtle, lineWidth: 1)
                                    )
                                }
                            }
                        }
                    }

                    // Custom room name entry
                    VStack(alignment: .leading, spacing: 8) {
                        Text("Or Enter Custom Room Name")
                            .font(.caption.bold())
                            .foregroundStyle(SentinelTheme.fgMuted)
                        HStack(spacing: 8) {
                            TextField("e.g. pantry, sun-room, closet-master", text: $customRoomName)
                                .autocorrectionDisabled()
                                .textInputAutocapitalization(.never)
                                .padding(11)
                                .background(SentinelTheme.bgSurface, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                                .foregroundStyle(SentinelTheme.fgPrimary)

                            Button {
                                let slug = SentinelCaptureVocabulary.sanitizeSlug(customRoomName, fallback: "room")
                                onSelectRoom(selectedZone, slug, autoStartWalk)
                                dismiss()
                            } label: {
                                Text("Go")
                                    .font(.subheadline.bold())
                                    .padding(.horizontal, 16)
                                    .padding(.vertical, 11)
                                    .background(SentinelTheme.orange, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                                    .foregroundStyle(SentinelTheme.bgPrimary)
                            }
                            .disabled(customRoomName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        }
                    }
                    .padding(12)
                    .sentinelCard()
                }
                .padding(16)
            }
            .background(SentinelTheme.bgPrimary.ignoresSafeArea())
            .navigationTitle(savedSummary != nil ? "Room Saved!" : "Switch / New Room")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close") {
                        onDismissOnly()
                        dismiss()
                    }
                    .foregroundStyle(SentinelTheme.fgMuted)
                }
            }
            .onAppear {
                selectedZone = indoorZones.contains(initialZone) ? initialZone : "fl01"
            }
        }
    }

    private func savedBannerCard(_ s: FinalizedPackageSummary) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Image(systemName: "checkmark.seal.fill")
                    .font(.title3)
                    .foregroundStyle(SentinelTheme.green)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Saved \(s.packageId).scpkg")
                        .font(.caption.bold().monospaced())
                        .foregroundStyle(SentinelTheme.fgPrimary)
                        .lineLimit(1)
                    Text(String(format: "%d frames • %d tags • %02d:%02d", s.frameCount, s.anchorCount, s.durationSeconds / 60, s.durationSeconds % 60))
                        .font(.caption2)
                        .foregroundStyle(SentinelTheme.fgMuted)
                }
                Spacer()
            }
            HStack(spacing: 8) {
                miniCheck("Mesh OBJ", ok: s.hasMesh)
                miniCheck("ARWorldMap", ok: s.hasWorldMap)
                miniCheck("SHA-256", ok: true)
            }
        }
        .padding(14)
        .sentinelCard(highlight: SentinelTheme.green)
    }

    private func miniCheck(_ label: String, ok: Bool) -> some View {
        Label(label, systemImage: ok ? "checkmark.circle.fill" : "minus.circle")
            .font(.system(size: 10, weight: .bold))
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background((ok ? SentinelTheme.green : SentinelTheme.fgMuted).opacity(0.16), in: Capsule())
            .foregroundStyle(ok ? SentinelTheme.green : SentinelTheme.fgMuted)
    }
}
