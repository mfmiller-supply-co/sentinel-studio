import ARKit
import Foundation
import RoomPlan
import SwiftUI
import UIKit
import simd

// MARK: - Room & Hallway Picker Model

public struct QuickScanSpace: Identifiable, Hashable {
    public let id: String
    public let title: String
    public let slug: String
    public let zone: String
    public let icon: String

    public init(title: String, slug: String, zone: String, icon: String) {
        self.id = "\(zone)_\(slug)"
        self.title = title
        self.slug = slug
        self.zone = zone
        self.icon = icon
    }
}

public enum QuickFloorGroup: String, CaseIterable, Identifiable {
    case firstFloor = "fl01"
    case lowerLevel = "fl00"
    case exterior = "ext"

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .firstFloor: return "1st Floor"
        case .lowerLevel: return "Lower"
        case .exterior: return "Exterior"
        }
    }

    public var spaces: [QuickScanSpace] {
        switch self {
        case .firstFloor:
            return [
                QuickScanSpace(title: "Main Suite", slug: "main-suite", zone: "fl01", icon: "bed.double.fill"),
                QuickScanSpace(title: "Main Bath", slug: "main-bath", zone: "fl01", icon: "shower.fill"),
                QuickScanSpace(title: "Office", slug: "office", zone: "fl01", icon: "desktopcomputer"),
                QuickScanSpace(title: "Laundry", slug: "laundry", zone: "fl01", icon: "washer.fill"),
                QuickScanSpace(title: "East Hallway", slug: "east-hallway", zone: "fl01", icon: "arrow.left.and.right"),
                QuickScanSpace(title: "Great Room", slug: "great-room", zone: "fl01", icon: "sofa.fill"),
                QuickScanSpace(title: "Kitchen", slug: "kitchen", zone: "fl01", icon: "fork.knife"),
                QuickScanSpace(title: "Entry & Stairs", slug: "entry-stairs", zone: "fl01", icon: "stairs"),
                QuickScanSpace(title: "West N Hall", slug: "west-north-hallway", zone: "fl01", icon: "arrow.left.and.right"),
                QuickScanSpace(title: "West S Hall", slug: "west-south-hallway", zone: "fl01", icon: "arrow.left.and.right"),
                QuickScanSpace(title: "Hall Bath", slug: "hall-bath", zone: "fl01", icon: "bathtub.fill"),
                QuickScanSpace(title: "Powder Room", slug: "powder-room", zone: "fl01", icon: "sink.fill"),
                QuickScanSpace(title: "NW Bedroom", slug: "nw-bedroom", zone: "fl01", icon: "bed.double"),
                QuickScanSpace(title: "SW Bedroom", slug: "sw-bedroom", zone: "fl01", icon: "bed.double"),
            ]
        case .lowerLevel:
            return [
                QuickScanSpace(title: "Service Room", slug: "service-room", zone: "fl00", icon: "wrench.and.screwdriver.fill"),
                QuickScanSpace(title: "Under-Stairs", slug: "under-stairs", zone: "fl00", icon: "door.left.hand.closed"),
                QuickScanSpace(title: "Lower Living", slug: "lower-living", zone: "fl00", icon: "tv.fill"),
                QuickScanSpace(title: "Lower Stairs", slug: "lower-stair-hall", zone: "fl00", icon: "stairs"),
                QuickScanSpace(title: "2-Car Garage", slug: "garage", zone: "fl00", icon: "car.2.fill"),
                QuickScanSpace(title: "In-Law Living", slug: "inlaw-suite", zone: "fl00", icon: "house.fill"),
                QuickScanSpace(title: "In-Law Bath", slug: "inlaw-bath", zone: "fl00", icon: "shower.fill"),
                QuickScanSpace(title: "In-Law Bed", slug: "inlaw-bedroom", zone: "fl00", icon: "bed.double.fill"),
            ]
        case .exterior:
            return [
                QuickScanSpace(title: "Front Porch", slug: "front-porch", zone: "ext", icon: "door.left.hand.open"),
                QuickScanSpace(title: "Deck & Patio", slug: "deck-patio", zone: "ext", icon: "sun.max.fill"),
                QuickScanSpace(title: "Driveway", slug: "driveway", zone: "ext", icon: "road.lanes"),
                QuickScanSpace(title: "Yard & Well", slug: "yard-utilities", zone: "ext", icon: "leaf.fill"),
            ]
        }
    }
}

public enum UnifiedCaptureSubMode: String, CaseIterable, Identifiable {
    case autoScan = "Auto Scan"
    case closeUp = "Close-Up"

    public var id: String { rawValue }
}

public struct UnifiedScanResult: Identifiable, Sendable {
    public let id: String
    public let packageURL: URL
    public let zone: String
    public let spaceTitle: String
    public let spaceSlug: String
    public let autoPhotoCount: Int
    public let manualPhotoCount: Int
    public let hasRoomPlan: Bool
    public let durationSeconds: Int
}

// MARK: - Unified Single-Screen Scanner View

/// One-screen Sentinel Capture experience:
/// 1. Pick a room / hallway and tap Start.
/// 2. Live Apple RoomPlan floor-planning + automatic pose-keyframe HEIC/LiDAR photo capture run simultaneously.
/// 3. Flip to "Close-Up" anytime on the same screen to pause auto-photos and take manual tagged close-ups.
/// 4. Tap Finish -> 1-tap LAN upload straight to Sentinel Studio -> Scan Next Room!
public struct UnifiedRoomScannerView: View {
    @ObservedObject var packageStore: PackageStore
    @ObservedObject var uploader: LanUploader
    var onSelectMode: ((SentinelCaptureMode) -> Void)? = nil

    @StateObject private var controller = UnifiedRoomScanController()
    @StateObject private var voiceRecorder = VoiceTagRecorder()
    @AppStorage("sentinelStudioBaseURL") private var studioURLString: String = "http://sentinel-studio.local:8765"

    @State private var selectedFloor: QuickFloorGroup = .firstFloor
    @State private var selectedSpace: QuickScanSpace = QuickFloorGroup.firstFloor.spaces[1]
    @State private var showRoomPickerSheet: Bool = false
    @State private var showCustomRoomAlert: Bool = false
    @State private var customRoomDraft: String = ""
    @State private var showSessionsSheet: Bool = false
    @State private var showSettingsSheet: Bool = false
    @State private var showServerEditor: Bool = false
    @State private var uploadSuccessMessage: String? = nil
    @State private var uploadErrorMessage: String? = nil

