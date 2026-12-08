import SwiftUI
import UIKit

/// Top-level capture mode shared uniformly across all three Sentinel Capture camera screens.
public enum SentinelCaptureMode: String, CaseIterable, Identifiable, Sendable {
    case room = "Room"
    case object = "Object"
    case yard = "Yard"

    public var id: String { rawValue }
}

/// Canonical multi-theme palette shared with Sentinel Studio (GPUI) and Sentinel Web.
public struct SentinelPalette: Identifiable, Equatable, Sendable {
    public let id: String
    public let name: String
    public let bg0H: UInt32
    public let bg0: UInt32
    public let bg1: UInt32
    public let bg2: UInt32
    public let fg0: UInt32
    public let fg1: UInt32
    public let muted: UInt32
    public let accent: UInt32
    public let yellow: UInt32
    public let green: UInt32
    public let aqua: UInt32
    public let blue: UInt32
    public let purple: UInt32
    public let red: UInt32

    public static let millerSlate = SentinelPalette(
        id: "miller-slate", name: "Miller Slate",
        bg0H: 0x121417, bg0: 0x181b1f, bg1: 0x20242a, bg2: 0x2c323b,
        fg0: 0xf1eee7, fg1: 0xd8d5ce, muted: 0x88929e,
        accent: 0xd4884e, yellow: 0xd9b36c, green: 0x7fa87c,
        aqua: 0x7aa0b4, blue: 0x7599bd, purple: 0xa48eb8, red: 0xd46a5e
    )

    public static let gruvboxDark = SentinelPalette(
        id: "gruvbox-dark", name: "Gruvbox Dark",
        bg0H: 0x1d2021, bg0: 0x282828, bg1: 0x3c3836, bg2: 0x504945,
        fg0: 0xfbf1c7, fg1: 0xebdbb2, muted: 0xa89984,
        accent: 0xfe8019, yellow: 0xfabd2f, green: 0xb8bb26,
        aqua: 0x8ec07c, blue: 0x83a598, purple: 0xd3869b, red: 0xfb4934
    )

    public static let sentinelObsidian = SentinelPalette(
        id: "sentinel-obsidian", name: "Sentinel Obsidian",
        bg0H: 0x090d14, bg0: 0x121925, bg1: 0x1a2333, bg2: 0x2a374d,
        fg0: 0xf8fafc, fg1: 0xe2e8f0, muted: 0x94a3b8,
        accent: 0x00d4ff, yellow: 0xf59e0b, green: 0x10b981,
        aqua: 0x38bdf8, blue: 0x60a5fa, purple: 0x818cf8, red: 0xf4595e
    )

    public static let catppuccinMocha = SentinelPalette(
        id: "catppuccin-mocha", name: "Catppuccin Mocha",
        bg0H: 0x11111b, bg0: 0x1e1e2e, bg1: 0x313244, bg2: 0x45475a,
        fg0: 0xf5e0dc, fg1: 0xcdd6f4, muted: 0xa6adc8,
        accent: 0xfab387, yellow: 0xf9e2af, green: 0xa6e3a1,
        aqua: 0x94e2d5, blue: 0x89b4fa, purple: 0xcba6f7, red: 0xf38ba8
    )

    public static let tokyoNight = SentinelPalette(
        id: "tokyo-night", name: "Tokyo Night",
        bg0H: 0x16161e, bg0: 0x1a1b26, bg1: 0x24283b, bg2: 0x414868,
        fg0: 0xdce4ff, fg1: 0xc0caf5, muted: 0x7982a9,
        accent: 0xff9e64, yellow: 0xe0af68, green: 0x9ece6a,
        aqua: 0x73daca, blue: 0x7aa2f7, purple: 0xbb9af7, red: 0xf7768e
    )

    public static let nord = SentinelPalette(
        id: "nord", name: "Nord",
        bg0H: 0x242933, bg0: 0x2e3440, bg1: 0x3b4252, bg2: 0x4c566a,
        fg0: 0xeceff4, fg1: 0xe5e9f0, muted: 0x9aa5b8,
        accent: 0xd08770, yellow: 0xebcb8b, green: 0xa3be8c,
        aqua: 0x8fbcbb, blue: 0x88c0d0, purple: 0xb48ead, red: 0xbf616a
    )