    private let closeUpTags: [(label: String, layer: String)] = [
        ("Important", "architectural"),
        ("Equipment", "hvac"),
        ("Serial / Label", "electrical"),
        ("Finish", "architectural"),
        ("Plumbing", "plumbing"),
        ("Electrical", "electrical"),
    ]
    @State private var selectedCloseUpTagIdx: Int = 0

    public init(
        packageStore: PackageStore,
        uploader: LanUploader,
        onSelectMode: ((SentinelCaptureMode) -> Void)? = nil
    ) {
        self.packageStore = packageStore
        self.uploader = uploader
        self.onSelectMode = onSelectMode
    }

    public var body: some View {
        ZStack {
            // Full-screen live Apple RoomPlan + ARKit LiDAR camera surface
            // Recreated fresh via .id(cameraViewNonce) between rooms so RoomPlan never stalls or darkens!
            #if targetEnvironment(simulator)
            if let img = UIImage(contentsOfFile: packageStore.documentsDirectory.appendingPathComponent("demo_room_backdrop.png").path) {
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
                    pitchDeg: -2.0,
                    rollDeg: 0.4,
                    target: .indoorRoom,
                    isTrackingNormal: true,
                    isAutoWalking: true
                )
            } else {
                UnifiedRoomCaptureRepresentable(controller: controller)
                    .id(controller.cameraViewNonce)
                    .ignoresSafeArea()
            }
            #else
            UnifiedRoomCaptureRepresentable(controller: controller)
                .id(controller.cameraViewNonce)
                .ignoresSafeArea()
            #endif

            // Subtle shutter flash feedback
            if controller.shutterFlash {
                Color.white.opacity(controller.captureSubMode == .closeUp ? 0.35 : 0.14)
                    .ignoresSafeArea()
                    .allowsHitTesting(false)
            }

            // Center tilt-guided horizon crosshair during active Room Auto-Scan (lights up green when level!)
            if controller.isScanning && !controller.isFinalizing && controller.captureSubMode == .autoScan {
                SentinelTiltCrosshairView(
                    pitchDeg: controller.cameraPitchDeg,
                    rollDeg: controller.cameraRollDeg,
                    target: .indoorRoom,
                    isTrackingNormal: true,
                    isAutoWalking: true
                )
            }

            // Subtle bottom-only readability scrim (zero dark band at top when idle!)
            VStack(spacing: 0) {
                if controller.isScanning || controller.isFinalizing {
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
                .frame(height: controller.isScanning ? 220 : 185)
            }
            .ignoresSafeArea()
            .allowsHitTesting(false)

            // Main ergonomic HUD: completely clean top when idle; all controls in thumb zone
            VStack(spacing: 10) {
                topStatusWhisper
                Spacer()

                if controller.isScanning || controller.isFinalizing {
                    activeScanControls
                } else {
                    idleBottomDock

                    SentinelThumbDeck(
                        activeMode: .room,
                        packageCount: packageStore.packages.count,
                        onSelectMode: { next in
                            controller.pauseForModeSwitch()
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
                }
            }
            .padding(.horizontal, 16)
            .padding(.top, 8)
            .padding(.bottom, 12)
        }
        .background(SentinelTheme.bgPrimary.ignoresSafeArea())
        .onAppear {
            packageStore.refresh()
            controller.onScanCompleted = {
                uploadSuccessMessage = nil
                uploadErrorMessage = nil
                packageStore.refresh()
            }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.2) {
                controller.startPreviewIfIdle()
            }
        }
        .onDisappear {
            controller.pauseForModeSwitch()
        }
        .sheet(isPresented: $showRoomPickerSheet) {
            roomPickerSheet
                .presentationDetents([.medium, .large])
                .presentationDragIndicator(.visible)
                .presentationBackground(SentinelTheme.bgPrimary)
        }
        .sheet(isPresented: $showSettingsSheet, onDismiss: {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) {
                controller.startPreviewIfIdle()
            }
        }) {
            SentinelSettingsView(
                packageStore: packageStore,
                onPrepareForCameraModal: {
                    controller.pauseForModeSwitch()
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
        .sheet(item: $controller.completedResult) { result in
            scanCompleteSheet(result)
                .presentationDetents([.medium, .large])
                .presentationBackground(SentinelTheme.bgPrimary)
        }
        .alert("Custom Room or Hallway", isPresented: $showCustomRoomAlert) {
            TextField("e.g. Pantry, Stair Landing, Closet", text: $customRoomDraft)
            Button("Use Space") {
                let clean = customRoomDraft.trimmingCharacters(in: .whitespacesAndNewlines)
                if !clean.isEmpty {
                    let slug = clean
                        .lowercased()
                        .replacingOccurrences(of: "[^a-z0-9]+", with: "-", options: .regularExpression)
                        .trimmingCharacters(in: CharacterSet(charactersIn: "-"))
                    selectedSpace = QuickScanSpace(
                        title: clean,
                        slug: slug.isEmpty ? "custom-space" : slug,
                        zone: selectedFloor.rawValue,
                        icon: "mappin.circle.fill"
                    )
                }
                customRoomDraft = ""
            }
            Button("Cancel", role: .cancel) { customRoomDraft = "" }
        } message: {
            Text("Name any hallway, closet, stairwell, or custom area to scan.")
        }
    }

    // MARK: - Passive Top Status Whisper (Zero interactive buttons up high!)

    @ViewBuilder
    private var topStatusWhisper: some View {
        if controller.isScanning || controller.isFinalizing {
            HStack(spacing: 9) {
                Circle()
                    .fill(statusDotColor)
                    .frame(width: 7, height: 7)
                Text(selectedSpace.title)
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(SentinelTheme.fgBright)
                    .lineLimit(1)

                Rectangle()
                    .fill(SentinelTheme.hairline)
                    .frame(width: 1, height: 11)

                Text("\(controller.totalPhotoCount)")
                    .font(.system(size: 12, weight: .semibold, design: .monospaced))
                    .foregroundStyle(SentinelTheme.fgBright)
                Text("·")
                    .foregroundStyle(SentinelTheme.fgMuted)
                Text(formatDuration(controller.elapsedSeconds))
                    .font(.system(size: 12, weight: .medium, design: .monospaced))
                    .foregroundStyle(SentinelTheme.fgPrimary)
            }
            .padding(.horizontal, 14)
            .frame(height: 34)
            .sentinelHudPill()
        }
    }

    private var statusDotColor: Color {
        if controller.isFinalizing { return SentinelTheme.yellow }
        if !controller.isScanning { return SentinelTheme.aqua }
        return controller.captureSubMode == .autoScan ? SentinelTheme.green : SentinelTheme.accent
    }

    // MARK: - Pre-Scan: Compact Floating Glass Dock

    private var idleBottomDock: some View {
        HStack(spacing: 10) {
            // Compact room selector pill -> opens native Room Picker sheet
            Button {
                showRoomPickerSheet = true
            } label: {
                HStack(spacing: 8) {
                    Image(systemName: selectedSpace.icon)
                        .font(.system(size: 13, weight: .medium))
                        .foregroundStyle(SentinelTheme.accent)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(selectedSpace.title)
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(SentinelTheme.fgBright)
                            .lineLimit(1)
                        Text(selectedFloor.label)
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

            // Clean, properly proportioned 44pt capsule primary CTA
            Button {
                controller.startUnifiedScan(
                    zone: selectedSpace.zone,
                    spaceTitle: selectedSpace.title,
                    spaceSlug: selectedSpace.slug
                )
            } label: {
                HStack(spacing: 6) {
                    Circle()
                        .fill(SentinelTheme.bgPrimary)
                        .frame(width: 8, height: 8)
                    Text("Scan")
                        .font(.system(size: 14, weight: .semibold))
                }
                .foregroundStyle(SentinelTheme.bgPrimary)
                .padding(.horizontal, 22)
                .frame(height: 44)
                .background(SentinelTheme.accent, in: Capsule())
            }
            .buttonStyle(.plain)
        }
    }

    // MARK: - Native Room Picker Sheet

    private var roomPickerSheet: some View {
        NavigationStack {
            VStack(spacing: 14) {
                Picker("Floor", selection: $selectedFloor) {
                    ForEach(QuickFloorGroup.allCases) { floor in
                        Text(floor.label).tag(floor)
                    }
                }
                .pickerStyle(.segmented)
                .padding(.horizontal, 16)
                .padding(.top, 8)
                .onChange(of: selectedFloor) { _, newFloor in
                    if newFloor == .exterior {
                        showRoomPickerSheet = false
                        controller.pauseForModeSwitch()
                        onSelectMode?(.yard)
                    }
                }

                List {
                    Section {
                        ForEach(selectedFloor.spaces) { space in
                            let isSelected = (space.id == selectedSpace.id)
                            Button {
                                selectedSpace = space
                                showRoomPickerSheet = false
                            } label: {
                                HStack(spacing: 12) {
                                    Image(systemName: space.icon)
                                        .font(.system(size: 14))
                                        .foregroundStyle(isSelected ? SentinelTheme.accent : SentinelTheme.fgMuted)
                                        .frame(width: 22)
                                    Text(space.title)
                                        .font(.system(size: 15, weight: isSelected ? .semibold : .regular))
                                        .foregroundStyle(SentinelTheme.fgBright)
                                    Spacer()
                                    if isSelected {
                                        Image(systemName: "checkmark")
                                            .font(.system(size: 13, weight: .semibold))
                                            .foregroundStyle(SentinelTheme.accent)
                                    }
                                }
                            }
                            .listRowBackground(SentinelTheme.bgElevated)
                        }
                    }

                    Section {
                        Button {
                            showRoomPickerSheet = false
                            customRoomDraft = ""
                            showCustomRoomAlert = true
                        } label: {
                            Label("Custom Room or Hallway…", systemImage: "plus")
                                .font(.system(size: 14, weight: .medium))
                                .foregroundStyle(SentinelTheme.accent)
                        }
                        .listRowBackground(SentinelTheme.bgElevated)
                    }
                }
                .scrollContentBackground(.hidden)
            }
            .background(SentinelTheme.bgPrimary.ignoresSafeArea())
            .navigationTitle("Select Space")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Done") { showRoomPickerSheet = false }
                        .foregroundStyle(SentinelTheme.fgMuted)
                }
            }
        }
    }

    // MARK: - Active Scan Controls (Auto Scan <-> Manual Close-Up + Finish)

    private var activeScanControls: some View {
        VStack(spacing: 12) {
            if voiceRecorder.isListening || voiceRecorder.statusError != nil {
                HStack(spacing: 8) {
                    Circle()
                        .fill(voiceRecorder.isListening ? SentinelTheme.accent : SentinelTheme.red)
                        .frame(width: 8, height: 8)
                    Text(
                        voiceRecorder.statusError
                            ?? (voiceRecorder.transcript.isEmpty ? "Listening… speak equipment & connections" : voiceRecorder.transcript)
                    )
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(SentinelTheme.fgBright)
                    .lineLimit(2)
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 7)
                .sentinelHudPill()
                .transition(.opacity)
            } else if let banner = controller.feedbackBanner {
                Text(banner)
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(SentinelTheme.fgBright)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                    .sentinelHudPill()
                    .transition(.opacity)
            }

            if controller.captureSubMode == .closeUp {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(Array(closeUpTags.enumerated()), id: \.offset) { idx, tag in
                            let active = (idx == selectedCloseUpTagIdx)
                            Button {
                                selectedCloseUpTagIdx = idx
                            } label: {
                                Text(tag.label)
                                    .font(.system(size: 12, weight: active ? .semibold : .medium))
                                    .padding(.horizontal, 11)
                                    .frame(height: 28)
                                    .background(active ? SentinelTheme.fgBright : Color.black.opacity(0.45), in: Capsule())
                                    .foregroundStyle(active ? SentinelTheme.bgPrimary : Color.white.opacity(0.85))
                                    .overlay(Capsule().stroke(SentinelTheme.hairline, lineWidth: 0.75))
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
            }

            // Slim Auto / Close-Up segmented capsule + Hands-free Walk-and-Talk Voice Tag Mic
            HStack(spacing: 8) {
                HStack(spacing: 2) {
                    ForEach(UnifiedCaptureSubMode.allCases) { mode in
                        let active = (controller.captureSubMode == mode)
                        Button {
                            withAnimation(.easeInOut(duration: 0.16)) {
                                controller.captureSubMode = mode
                            }
                        } label: {
                            Text(mode == .autoScan ? "Auto" : "Close-Up")
                                .font(.system(size: 12, weight: active ? .semibold : .medium))
                                .padding(.horizontal, 16)
                                .frame(height: 28)
                                .background(
                                    active ? SentinelTheme.fgBright : Color.clear,
                                    in: Capsule()
                                )
                                .foregroundStyle(active ? SentinelTheme.bgPrimary : Color.white.opacity(0.8))
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(3)
                .sentinelHudPill()

                Button {
                    voiceRecorder.toggleListening { spoken in
                        controller.captureManualCloseUp(tagLabel: spoken, layer: "voice_note")
                    }
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: voiceRecorder.isListening ? "stop.circle.fill" : "mic.fill")
                            .font(.system(size: 12, weight: .semibold))
                        Text(voiceRecorder.isListening ? "Save Note" : "Voice")
                            .font(.system(size: 12, weight: .semibold))
                    }
                    .foregroundStyle(voiceRecorder.isListening ? SentinelTheme.bgPrimary : SentinelTheme.fgBright)
                    .padding(.horizontal, 12)
                    .frame(height: 34)
                    .background(
                        voiceRecorder.isListening ? SentinelTheme.accent : Color.clear,
                        in: Capsule()
                    )
                    .sentinelHudPill()
                }
                .buttonStyle(.plain)
            }

            // Balanced Camera Row: Cancel | Shutter | Finish
            HStack {
                Button {
                    controller.cancelScan()
                } label: {
                    Text("Cancel")
                        .font(.system(size: 13, weight: .medium))
                        .foregroundStyle(SentinelTheme.fgBright)
                        .padding(.horizontal, 16)
                        .frame(height: 38)
                        .sentinelHudPill()
                }
                .buttonStyle(.plain)
                .disabled(controller.isFinalizing)

                Spacer()

                Button {
                    let tag = closeUpTags[selectedCloseUpTagIdx]
                    controller.captureManualCloseUp(
                        tagLabel: controller.captureSubMode == .closeUp ? "Close-Up: \(tag.label)" : nil,
                        layer: tag.layer
                    )
                } label: {
                    ZStack {
                        Circle()
                            .stroke(
                                controller.captureSubMode == .closeUp ? SentinelTheme.accent : Color.white.opacity(0.9),
                                lineWidth: 3
                            )
                            .frame(width: 64, height: 64)
                        Circle()
                            .fill(controller.captureSubMode == .closeUp ? SentinelTheme.accent : SentinelTheme.fgBright)
                            .frame(width: 52, height: 52)
                    }
                }
                .buttonStyle(.plain)
                .disabled(controller.isFinalizing)

                Spacer()

                Button {
                    controller.finishAndExport()
                } label: {
                    HStack(spacing: 5) {
                        if controller.isFinalizing {
                            ProgressView()
                                .controlSize(.small)
                                .tint(SentinelTheme.bgPrimary)
                        }
                        Text(controller.isFinalizing ? "Saving" : "Done")
                            .font(.system(size: 13, weight: .semibold))
                    }
                    .foregroundStyle(SentinelTheme.bgPrimary)
                    .padding(.horizontal, 18)
                    .frame(height: 38)
                    .background(SentinelTheme.fgBright, in: Capsule())
                }
                .buttonStyle(.plain)
                .disabled(controller.isFinalizing)
            }
        }
    }

    // MARK: - Scan Complete -> 1-Tap Upload Sheet

    private func scanCompleteSheet(_ result: UnifiedScanResult) -> some View {
        VStack(spacing: 16) {
            Capsule()
                .fill(Color.white.opacity(0.2))
                .frame(width: 40, height: 5)
                .padding(.top, 8)

            HStack(spacing: 12) {
                ZStack {
                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .fill(SentinelTheme.green.opacity(0.18))
                        .frame(width: 50, height: 50)
                    Image(systemName: "checkmark.seal.fill")
                        .font(.title2)
                        .foregroundStyle(SentinelTheme.green)
                }
                VStack(alignment: .leading, spacing: 3) {
                    Text("\(result.spaceTitle) Saved")
                        .font(.title3.bold())
                        .foregroundStyle(.white)
                    Text("\(result.zone) / \(result.spaceSlug) · \(formatDuration(result.durationSeconds))")
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                }
                Spacer()
            }

            // Summary badges
            HStack(spacing: 8) {
                summaryPill(
                    icon: "camera.fill",
                    text: "\(result.autoPhotoCount) Auto + \(result.manualPhotoCount) Close-Ups",
                    color: SentinelTheme.orange
                )
                summaryPill(
                    icon: result.hasRoomPlan ? "cube.transparent.fill" : "camera.metering.matrix",
                    text: result.hasRoomPlan ? "RoomPlan 3D ✓" : "Photos + LiDAR ✓",
                    color: result.hasRoomPlan ? SentinelTheme.green : SentinelTheme.aqua
                )
            }

            // Collapsible Studio Server URL row (remembers http://sentinel-studio.local:8765 automatically!)
            VStack(alignment: .leading, spacing: 8) {
                Button {
                    withAnimation { showServerEditor.toggle() }
                } label: {
                    HStack {
                        Image(systemName: "network")
                            .foregroundStyle(SentinelTheme.aqua)
                        Text("Studio: \(studioURLString)")
                            .font(.caption.monospaced())
                            .foregroundStyle(.white.opacity(0.85))
                            .lineLimit(1)
                        Spacer()
                        Text(showServerEditor ? "Done" : "Edit")
                            .font(.caption2.bold())
                            .foregroundStyle(SentinelTheme.aqua)
                    }
                }
                if showServerEditor {
                    TextField("http://sentinel-studio.local:8765", text: $studioURLString)
                        .keyboardType(.URL)
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.never)
                        .font(.caption.monospaced())
                        .padding(10)
                        .background(SentinelTheme.bgPrimary, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                        .foregroundStyle(.white)
                }
            }
            .padding(12)
            .sentinelCard()

            // Upload progress / status
            if uploader.isUploading {
                VStack(spacing: 6) {
                    ProgressView(value: uploader.uploadProgress)
                        .tint(SentinelTheme.orange)
                    Text(uploader.uploadProgressDetail)
                        .font(.caption2.monospaced())
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
            }
            if let ok = uploadSuccessMessage {
                Label(ok, systemImage: "checkmark.circle.fill")
                    .font(.caption.bold())
                    .foregroundStyle(SentinelTheme.green)
            }
            if let err = uploadErrorMessage {
                Label(err, systemImage: "exclamationmark.triangle.fill")
                    .font(.caption.bold())
                    .foregroundStyle(SentinelTheme.red)
                    .multilineTextAlignment(.center)
            }

            // Primary 1-Tap Upload Button
            Button {
                Task {
                    uploadErrorMessage = nil
                    uploadSuccessMessage = nil
                    guard let url = URL(string: studioURLString.trimmingCharacters(in: .whitespacesAndNewlines)) else {
                        uploadErrorMessage = "Invalid Studio URL"
                        return
                    }
                    do {
                        try await uploader.uploadPackage(at: result.packageURL, sentinelBaseURL: url, bearerToken: nil)
                        uploadSuccessMessage = "Uploaded & verified in Sentinel Studio!"
                    } catch {
                        uploadErrorMessage = error.localizedDescription
                    }
                }
            } label: {
                HStack(spacing: 8) {
                    if uploader.isUploading {
                        ProgressView()
                            .controlSize(.small)
                            .tint(SentinelTheme.bgPrimary)
                    } else {
                        Image(systemName: uploadSuccessMessage != nil ? "checkmark" : "arrow.up")
                            .font(.system(size: 13, weight: .semibold))
                    }
                    Text(
                        uploader.isUploading
                            ? "Uploading…"
                            : (uploadSuccessMessage != nil ? "Uploaded · Re-Send" : "Upload to Studio")
                    )
                    .font(.system(size: 15, weight: .semibold))
                }
                .frame(maxWidth: .infinity)
                .frame(height: 46)
                .background(
                    uploadSuccessMessage != nil ? SentinelTheme.green : SentinelTheme.accent,
                    in: Capsule()
                )
                .foregroundStyle(SentinelTheme.bgPrimary)
            }
            .buttonStyle(.plain)
            .disabled(uploader.isUploading)

            // Scan Next Room button
            Button {
                controller.completedResult = nil
                controller.resetCameraSurfaceForNextRoom()
            } label: {
                Text("Scan Next Room")
                    .font(.system(size: 14, weight: .medium))
                    .frame(maxWidth: .infinity)
                    .frame(height: 42)
                    .background(SentinelTheme.bgSurface, in: Capsule())
                    .foregroundStyle(SentinelTheme.fgBright)
            }
            .buttonStyle(.plain)

            Spacer()
        }
        .padding(.horizontal, 18)
    }

    private func summaryPill(icon: String, text: String, color: Color) -> some View {
        HStack(spacing: 5) {
            Image(systemName: icon)
                .font(.caption2)
                .foregroundStyle(color)
            Text(text)
                .font(.caption2.bold())
                .foregroundStyle(.white)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 8)
        .padding(.horizontal, 10)
        .background(color.opacity(0.14), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(color.opacity(0.35), lineWidth: 1))
    }

    private func formatDuration(_ sec: Int) -> String {
        String(format: "%d:%02d", sec / 60, sec % 60)
    }
}

// MARK: - Unified RoomPlan + Auto-Keyframe Photo Controller

@MainActor
public final class UnifiedRoomScanController: ObservableObject {
    @Published public var captureSubMode: UnifiedCaptureSubMode = .autoScan
    @Published public private(set) var isScanning: Bool = false
    @Published public private(set) var isFinalizing: Bool = false
    @Published public private(set) var autoPhotoCount: Int = 0
    @Published public private(set) var manualPhotoCount: Int = 0
    @Published public private(set) var elapsedSeconds: Int = 0
    @Published public private(set) var shutterFlash: Bool = false
    @Published public private(set) var feedbackBanner: String? = nil
    @Published public var completedResult: UnifiedScanResult? = nil
    @Published public private(set) var cameraViewNonce: Int = 0
    @Published public private(set) var cameraPitchDeg: Double = 0.0
    @Published public private(set) var cameraRollDeg: Double = 0.0

    public var totalPhotoCount: Int { autoPhotoCount + manualPhotoCount }
    public var onScanCompleted: (() -> Void)?

    fileprivate weak var captureView: RoomCaptureView?
    fileprivate lazy var delegateProxy = UnifiedRoomDelegateProxy(controller: self)

    private var activeWriter: CapturePackageWriter?
    private var activeZone: String = "fl01"
    private var activeSpaceTitle: String = "Room"
    private var activeSpaceSlug: String = "room"
    private var scanStartTime: Date?
    private var pollTimer: Timer?
    private var finalizeTimeoutTask: Task<Void, Never>?
    private var pendingFinalizeAwaitingRoomPlan: Bool = false
    private var isPreviewRunning: Bool = false
    private var sessionNeedsFreshView: Bool = false
    private var startScanOnceViewReady: Bool = false
    private var attachGeneration: Int = 0

    private var lastAutoTransform: simd_float4x4?
    private var lastAutoCaptureDate: Date = .distantPast
    private var isWritingFrame: Bool = false

    public init() {}

    fileprivate func attachCaptureView(_ view: RoomCaptureView) {
        self.captureView = view
        self.sessionNeedsFreshView = false
        self.isPreviewRunning = false
        attachGeneration += 1
        let gen = attachGeneration

        // Give UIKit one layout runloop turn before launching RoomCaptureSession
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.12) { [weak self, weak view] in
            guard let self, self.attachGeneration == gen, let view, self.captureView === view else { return }
            if self.startScanOnceViewReady && self.isScanning {
                self.startScanOnceViewReady = false
                let config = RoomCaptureSession.Configuration()
                view.captureSession.run(configuration: config)
                self.isPreviewRunning = true
            } else if !self.isScanning && !self.isFinalizing && self.completedResult == nil {
                self.startPreviewIfIdle()
            }
        }
    }

    public func resetCameraSurfaceForNextRoom() {
        attachGeneration += 1
        isPreviewRunning = false
        sessionNeedsFreshView = false
        startScanOnceViewReady = false
        if let view = captureView {
            view.captureSession.arSession.pause()
            view.captureSession.stop(pauseARSession: true)
        }
        captureView = nil
        cameraViewNonce += 1
    }

    public func pauseForModeSwitch() {
        attachGeneration += 1
        isPreviewRunning = false
        startScanOnceViewReady = false
        if let view = captureView {
            view.captureSession.arSession.pause()
            view.captureSession.stop(pauseARSession: true)
        }
        captureView = nil
    }

    public func startPreviewIfIdle() {
        guard !isScanning && !isFinalizing && !isPreviewRunning else { return }
        if sessionNeedsFreshView {
            resetCameraSurfaceForNextRoom()
            return
        }
        guard RoomCaptureSession.isSupported, let view = captureView else { return }
        let config = RoomCaptureSession.Configuration()
        view.captureSession.run(configuration: config)
        isPreviewRunning = true
    }

    public func startUnifiedScan(zone: String, spaceTitle: String, spaceSlug: String) {
        guard RoomCaptureSession.isSupported else {
            feedbackBanner = "LiDAR iPhone Pro required"
            return
        }

        let sessionId = "scan_\(UUID().uuidString.prefix(8).lowercased())"
        do {
            let writer = try CapturePackageWriter(
                sessionId: sessionId,
                captureMode: "arkit_spatial",
                zoneHint: zone,
                spaceHint: spaceSlug,
                relocalizedWorldMapId: nil,
                device: DeviceMetadata.current(),
                sceneReconstruction: "roomplan_plus_keyframes",
                environmentProfile: zone == "ext" ? "outdoor_exterior" : "indoor_spatial",
                worldAlignment: "gravity",
                baseDirectory: SentinelStorageManager.shared.activeDirectoryURL
            )
            self.activeWriter = writer
        } catch {
            feedbackBanner = "Failed to start: \(error.localizedDescription)"
            return
        }

        activeZone = zone
        activeSpaceTitle = spaceTitle
        activeSpaceSlug = spaceSlug
        captureSubMode = .autoScan
        autoPhotoCount = 0
        manualPhotoCount = 0
        elapsedSeconds = 0
        lastAutoTransform = nil
        lastAutoCaptureDate = .distantPast
        isWritingFrame = false
        pendingFinalizeAwaitingRoomPlan = false
        scanStartTime = Date()
        isScanning = true
        isFinalizing = false
        feedbackBanner = "Walk slowly — auto-mapping & snapping photos"
        UIApplication.shared.isIdleTimerDisabled = true

        // Always start on a clean RoomCaptureView so RoomPlan never stalls/darkens on a 2nd/3rd room!
        if sessionNeedsFreshView || captureView == nil {
            startScanOnceViewReady = true
            isPreviewRunning = false
            captureView = nil
            cameraViewNonce += 1
        } else if let view = captureView {
            let config = RoomCaptureSession.Configuration()
            view.captureSession.run(configuration: config)
            isPreviewRunning = true
        }

        pollTimer?.invalidate()
        pollTimer = Timer.scheduledTimer(withTimeInterval: 0.10, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.onPollTick()
            }
        }
    }

    private func onPollTick() {
        guard isScanning, !isFinalizing else { return }
        if let start = scanStartTime {
            elapsedSeconds = Int(Date().timeIntervalSince(start))
        }
        if let frame = captureView?.captureSession.arSession.currentFrame {
            let t = frame.camera.transform
            let fwdRaw = SIMD3<Float>(-t.columns.2.x, -t.columns.2.y, -t.columns.2.z)
            let fwdLen = simd_length(fwdRaw)
            let rawPitch = fwdLen > 1e-4 ? Double(asin(max(-1.0, min(1.0, fwdRaw.y / fwdLen)))) * (180.0 / .pi) : 0.0
            let rawRollRad: Double
            switch UIDevice.current.orientation {
            case .landscapeLeft: rawRollRad = atan2(Double(t.columns.0.y), Double(t.columns.1.y))
            case .landscapeRight: rawRollRad = atan2(Double(-t.columns.0.y), Double(-t.columns.1.y))
            default: rawRollRad = atan2(Double(t.columns.1.y), Double(-t.columns.0.y))
            }
            let rawRoll = rawRollRad * (180.0 / .pi)
            cameraPitchDeg = cameraPitchDeg + 0.32 * (rawPitch - cameraPitchDeg)
            cameraRollDeg = cameraRollDeg + 0.32 * (rawRoll - cameraRollDeg)
        }
        guard captureSubMode == .autoScan, !isWritingFrame else { return }
        guard let frame = captureView?.captureSession.arSession.currentFrame else { return }
        guard case .normal = frame.camera.trackingState else { return }

        let now = Date()
        let dt = now.timeIntervalSince(lastAutoCaptureDate)
        let curT = frame.camera.transform

        var shouldSnap = false
        if lastAutoTransform == nil {
            if dt >= 0.8 { shouldSnap = true }
        } else if dt >= 1.15, let prevT = lastAutoTransform {
            let p0 = SIMD3<Float>(prevT.columns.3.x, prevT.columns.3.y, prevT.columns.3.z)
            let p1 = SIMD3<Float>(curT.columns.3.x, curT.columns.3.y, curT.columns.3.z)
            let dist = simd_distance(p0, p1)
            let rRel = simd_mul(simd_transpose(upper3x3(prevT)), upper3x3(curT))
            let trace = rRel.columns.0.x + rRel.columns.1.y + rRel.columns.2.z
            let cosAngle = max(-1.0, min(1.0, (trace - 1.0) * 0.5))
            let angleRad = acos(cosAngle)
            if dist >= 0.70 || angleRad >= 0.384 { // >= 0.70m or >= 22 deg
                shouldSnap = true
            }
        }

        if shouldSnap {
            lastAutoTransform = curT
            lastAutoCaptureDate = now
            captureFrameNow(frame: frame, isManual: false, tagLabel: nil, layer: nil)
        }
    }

    public func captureManualCloseUp(tagLabel: String?, layer: String?) {
        guard isScanning, !isFinalizing else { return }
        guard let frame = captureView?.captureSession.arSession.currentFrame else {
            feedbackBanner = "Camera warming up…"
            return
        }
        // Reset auto-timer slightly so manual close-up doesn't collide with auto-shutter
        lastAutoTransform = frame.camera.transform
        lastAutoCaptureDate = Date()
        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        captureFrameNow(frame: frame, isManual: true, tagLabel: tagLabel, layer: layer)
    }

    private func captureFrameNow(frame: ARFrame, isManual: Bool, tagLabel: String?, layer: String?) {
        guard let writer = activeWriter else { return }
        isWritingFrame = true
        triggerFlash()

        let capturedUtc = ISO8601DateFormatter.sentinelUtcString(fractionalSeconds: true)
        let ts = frame.timestamp
        let transform = frame.camera.transform
        let intrinsics = frame.camera.intrinsics
        let resolution = frame.camera.imageResolution
        let trackStr = encodeTracking(frame.camera.trackingState)
        let mapStr = encodeMapping(frame.worldMappingStatus)
        let pixelBox = SendablePixelBuffer(frame.capturedImage)
        let depthSnap = packDepth(from: frame)

        Task.detached(priority: .utility) { [weak self] in
            do {
                let rec = try await writer.writeFrame(
                    capturedAtUtc: capturedUtc,
                    monotonicTimestamp: ts,
                    transform: transform,
                    intrinsics: intrinsics,
                    imageResolution: resolution,
                    trackingState: trackStr,
                    worldMappingStatus: mapStr,
                    capturedImage: pixelBox,
                    depthSnapshot: depthSnap,
                    locationPrior: nil
                )
                if let label = tagLabel, !label.isEmpty {
                    let ann = AnnotationRecord(
                        annotationId: "ann_\(UUID().uuidString.prefix(8).lowercased())",
                        frameId: rec.frameId,
                        layer: layer ?? "architectural",
                        label: label,
                        linkedElementId: nil,
                        positionSession: [Double(transform.columns.3.x), Double(transform.columns.3.y), Double(transform.columns.3.z)],
                        notes: "Captured in Close-Up mode"
                    )
                    await writer.appendAnnotation(ann)
                }
                await MainActor.run { [weak self] in
                    guard let self else { return }
                    if isManual {
                        self.manualPhotoCount += 1
                        self.feedbackBanner = tagLabel != nil ? "Saved \(tagLabel!) (#\(rec.frameId))" : "Saved photo #\(rec.frameId)"
                    } else {
                        self.autoPhotoCount += 1
                        self.feedbackBanner = "Auto-snapped photo #\(rec.frameId)"
                    }
                    self.isWritingFrame = false
                }
            } catch {
                await MainActor.run { [weak self] in
                    self?.feedbackBanner = "Photo error: \(error.localizedDescription)"
                    self?.isWritingFrame = false
                }
            }
        }
    }

    public func cancelScan() {
        pollTimer?.invalidate()
        pollTimer = nil
        finalizeTimeoutTask?.cancel()
        pendingFinalizeAwaitingRoomPlan = false
        isScanning = false
        isFinalizing = false
        UIApplication.shared.isIdleTimerDisabled = false
        if let writer = activeWriter {
            try? FileManager.default.removeItem(at: writer.packageURL)
        }
        activeWriter = nil
        feedbackBanner = nil
        resetCameraSurfaceForNextRoom()
    }

    public func finishAndExport() {
        guard isScanning, !isFinalizing else { return }
        pollTimer?.invalidate()
        pollTimer = nil
        isScanning = false
        isFinalizing = true
        pendingFinalizeAwaitingRoomPlan = true
        sessionNeedsFreshView = true
        UIApplication.shared.isIdleTimerDisabled = false
        feedbackBanner = "Building 3D floor plan + packaging photos…"

        // Stop RoomCaptureSession -> triggers captureView(shouldPresent:) -> RoomBuilder processes cleanly without dark review overlay!
        captureView?.captureSession.stop()
        isPreviewRunning = false

        // Safety fallback for narrow hallways, closets, or exteriors where RoomPlan may not produce a full room:
        finalizeTimeoutTask?.cancel()
        finalizeTimeoutTask = Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 7_500_000_000)
            guard let self, self.pendingFinalizeAwaitingRoomPlan else { return }
            await self.completePackageExport(tempDir: nil, tmpUSDZ: nil, tmpJSON: nil)
        }
    }

    fileprivate func handleRoomPlanResult(tempDir: URL?, tmpUSDZ: URL?, tmpJSON: URL?) async {
        guard pendingFinalizeAwaitingRoomPlan else {
            if let tempDir { try? FileManager.default.removeItem(at: tempDir) }
            return
        }
        await completePackageExport(tempDir: tempDir, tmpUSDZ: tmpUSDZ, tmpJSON: tmpJSON)
    }

    private func completePackageExport(tempDir: URL?, tmpUSDZ: URL?, tmpJSON: URL?) async {
        pendingFinalizeAwaitingRoomPlan = false
        finalizeTimeoutTask?.cancel()

        // Wait briefly for any in-flight HEIC frame write to complete
        var spins = 0
        while isWritingFrame && spins < 20 {
            try? await Task.sleep(nanoseconds: 100_000_000)
            spins += 1
        }

        defer {
            if let tempDir { try? FileManager.default.removeItem(at: tempDir) }
            isFinalizing = false
        }

        guard let writer = activeWriter else { return }
        var hasRP = false

        do {
            if let tmpUSDZ, let tmpJSON {
                let rpDir = writer.packageURL.appendingPathComponent("roomplan", isDirectory: true)
                try FileManager.default.createDirectory(at: rpDir, withIntermediateDirectories: true)
                let dstUSDZ = rpDir.appendingPathComponent("room.usdz")
                let dstJSON = rpDir.appendingPathComponent("room.json")
                try? FileManager.default.removeItem(at: dstUSDZ)
                try? FileManager.default.removeItem(at: dstJSON)
                try FileManager.default.moveItem(at: tmpUSDZ, to: dstUSDZ)
                try FileManager.default.moveItem(at: tmpJSON, to: dstJSON)
                try await writer.recordExistingArtifact(relativePath: "roomplan/room.usdz")
                try await writer.recordExistingArtifact(relativePath: "roomplan/room.json")
                hasRP = true
            }

            let pkgURL = try await writer.finalize()
            let duration = scanStartTime.map { Int(Date().timeIntervalSince($0)) } ?? elapsedSeconds
            let result = UnifiedScanResult(
                id: writer.packageId,
                packageURL: pkgURL,
                zone: activeZone,
                spaceTitle: activeSpaceTitle,
                spaceSlug: activeSpaceSlug,
                autoPhotoCount: autoPhotoCount,
                manualPhotoCount: manualPhotoCount,
                hasRoomPlan: hasRP,
                durationSeconds: duration
            )
            activeWriter = nil
            feedbackBanner = nil
            completedResult = result
            UINotificationFeedbackGenerator().notificationOccurred(.success)
            onScanCompleted?()
        } catch {
            feedbackBanner = "Save failed: \(error.localizedDescription)"
        }
    }

    private func triggerFlash() {
        shutterFlash = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.12) { [weak self] in
            self?.shutterFlash = false
        }
    }

    private func upper3x3(_ m: simd_float4x4) -> simd_float3x3 {
        simd_float3x3(
            SIMD3<Float>(m.columns.0.x, m.columns.0.y, m.columns.0.z),
            SIMD3<Float>(m.columns.1.x, m.columns.1.y, m.columns.1.z),
            SIMD3<Float>(m.columns.2.x, m.columns.2.y, m.columns.2.z)
        )
    }

    private func encodeTracking(_ state: ARCamera.TrackingState) -> String {
        switch state {
        case .normal: return "normal"
        case .notAvailable: return "not_available"
        case .limited(.initializing): return "limited_initializing"
        case .limited(.relocalizing): return "limited_relocalizing"
        case .limited(.excessiveMotion): return "limited_excessive_motion"
        case .limited(.insufficientFeatures): return "limited_insufficient_features"
        @unknown default: return "not_available"
        }
    }

    private func encodeMapping(_ status: ARFrame.WorldMappingStatus) -> String {
        switch status {
        case .notAvailable: return "not_available"
        case .limited: return "limited"
        case .extending: return "extending"
        case .mapped: return "mapped"
        @unknown default: return "not_available"
        }
    }

    private func packDepth(from frame: ARFrame) -> PackedDepthSnapshot? {
        guard let sceneDepth = frame.sceneDepth else { return nil }
        let depthBuf = sceneDepth.depthMap
        let w = CVPixelBufferGetWidth(depthBuf)
        let h = CVPixelBufferGetHeight(depthBuf)
        guard let rawBytes = copyTightlyPackedBytes(depthBuf, bytesPerPixel: MemoryLayout<Float32>.size) else {
            return nil
        }
        let smoothBytes = frame.smoothedSceneDepth.flatMap {
            copyTightlyPackedBytes($0.depthMap, bytesPerPixel: MemoryLayout<Float32>.size)
        }
        let confBytes = sceneDepth.confidenceMap.flatMap {
            copyTightlyPackedBytes($0, bytesPerPixel: MemoryLayout<UInt8>.size)
        }
        return PackedDepthSnapshot(
            width: w,
            height: h,
            rawDepthFloat32LE: rawBytes,
            smoothedDepthFloat32LE: smoothBytes,
            confidenceUInt8: confBytes
        )
    }

    private func copyTightlyPackedBytes(_ buffer: CVPixelBuffer, bytesPerPixel: Int) -> Data? {
        CVPixelBufferLockBaseAddress(buffer, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
        guard let base = CVPixelBufferGetBaseAddress(buffer) else { return nil }
        let width = CVPixelBufferGetWidth(buffer)
        let height = CVPixelBufferGetHeight(buffer)
        let rowStride = CVPixelBufferGetBytesPerRow(buffer)
        let tightRow = width * bytesPerPixel
        var out = Data(count: tightRow * height)
        out.withUnsafeMutableBytes { dstRaw in
            guard let dst = dstRaw.baseAddress else { return }
            for row in 0..<height {
                memcpy(dst.advanced(by: row * tightRow), base.advanced(by: row * rowStride), tightRow)
            }
        }
        return out
    }
}

// MARK: - RoomCaptureViewDelegate Proxy (Safe Non-Isolated Bridge)

final class UnifiedRoomDelegateProxy: NSObject, RoomCaptureViewDelegate {
    private weak var controller: UnifiedRoomScanController?

    init(controller: UnifiedRoomScanController) {
        self.controller = controller
        super.init()
    }

    required init?(coder: NSCoder) { super.init() }
    func encode(with coder: NSCoder) {}

    func captureView(shouldPresent roomDataForProcessing: CapturedRoomData, error: Error?) -> Bool {
        // Return FALSE so RoomCaptureView NEVER enters its dark post-scan 3D review overlay!
        // Instead, process CapturedRoomData asynchronously with RoomBuilder directly.
        if error != nil {
            Task { @MainActor [weak controller] in
                await controller?.handleRoomPlanResult(tempDir: nil, tmpUSDZ: nil, tmpJSON: nil)
            }
            return false
        }

        Task.detached(priority: .userInitiated) { [weak controller] in
            let tempDir = FileManager.default.temporaryDirectory.appendingPathComponent("urp_\(UUID().uuidString)", isDirectory: true)
            do {
                let builder = RoomBuilder(options: [])
                let processedResult = try await builder.capturedRoom(from: roomDataForProcessing)
                try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
                let tmpUSDZ = tempDir.appendingPathComponent("room.usdz")
                try processedResult.export(to: tmpUSDZ, exportOptions: .parametric)

                let enc = JSONEncoder()
                enc.outputFormatting = [.prettyPrinted, .sortedKeys]
                let jsonData = try enc.encode(processedResult)
                let tmpJSON = tempDir.appendingPathComponent("room.json")
                try jsonData.write(to: tmpJSON, options: .atomic)

                await controller?.handleRoomPlanResult(tempDir: tempDir, tmpUSDZ: tmpUSDZ, tmpJSON: tmpJSON)
            } catch {
                try? FileManager.default.removeItem(at: tempDir)
                await controller?.handleRoomPlanResult(tempDir: nil, tmpUSDZ: nil, tmpJSON: nil)
            }
        }
        return false
    }

    func captureView(didPresent processedResult: CapturedRoom, error: Error?) {
        // Unused because shouldPresent returns false and processes via RoomBuilder directly.
    }
}

private struct UnifiedRoomCaptureRepresentable: UIViewRepresentable {
    let controller: UnifiedRoomScanController

    func makeUIView(context: Context) -> RoomCaptureView {
        let view = RoomCaptureView(frame: CGRect(x: 0, y: 0, width: 393, height: 852))
        view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.delegate = controller.delegateProxy
        controller.attachCaptureView(view)
        return view
    }

    func updateUIView(_ uiView: RoomCaptureView, context: Context) {}

    static func dismantleUIView(_ uiView: RoomCaptureView, coordinator: ()) {
        uiView.captureSession.arSession.pause()
        uiView.captureSession.stop(pauseARSession: true)
        uiView.delegate = nil
    }
}