    public static let rosePine = SentinelPalette(
        id: "rose-pine", name: "Rosé Pine",
        bg0H: 0x191724, bg0: 0x1f1d2e, bg1: 0x26233a, bg2: 0x403d52,
        fg0: 0xf2e9e1, fg1: 0xe0def4, muted: 0x908caa,
        accent: 0xea9a97, yellow: 0xf6c177, green: 0x9ccfd8,
        aqua: 0x56949f, blue: 0x3e8fb0, purple: 0xc4a7e7, red: 0xeb6f92
    )

    public static let all: [SentinelPalette] = [
        .millerSlate,
        .gruvboxDark,
        .sentinelObsidian,
        .catppuccinMocha,
        .tokyoNight,
        .nord,
        .rosePine,
    ]

    public static func byId(_ id: String) -> SentinelPalette {
        all.first(where: { $0.id == id }) ?? .millerSlate
    }
}

/// Live reactive Theme Engine persisted in `UserDefaults`.
@MainActor
public final class SentinelThemeManager: ObservableObject {
    public static let shared = SentinelThemeManager()
    private static let storageKey = "sentinelActiveThemeId_v2"

    @Published public private(set) var active: SentinelPalette

    private init() {
        let saved = UserDefaults.standard.string(forKey: Self.storageKey) ?? SentinelPalette.millerSlate.id
        self.active = SentinelPalette.byId(saved)
    }

    public func select(_ palette: SentinelPalette) {
        active = palette
        UserDefaults.standard.set(palette.id, forKey: Self.storageKey)
    }
}

private func hexColor(_ hex: UInt32, alpha: Double = 1.0) -> Color {
    let r = Double((hex >> 16) & 0xFF) / 255.0
    let g = Double((hex >> 8) & 0xFF) / 255.0
    let b = Double(hex & 0xFF) / 255.0
    return Color(red: r, green: g, blue: b, opacity: alpha)
}

/// Dynamic design tokens resolving straight from the active `SentinelThemeManager` palette.
@MainActor
public enum SentinelTheme {
    private static var p: SentinelPalette { SentinelThemeManager.shared.active }

    public static var bgPrimary: Color { hexColor(p.bg0H) }
    public static var bgElevated: Color { hexColor(p.bg0) }
    public static var bgSurface: Color { hexColor(p.bg1) }
    public static var bgHighlight: Color { hexColor(p.bg2) }

    public static var fgBright: Color { hexColor(p.fg0) }
    public static var fgPrimary: Color { hexColor(p.fg1) }
    public static var fgMuted: Color { hexColor(p.muted) }

    public static var hairline: Color { Color.white.opacity(0.14) }
    public static var borderSubtle: Color { Color.white.opacity(0.14) }
    public static var borderGlow: Color { hexColor(p.accent, alpha: 0.45) }

    public static var glassRimGradient: LinearGradient {
        LinearGradient(
            colors: [
                Color.white.opacity(0.28),
                Color.white.opacity(0.08),
                Color.white.opacity(0.03),
            ],
            startPoint: .topLeading,
            endPoint: .bottomTrailing
        )
    }

    public static var orange: Color { hexColor(p.accent) }
    public static var yellow: Color { hexColor(p.yellow) }
    public static var green: Color { hexColor(p.green) }
    public static var aqua: Color { hexColor(p.aqua) }
    public static var blue: Color { hexColor(p.blue) }
    public static var purple: Color { hexColor(p.purple) }
    public static var red: Color { hexColor(p.red) }

    // Semantic aliases
    public static var accent: Color { orange }
    public static var cyan: Color { aqua }
    public static var emerald: Color { green }
    public static var amber: Color { yellow }
    public static var coral: Color { red }
    public static var indigo: Color { purple }

    public static var hudGlass: Color { hexColor(p.bg0H, alpha: 0.72) }

    public static func layerIcon(_ layer: String?) -> String {
        switch layer {
        case "electrical": return "bolt.fill"
        case "plumbing": return "drop.fill"
        case "hvac": return "wind"
        case "networking": return "network"
        case "security": return "shield.fill"
        case "structural": return "building.columns.fill"
        case "architectural": return "square.split.bottomrightquarter"
        default: return "tag.fill"
        }
    }

    public static func layerColor(_ layer: String?) -> Color {
        switch layer {
        case "electrical": return yellow
        case "plumbing": return blue
        case "hvac": return aqua
        case "networking": return purple
        case "security": return red
        case "structural": return orange
        default: return aqua
        }
    }
}

// MARK: - Bottom Thumb-Zone Liquid Glass Mode Rail & Quick-Access Tray

/// Ergonomic bottom-edge Liquid Glass control rail:
/// - Left orb: Saved Scans library (with subtle forged-copper badge)
/// - Center capsule: Smooth sliding Room · Object · Yard switcher
/// - Right orb: Homeberry-style Settings & QR Mac Pairing (shows green dot when linked to Mac Studio)
public struct SentinelThumbDeck: View {
    public let activeMode: SentinelCaptureMode
    public let packageCount: Int
    public let onSelectMode: (SentinelCaptureMode) -> Void
    public let onOpenScans: () -> Void
    public let onOpenSettings: () -> Void

    @ObservedObject private var pairing = StudioPairingManager.shared
    @Namespace private var modePillNamespace

    public init(
        activeMode: SentinelCaptureMode,
        packageCount: Int,
        onSelectMode: @escaping (SentinelCaptureMode) -> Void,
        onOpenScans: @escaping () -> Void,
        onOpenSettings: @escaping () -> Void
    ) {
        self.activeMode = activeMode
        self.packageCount = packageCount
        self.onSelectMode = onSelectMode
        self.onOpenScans = onOpenScans
        self.onOpenSettings = onOpenSettings
    }

    public var body: some View {
        HStack(spacing: 10) {
            // Left Glass Orb: Scans Library
            Button {
                pairing.triggerImpactHaptic(.light)
                onOpenScans()
            } label: {
                ZStack(alignment: .topTrailing) {
                    Image(systemName: "tray.full")
                        .font(.system(size: 15, weight: .medium))
                        .foregroundStyle(SentinelTheme.fgBright)
                        .frame(width: 44, height: 44)
                        .sentinelGlassOrb()

                    if packageCount > 0 {
                        Text(packageCount > 99 ? "99+" : "\(packageCount)")
                            .font(.system(size: 9, weight: .bold, design: .monospaced))
                            .foregroundStyle(SentinelTheme.bgPrimary)
                            .padding(.horizontal, 5)
                            .frame(minWidth: 16, minHeight: 16)
                            .background(SentinelTheme.accent, in: Capsule())
                            .overlay(Capsule().stroke(Color.black.opacity(0.6), lineWidth: 1))
                            .offset(x: 3, y: -3)
                    }
                }
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Saved Scans (\(packageCount))")

            Spacer(minLength: 2)

            // Center Sculpted Liquid Glass Mode Switcher: Room · Object · Yard
            HStack(spacing: 2) {
                ForEach(SentinelCaptureMode.allCases) { mode in
                    let isSelected = (mode == activeMode)
                    Button {
                        guard !isSelected else { return }
                        pairing.triggerSelectionHaptic()
                        onSelectMode(mode)
                    } label: {
                        ZStack {
                            if isSelected {
                                Capsule()
                                    .fill(SentinelTheme.fgBright)
                                    .matchedGeometryEffect(id: "activeModeCapsule", in: modePillNamespace)
                            }
                            Text(mode.rawValue)
                                .font(.system(size: 13, weight: isSelected ? .semibold : .medium))
                                .foregroundStyle(isSelected ? SentinelTheme.bgPrimary : Color.white.opacity(0.84))
                        }
                        .frame(maxWidth: .infinity)
                        .frame(height: 36)
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(4)
            .frame(maxWidth: 236, maxHeight: 44)
            .sentinelLiquidGlassCapsule()

            Spacer(minLength: 2)

            // Right Glass Orb: Homeberry-Style Settings, QR Mac Pairing, Storage & Theme
            Button {
                pairing.triggerImpactHaptic(.light)
                onOpenSettings()
            } label: {
                ZStack(alignment: .bottomTrailing) {
                    Image(systemName: "gearshape")
                        .font(.system(size: 15, weight: .medium))
                        .foregroundStyle(SentinelTheme.fgBright)
                        .frame(width: 44, height: 44)
                        .sentinelGlassOrb()

                    Circle()
                        .fill(pairing.isReachable ? SentinelTheme.green : (pairing.isPaired ? SentinelTheme.accent : SentinelTheme.fgMuted))
                        .frame(width: 7, height: 7)
                        .overlay(Circle().stroke(Color.black.opacity(0.75), lineWidth: 1.5))
                        .offset(x: -3, y: -3)
                }
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Settings and Mac Pairing")
        }
    }
}

/// Anchored thumb-zone Liquid Glass Quick-Access pop-up tray.
/// Gives instant one-thumb access to iCloud Drive, On My iPhone, Custom Folder picker,
/// live theme swatches, and contextual mode actions without any top-of-screen reach.
public struct SentinelQuickAccessTray<ExtraContent: View>: View {
    @ObservedObject private var storage = SentinelStorageManager.shared
    @ObservedObject private var themeManager = SentinelThemeManager.shared
    @ObservedObject var packageStore: PackageStore
    public let onOpenStorageSheet: () -> Void
    @ViewBuilder public let extraContent: () -> ExtraContent

    public init(
        packageStore: PackageStore,
        onOpenStorageSheet: @escaping () -> Void,
        @ViewBuilder extraContent: @escaping () -> ExtraContent = { EmptyView() }
    ) {
        self.packageStore = packageStore
        self.onOpenStorageSheet = onOpenStorageSheet
        self.extraContent = extraContent
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            // Section 1: Storage Location (1-thumb quick switch + Choose Folder…)
            VStack(alignment: .leading, spacing: 7) {
                HStack {
                    Label("Save Scans To", systemImage: storage.shortBadgeIcon)
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(SentinelTheme.fgMuted)
                    Spacer()
                    Button {
                        onOpenStorageSheet()
                    } label: {
                        HStack(spacing: 3) {
                            Text("Choose Folder")
                                .font(.system(size: 11, weight: .medium))
                            Image(systemName: "chevron.right")
                                .font(.system(size: 9, weight: .semibold))
                        }
                        .foregroundStyle(SentinelTheme.accent)
                    }
                    .buttonStyle(.plain)
                }

                HStack(spacing: 6) {
                    quickStorageChip(
                        title: "iCloud",
                        icon: "icloud",
                        active: storage.mode == .iCloudDrive || (storage.mode == .customFolder && storage.isCustomFolderInICloud),
                        enabled: true
                    ) {
                        if storage.iCloudAvailable {
                            storage.selectMode(.iCloudDrive)
                            packageStore.refresh()
                        } else if storage.isCustomFolderInICloud {
                            storage.selectMode(.customFolder)
                            packageStore.refresh()
                        } else {
                            onOpenStorageSheet()
                        }
                    }

                    quickStorageChip(
                        title: "iPhone",
                        icon: "iphone",
                        active: storage.mode == .onDevice,
                        enabled: true
                    ) {
                        storage.selectMode(.onDevice)
                        packageStore.refresh()
                    }

                    quickStorageChip(
                        title: (storage.customFolderURL != nil && !storage.isCustomFolderInICloud)
                            ? storage.customFolderDisplayName
                            : "Folder…",
                        icon: "folder",
                        active: storage.mode == .customFolder && !storage.isCustomFolderInICloud,
                        enabled: true
                    ) {
                        onOpenStorageSheet()
                    }
                }

                Text(storage.activeLocationSummary)
                    .font(.system(size: 10, weight: .medium))
                    .foregroundStyle(SentinelTheme.fgMuted)
                    .lineLimit(1)
            }

            // Optional contextual quick actions (mode-specific)
            extraContent()

            // Section 2: Instant Live Theme Swatches
            HStack(spacing: 10) {
                Text("Theme")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(SentinelTheme.fgMuted)
                Spacer()
                HStack(spacing: 8) {
                    ForEach([SentinelPalette.millerSlate, .gruvboxDark, .sentinelObsidian, .nord]) { pal in
                        let isSelected = (themeManager.active.id == pal.id)
                        Button {
                            UISelectionFeedbackGenerator().selectionChanged()
                            withAnimation(.easeInOut(duration: 0.18)) {
                                themeManager.select(pal)
                            }
                        } label: {
                            Circle()
                                .fill(hexColor(pal.accent))
                                .frame(width: 18, height: 18)
                                .overlay(
                                    Circle()
                                        .stroke(isSelected ? SentinelTheme.fgBright : Color.clear, lineWidth: 2)
                                        .padding(-2)
                                )
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
        }
        .padding(14)
        .sentinelGlassDock(cornerRadius: 22)
        .transition(.move(edge: .bottom).combined(with: .opacity))
    }

    private func quickStorageChip(
        title: String,
        icon: String,
        active: Bool,
        enabled: Bool,
        action: @escaping () -> Void
    ) -> some View {
        Button {
            UIImpactFeedbackGenerator(style: .light).impactOccurred()
            action()
        } label: {
            HStack(spacing: 5) {
                Image(systemName: icon)
                    .font(.system(size: 11, weight: .semibold))
                Text(title)
                    .font(.system(size: 12, weight: active ? .semibold : .medium))
                    .lineLimit(1)
            }
            .frame(maxWidth: .infinity)
            .frame(height: 34)
            .background(
                active ? SentinelTheme.fgBright : Color.white.opacity(0.08),
                in: Capsule()
            )
            .foregroundStyle(
                active ? SentinelTheme.bgPrimary : (enabled ? SentinelTheme.fgBright : SentinelTheme.fgMuted.opacity(0.5))
            )
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
    }
}

/// Drop-in Sentinel Theme Picker sheet usable from anywhere in the iOS app.
public struct SentinelThemePickerSheet: View {
    @Environment(\.dismiss) private var dismiss
    @ObservedObject private var themeManager = SentinelThemeManager.shared

    public init() {}

    public var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 10) {
                    Text("Shared across Sentinel Capture, Sentinel Studio, and Sentinel Web.")
                        .font(.caption)
                        .foregroundStyle(SentinelTheme.fgMuted)
                        .frame(maxWidth: .infinity, alignment: .leading)

                    ForEach(SentinelPalette.all) { pal in
                        let selected = (themeManager.active.id == pal.id)
                        Button {
                            withAnimation(.easeInOut(duration: 0.2)) {
                                themeManager.select(pal)
                            }
                        } label: {
                            HStack(spacing: 12) {
                                VStack(alignment: .leading, spacing: 2) {
                                    HStack(spacing: 6) {
                                        Text(pal.name)
                                            .font(.subheadline.weight(.semibold))
                                            .foregroundStyle(hexColor(pal.fg0))
                                        if selected {
                                            Image(systemName: "checkmark.circle.fill")
                                                .font(.caption)
                                                .foregroundStyle(hexColor(pal.accent))
                                        }
                                    }
                                    Text(pal.id)
                                        .font(.caption2.monospaced())
                                        .foregroundStyle(hexColor(pal.muted))
                                }

                                Spacer()

                                HStack(spacing: 5) {
                                    Circle().fill(hexColor(pal.accent)).frame(width: 11, height: 11)
                                    Circle().fill(hexColor(pal.green)).frame(width: 11, height: 11)
                                    Circle().fill(hexColor(pal.aqua)).frame(width: 11, height: 11)
                                }
                            }
                            .padding(.horizontal, 14)
                            .padding(.vertical, 12)
                            .background(hexColor(pal.bg0), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: 12, style: .continuous)
                                    .stroke(selected ? hexColor(pal.accent) : Color.white.opacity(0.08), lineWidth: selected ? 1.5 : 0.75)
                            )
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(16)
            }
            .background(SentinelTheme.bgPrimary.ignoresSafeArea())
            .navigationTitle("Theme")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Done") { dismiss() }
                        .foregroundStyle(SentinelTheme.accent)
                }
            }
        }
    }
}

public struct SentinelCardModifier: ViewModifier {
    let highlight: Color?

    public func body(content: Content) -> some View {
        content
            .background(
                RoundedRectangle(cornerRadius: 14, style: .continuous)
                    .fill(SentinelTheme.bgElevated)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 14, style: .continuous)
                    .stroke(highlight?.opacity(0.45) ?? SentinelTheme.hairline, lineWidth: 0.75)
            )
    }
}

public extension View {
    func sentinelCard(highlight: Color? = nil) -> some View {
        modifier(SentinelCardModifier(highlight: highlight))
    }

    func sentinelHudPill(border: Color? = nil) -> some View {
        self
            .background(.ultraThinMaterial, in: Capsule())
            .background(Color.black.opacity(0.38), in: Capsule())
            .overlay {
                if let border {
                    Capsule().stroke(border, lineWidth: 0.8)
                } else {
                    Capsule().stroke(SentinelTheme.glassRimGradient, lineWidth: 0.8)
                }
            }
            .shadow(color: Color.black.opacity(0.24), radius: 8, y: 3)
    }

    func sentinelLiquidGlassCapsule() -> some View {
        self
            .background(.ultraThinMaterial, in: Capsule())
            .background(Color.black.opacity(0.42), in: Capsule())
            .overlay(Capsule().stroke(SentinelTheme.glassRimGradient, lineWidth: 0.9))
            .shadow(color: Color.black.opacity(0.32), radius: 12, y: 4)
    }

    func sentinelGlassOrb(highlighted: Bool = false) -> some View {
        self
            .background(.ultraThinMaterial, in: Circle())
            .background(Color.black.opacity(highlighted ? 0.0 : 0.42), in: Circle())
            .overlay(Circle().stroke(SentinelTheme.glassRimGradient, lineWidth: 0.9))
            .shadow(color: Color.black.opacity(0.30), radius: 10, y: 4)
    }

    func sentinelGlassDock(cornerRadius: CGFloat = 22) -> some View {
        self
            .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
            .background(Color.black.opacity(0.48), in: RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                    .stroke(SentinelTheme.glassRimGradient, lineWidth: 0.9)
            )
            .shadow(color: Color.black.opacity(0.36), radius: 16, y: 6)
    }
}

/// Ideal camera pitch & roll window for Sentinel's tilt-guided crosshair.
public struct SentinelTiltTarget: Equatable, Sendable {
    public let label: String
    public let minPitchDeg: Double
    public let maxPitchDeg: Double
    public let maxRollDeg: Double

    public var idealCenterPitchDeg: Double {
        (minPitchDeg + maxPitchDeg) * 0.5
    }

    public func isPitchIdeal(_ pitchDeg: Double) -> Bool {
        pitchDeg >= minPitchDeg && pitchDeg <= maxPitchDeg
    }

    public func isRollIdeal(_ rollDeg: Double) -> Bool {
        abs(rollDeg) <= maxRollDeg
    }

    public func isIdeal(pitchDeg: Double, rollDeg: Double) -> Bool {
        isPitchIdeal(pitchDeg) && isRollIdeal(rollDeg)
    }

    /// House Exterior (`ext`): level-to-slightly-upward so foundation, siding, windows, and roofline all stay framed cleanly.
    public static let houseExterior = SentinelTiltTarget(
        label: "House",
        minPitchDeg: -4.0,
        maxPitchDeg: 14.0,
        maxRollDeg: 7.0
    )

    /// Yard & Terrain (`site`): slight downward tilt so terrain grade, garden beds, tree trunks, and canopy capture cleanly.
    public static let yardTerrain = SentinelTiltTarget(
        label: "Yard",
        minPitchDeg: -18.0,
        maxPitchDeg: -2.0,
        maxRollDeg: 8.0
    )

    /// Indoor Room (`RoomPlan`): slight downward-to-level tilt covering floor-to-wall intersections cleanly.
    public static let indoorRoom = SentinelTiltTarget(
        label: "Room",
        minPitchDeg: -16.0,
        maxPitchDeg: 4.0,
        maxRollDeg: 6.0
    )
}

/// Smart horizon + pitch-guided camera crosshair that lights up in luminous emerald green
/// (with a crisp haptic lock-on) whenever the iPhone is held inside the ideal capture tilt window.
public struct SentinelTiltCrosshairView: View {
    public let pitchDeg: Double
    public let rollDeg: Double
    public let target: SentinelTiltTarget
    public let isTrackingNormal: Bool
    public let isAutoWalking: Bool

    @State private var wasIdeal: Bool = false

    public init(
        pitchDeg: Double,
        rollDeg: Double,
        target: SentinelTiltTarget,
        isTrackingNormal: Bool = true,
        isAutoWalking: Bool = false
    ) {
        self.pitchDeg = pitchDeg
        self.rollDeg = rollDeg
        self.target = target
        self.isTrackingNormal = isTrackingNormal
        self.isAutoWalking = isAutoWalking
    }

    private var isPitchIdeal: Bool { target.isPitchIdeal(pitchDeg) }
    private var isRollIdeal: Bool { target.isRollIdeal(rollDeg) }
    private var isIdeal: Bool { isPitchIdeal && isRollIdeal }

    private var primaryColor: Color {
        if isIdeal { return SentinelTheme.green }
        if isAutoWalking { return SentinelTheme.accent }
        return Color.white.opacity(0.72)
    }

    /// Vertical offset of the live floating horizon indicator relative to ideal pitch center (clamped ±24 pt).
    private var pitchOffsetPt: CGFloat {
        // Positive delta (pitched too high) pushes live sightline bar slightly up; negative pushes down.
        let delta = pitchDeg - target.idealCenterPitchDeg
        return CGFloat(max(-24.0, min(24.0, -delta * 1.15)))
    }

    /// Clamped roll angle for the rotating horizon wings.
    private var clampedRollDeg: Double {
        max(-32.0, min(32.0, rollDeg))
    }

    private var guidanceHint: String {
        if isIdeal {
            return String(format: "IDEAL · %+.0f°", pitchDeg)
        }
        if !isPitchIdeal {
            if pitchDeg < target.minPitchDeg {
                return String(format: "↑ TILT UP · %+.0f°", pitchDeg)
            } else {
                return String(format: "↓ TILT DOWN · %+.0f°", pitchDeg)
            }
        }
        return String(format: "LEVEL · %+.0f°", rollDeg)
    }

    public var body: some View {
        VStack(spacing: 10) {
            ZStack {
                // Soft emerald lock-on aura when inside the ideal tilt window
                if isIdeal {
                    Circle()
                        .fill(SentinelTheme.green.opacity(0.16))
                        .frame(width: 68, height: 68)
                        .blur(radius: 6)
                        .transition(.opacity)
                }

                // Precision corner reticle brackets (tighten slightly on lock-on!)
                ReticleBracketsShape()
                    .stroke(
                        primaryColor.opacity(isIdeal ? 1.0 : 0.78),
                        style: StrokeStyle(lineWidth: isIdeal ? 2.2 : 1.5, lineCap: .round)
                    )
                    .frame(width: 52, height: 52)
                    .scaleEffect(isIdeal ? 0.92 : 1.0)
                    .shadow(color: isIdeal ? SentinelTheme.green.opacity(0.75) : .black.opacity(0.55), radius: isIdeal ? 8 : 2)

                // Fixed center target ring
                Circle()
                    .stroke(primaryColor.opacity(isIdeal ? 0.95 : 0.45), lineWidth: isIdeal ? 1.8 : 1.1)
                    .frame(width: 12, height: 12)

                // Live floating pitch + horizon level bar (glides onto center when ideal!)
                HStack(spacing: 14) {
                    Capsule()
                        .fill(primaryColor)
                        .frame(width: isIdeal ? 18 : 14, height: isIdeal ? 2.4 : 1.8)
                    Circle()
                        .fill(primaryColor)
                        .frame(width: isIdeal ? 5.5 : 4.0, height: isIdeal ? 5.5 : 4.0)
                    Capsule()
                        .fill(primaryColor)
                        .frame(width: isIdeal ? 18 : 14, height: isIdeal ? 2.4 : 1.8)
                }
                .rotationEffect(.degrees(isRollIdeal && isPitchIdeal ? 0 : clampedRollDeg))
                .offset(y: isIdeal ? 0 : pitchOffsetPt)
                .shadow(color: isIdeal ? SentinelTheme.green.opacity(0.85) : .black.opacity(0.6), radius: isIdeal ? 6 : 2)

                // Subtle vertical pitch-zone gauge on the right edge of the reticle
                pitchZoneGauge
                    .offset(x: 42)
            }
            .animation(.spring(response: 0.22, dampingFraction: 0.78), value: isIdeal)
            .animation(.easeOut(duration: 0.08), value: pitchOffsetPt)

            // Whisper-compact angle readout pill beneath crosshair
            HStack(spacing: 5) {
                Circle()
                    .fill(isIdeal ? SentinelTheme.green : (isPitchIdeal ? SentinelTheme.yellow : Color.white.opacity(0.75)))
                    .frame(width: 5, height: 5)
                Text(guidanceHint)
                    .font(.system(size: 10, weight: .semibold, design: .monospaced))
                    .foregroundStyle(isIdeal ? SentinelTheme.green : SentinelTheme.fgBright)
            }
            .padding(.horizontal, 9)
            .padding(.vertical, 4)
            .background(.ultraThinMaterial, in: Capsule())
            .background(Color.black.opacity(isIdeal ? 0.48 : 0.36), in: Capsule())
            .overlay(
                Capsule().stroke(
                    isIdeal ? SentinelTheme.green.opacity(0.75) : Color.white.opacity(0.18),
                    lineWidth: isIdeal ? 1.0 : 0.7
                )
            )
            .shadow(color: isIdeal ? SentinelTheme.green.opacity(0.35) : .black.opacity(0.3), radius: isIdeal ? 6 : 3)
        }
        .allowsHitTesting(false)
        .onChange(of: isIdeal) { _, nowIdeal in
            if nowIdeal && !wasIdeal {
                UISelectionFeedbackGenerator().selectionChanged()
            }
            wasIdeal = nowIdeal
        }
    }

    private var pitchZoneGauge: some View {
        let trackH: CGFloat = 46
        // Map -35°..+35° onto trackH (top = +35°, bottom = -35°)
        let minNorm = CGFloat((target.minPitchDeg + 35.0) / 70.0)
        let maxNorm = CGFloat((target.maxPitchDeg + 35.0) / 70.0)
        let zoneTopY = (1.0 - max(0, min(1, maxNorm))) * trackH
        let zoneBotY = (1.0 - max(0, min(1, minNorm))) * trackH
        let zoneH = max(6, zoneBotY - zoneTopY)

        let curNorm = CGFloat((max(-35.0, min(35.0, pitchDeg)) + 35.0) / 70.0)
        let dotY = (1.0 - curNorm) * trackH

        return ZStack(alignment: .top) {
            Capsule()
                .fill(Color.white.opacity(0.22))
                .frame(width: 2.5, height: trackH)

            Capsule()
                .fill(isPitchIdeal ? SentinelTheme.green : SentinelTheme.green.opacity(0.55))
                .frame(width: isPitchIdeal ? 4.5 : 3.5, height: zoneH)
                .offset(y: zoneTopY)

            Circle()
                .fill(isIdeal ? SentinelTheme.green : Color.white)
                .frame(width: isIdeal ? 6.5 : 5.5, height: isIdeal ? 6.5 : 5.5)
                .shadow(color: isIdeal ? SentinelTheme.green.opacity(0.8) : .black.opacity(0.6), radius: 3)
                .offset(y: max(0, min(trackH - 5.5, dotY - 2.75)))
        }
        .frame(width: 8, height: trackH)
    }
}

/// Precision minimalist viewfinder reticle for Spatial Capture.
public struct SentinelReticleView: View {
    let isLocked: Bool
    let isTagDetected: Bool
    let isAutoWalking: Bool

    public init(isLocked: Bool, isTagDetected: Bool, isAutoWalking: Bool = false) {
        self.isLocked = isLocked
        self.isTagDetected = isTagDetected
        self.isAutoWalking = isAutoWalking
    }

    private var strokeColor: Color {
        if isTagDetected { return SentinelTheme.green }
        if isAutoWalking { return SentinelTheme.accent }
        return isLocked ? Color.white.opacity(0.85) : SentinelTheme.yellow
    }

    public var body: some View {
        ZStack {
            ReticleBracketsShape()
                .stroke(strokeColor.opacity(0.85), style: StrokeStyle(lineWidth: 1.5, lineCap: .round))
                .frame(width: 40, height: 40)

            Circle()
                .fill(strokeColor)
                .frame(width: 3.5, height: 3.5)
        }
        .shadow(color: .black.opacity(0.55), radius: 2)
        .allowsHitTesting(false)
    }
}

private struct ReticleBracketsShape: Shape {
    func path(in rect: CGRect) -> Path {
        let len: CGFloat = 9
        var p = Path()
        p.move(to: CGPoint(x: rect.minX, y: rect.minY + len))
        p.addLine(to: CGPoint(x: rect.minX, y: rect.minY))
        p.addLine(to: CGPoint(x: rect.minX + len, y: rect.minY))
        p.move(to: CGPoint(x: rect.maxX - len, y: rect.minY))
        p.addLine(to: CGPoint(x: rect.maxX, y: rect.minY))
        p.addLine(to: CGPoint(x: rect.maxX, y: rect.minY + len))
        p.move(to: CGPoint(x: rect.maxX, y: rect.maxY - len))
        p.addLine(to: CGPoint(x: rect.maxX, y: rect.maxY))
        p.addLine(to: CGPoint(x: rect.maxX - len, y: rect.maxY))
        p.move(to: CGPoint(x: rect.minX + len, y: rect.maxY))
        p.addLine(to: CGPoint(x: rect.minX, y: rect.maxY))
        p.addLine(to: CGPoint(x: rect.minX, y: rect.maxY - len))
        return p
    }
}
