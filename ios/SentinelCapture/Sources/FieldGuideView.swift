import SwiftUI

/// Built-in Gruvbox Dark Field Guide — scannable, checkable, zero-fluff reference
/// accessible in 1 tap from Indoor, Outdoor, RoomPlan, and Sessions without interrupting an active scan.
public struct FieldGuideView: View {
    @Environment(\.dismiss) private var dismiss
    @State private var selectedSection: GuideSection = .quickStart
    @AppStorage("sentinelGuideCompletedIds") private var completedIdsRaw: String = ""

    public init() {}

    private var completedIds: Set<String> {
        Set(completedIdsRaw.split(separator: ",").map(String.init))
    }

    private func toggleCheck(_ id: String) {
        var set = completedIds
        if set.contains(id) {
            set.remove(id)
        } else {
            set.insert(id)
        }
        completedIdsRaw = set.sorted().joined(separator: ",")
    }

    public var body: some View {
        NavigationStack {
            VStack(spacing: 12) {
                // Horizontal Gruvbox section tabs
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(GuideSection.allCases) { sec in
                            let selected = (selectedSection == sec)
                            Button {
                                withAnimation(.easeInOut(duration: 0.18)) {
                                    selectedSection = sec
                                }
                            } label: {
                                Label(sec.title, systemImage: sec.icon)
                                    .font(.caption.bold())
                                    .padding(.horizontal, 12)
                                    .padding(.vertical, 8)
                                    .background(
                                        selected ? sec.accent : SentinelTheme.bgElevated,
                                        in: Capsule()
                                    )
                                    .overlay(
                                        Capsule().stroke(
                                            selected ? sec.accent : SentinelTheme.borderSubtle,
                                            lineWidth: 1
                                        )
                                    )
                                    .foregroundStyle(selected ? SentinelTheme.bgPrimary : SentinelTheme.fgPrimary)
                            }
                        }
                    }
                    .padding(.horizontal, 16)
                }
                .padding(.top, 6)

                ScrollView {
                    VStack(alignment: .leading, spacing: 14) {
                        switch selectedSection {
                        case .quickStart:
                            quickStartContent
                        case .indoor:
                            indoorGuideContent
                        case .outdoor:
                            outdoorGuideContent
                        case .hudLegend:
                            hudLegendContent
                        case .exportChecklist:
                            exportChecklistContent
                        }
                    }
                    .padding(.horizontal, 16)
                    .padding(.bottom, 32)
                }
            }
            .background(SentinelTheme.bgPrimary.ignoresSafeArea())
            .navigationTitle("Sentinel Field Guide")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Done") { dismiss() }
                        .foregroundStyle(SentinelTheme.orange)
                }
            }
        }
    }

    // MARK: - 1. 60-Second Cheat Sheet

    private var quickStartContent: some View {
        VStack(alignment: .leading, spacing: 14) {
            calloutCard(
                title: "The Dead-Simple Goal",
                icon: "bolt.circle.fill",
                color: SentinelTheme.orange,
                body: "Walk each room (and the outside of your house) once slowly so Sentinel gets raw 4K photos + exact 3D camera positions + LiDAR depth + GPS tracks. Hand those .scpkg.zip files + your blueprint PDFs to Sentinel on your Mac."
            )

            guideCard(title: "4-Step Loop (Per Room)", icon: "camera.viewfinder", accent: SentinelTheme.orange) {
                stepRow(1, "Pick the room", "Tap the top `FL01 / room` pill → set floor & room slug → Start New Session.")
                stepRow(2, "Tap Auto-Walk", "Hit the orange walking-person button. Wait for VIO: NORMAL (green).")
                stepRow(3, "Walk one slow loop", "Start ~5 ft outside the doorway, walk slowly around the walls, end back at the doorway (~45 sec). Photos & AprilTags capture automatically.")
                stepRow(4, "Tap Finish", "Hit the green checkmark → saved as a verified .scpkg bundle in Sessions.")
            }

            guideCard(title: "Which Tab Do I Use?", icon: "square.grid.2x2.fill", accent: SentinelTheme.aqua) {
                modeExplainer("Indoor", color: SentinelTheme.orange, desc: "Primary room scanner. Saves 4K photos, 6-DoF poses, LiDAR depth, 3D mesh OBJ, AprilTags, and ARWorldMap.")
                modeExplainer("Outdoor", color: SentinelTheme.green, desc: "House exterior & yard walks. True North + GPS breadcrumb GeoJSON track + 1-tap property pins.")
                modeExplainer("RoomPlan", color: SentinelTheme.purple, desc: "Optional fast 30-sec pass for Apple's clean parametric walls/doors/windows (.usdz). Great for standard rooms; skip in attics/crawlspaces.")
                modeExplainer("Sessions", color: SentinelTheme.aqua, desc: "Browse saved scans, verify SHA-256, AirDrop .scpkg.zip to your Mac, or load an ARWorldMap to relocalize later.")
            }

            guideCard(title: "Before You Start (2-Min House Prep)", icon: "checklist", accent: SentinelTheme.yellow) {
                checkRow("prep_doors", "Open interior doors ~90°", "Never closed, never flat against walls — open doorways glue rooms together.")
                checkRow("prep_lights", "Turn ON all room lights", "Even lighting keeps ARKit visual tracking rock-solid.")
                checkRow("prep_mirrors", "Tape an 'X' on big mirrors", "Stops LiDAR from hallucinating a fake room behind the glass.")
                checkRow("prep_blueprints", "Drop blueprint PDFs on Mac", "Put PDFs in raw-assets/blueprints/ — eliminates tedious room-by-room measuring.")
            }
        }
    }

    // MARK: - 2. Indoor Rooms, Hallways & Stairs

    private var indoorGuideContent: some View {
        VStack(alignment: .leading, spacing: 14) {
            calloutCard(
                title: "Golden Rule: 1 Room = 1 Scan (Under 2–3 Min)",
                icon: "exclamationmark.triangle.fill",
                color: SentinelTheme.yellow,
                body: "Do NOT try to scan an entire floor in one giant take — SLAM drift will cause double walls. Scan each room separately, and use the Hallway + Stairwell bridges to stitch everything tight."
            )

            guideCard(title: "Perfect Room Technique", icon: "figure.walk", accent: SentinelTheme.orange) {
                stepRow(1, "Start Outside the Doorway", "Stand ~1.5 m (5 ft) in the hallway looking in. Sweep the doorway frame + 1.5 m of hallway wall first.")
                stepRow(2, "Move Slowly (~1 ft/sec)", "Keep elbows tucked. Stay 1–2.5 m (3–8 ft) from walls. Slowly sweep floor → mid-wall → ceiling as you sidestep.")
                stepRow(3, "Pause at Key Spots", "Hold steady 1 sec at room corners, doorways, windows, outlets, and wall-to-floor intersections.")
                stepRow(4, "Close the Loop", "Walk all the way back to the starting doorway and re-scan the threshold before tapping Finish.")
            }

            guideCard(title: "Special Spaces (High Value!)", icon: "wrench.and.screwdriver.fill", accent: SentinelTheme.aqua) {
                bulletRow("Hallways (Floor Spine)", "Walk down one side, back the other, peeking ~1 m into EVERY open doorway along the hall.")
                bulletRow("Stairwells (fl01-fl02)", "Start 2 m on lower landing → walk slowly UP aiming 30°–45° down at treads & side walls (never stare at a blank white wall!) → finish 2 m on upper landing.")
                bulletRow("Mechanical / Electrical", "Tap manual Shutter close-up on the open electrical panel directory, main water shutoff, manifold, HVAC nameplate, and network rack. Drop a quick Note if helpful.")
                bulletRow("Blank White Walls", "If tracking says LOW-FEAT, stick 2 pieces of blue painter's tape at eye level so ARKit has something crisp to lock onto.")
            }

            guideCard(title: "Using Your Printed AprilTags (00–09)", icon: "qrcode", accent: SentinelTheme.green) {
                bulletRow("Where to tape them", "Optional if you have blueprints — HUGE bonus for tricky/mechanical rooms or multi-room doorway bridges. Tape 3–4 cards flat on DIFFERENT walls (not all on one wall) at ~1–1.6 m height.")
                bulletRow("Hands-free anchoring", "During Auto-Walk, hold the tag squarely in view for ~1 sec from 1–2 m away — it auto-anchors `cp_tag_XX` (0.150 m). Or tap Tags → tap the tag ID manually.")
            }
        }
    }

    // MARK: - 3. Outdoor Exterior & Property Walk

    private var outdoorGuideContent: some View {
        VStack(alignment: .leading, spacing: 14) {
            calloutCard(
                title: "Best Outdoor Conditions",
                icon: "cloud.sun.fill",
                color: SentinelTheme.green,
                body: "Overcast daylight (or even morning/late-afternoon shade) gives clean, shadowless 3D photogrammetry. Avoid harsh midday sun or strong wind blowing trees."
            )

            guideCard(title: "House Exterior (`House` Pill — ext)", icon: "house.fill", accent: SentinelTheme.green) {
                stepRow(1, "Wait for GPS Lock", "Stand in the open for ~5–10 sec until the top GPS pill turns green (±3–8m) and HDG shows True North.")
                stepRow(2, "Loop 1 — Wide Orbit (8–10 m back)", "Tap Auto-Walk (1.2m / 15°). Walk slowly all the way around the house framing foundation to roof ridge. Fan slowly around all four 90° corners!")
                stepRow(3, "Loop 2 — Close Detail (3–5 m back)", "Walk closer angled slightly up for siding, windows, eaves, decks, electric meter, HVAC condenser, and spigots.")
                stepRow(4, "Tap `Door Bridge`!", "Stand outside 1–2 open exterior doors (front, back, or garage) looking straight inside and tap Door Bridge — this locks the exterior onto your interior model.")
            }

            guideCard(title: "Whole Property Walk (`Property` Pill — site)", icon: "map.fill", accent: SentinelTheme.aqua) {
                stepRow(1, "Switch Pill to Property", "Uses 2.5m / 28° auto-spacing so a big yard walk stays lean and fast while recording a continuous 1 Hz GeoJSON GPS track.")
                stepRow(2, "Walk Boundaries & Features", "Walk your driveway, fence/lot perimeter, outbuildings, drainage swales, and slopes.")
                stepRow(3, "Tap `Pin Feature`", "1-tap photo + GPS lock whenever you pass a Property Corner, Well Head, Septic Cleanout, Electric Meter, Shed, or Culvert.")
                stepRow(4, "Tap Finish", "Saves geotagged 4K photos + `outdoor/gps_track.geojson` ready for Sentinel's Property Map.")
            }
        }
    }

    // MARK: - 4. HUD Pill & Color Legend

    private var hudLegendContent: some View {
        VStack(alignment: .leading, spacing: 14) {
            guideCard(title: "Top Status Pills", icon: "gauge.with.dots.needle.67percent", accent: SentinelTheme.orange) {
                legendRow("VIO: NORMAL", SentinelTheme.green, "6-DoF tracking is locked and sharp. Safe to capture.")
                legendRow("VIO: INIT / MOTION", SentinelTheme.yellow, "Hold steady or slow down until it turns green.")
                legendRow("MAP: MAPPED", SentinelTheme.green, "ARWorldMap has enough features to save & relocalize later.")
                legendRow("LOC: LOCKED", SentinelTheme.green, "Successfully relocalized into a previously saved room map.")
                legendRow("GPS: ±4m", SentinelTheme.green, "Strong outdoor GPS fix (green ≤8m, yellow 8–20m, red waiting).")
                legendRow("HDG: NE 042°", SentinelTheme.aqua, "True North compass heading (aligns outdoor walks automatically).")
                legendRow("TEMP: WARM", SentinelTheme.red, "iPhone is warming up — take a 2-min break between rooms so 4K stays crisp.")
            }

            guideCard(title: "3D Dots in Camera View", icon: "circle.hexagongrid.fill", accent: SentinelTheme.aqua) {
                legendRow("Aqua Sphere", SentinelTheme.aqua, "Anchored AprilTag 36h11 control point (`cp_tag_XX`).")
                legendRow("Yellow Sphere", SentinelTheme.yellow, "Anchored architectural corner / permanent landmark.")
                legendRow("Purple Sphere", SentinelTheme.purple, "3D equipment / infrastructure Note pin.")
                legendRow("Green Line & Dots", SentinelTheme.green, "2-tap ARKit raycast Ruler measurement.")
            }
        }
    }

    // MARK: - 5. Whole-House Scan Checklist & Export

    private var exportChecklistContent: some View {
        VStack(alignment: .leading, spacing: 14) {
            guideCard(title: "Whole-House Capture Order", icon: "list.bullet.clipboard.fill", accent: SentinelTheme.green) {
                checkRow("house_pilot", "1. Pilot Room Test", "1 room (Indoor Auto-Walk) → AirDrop to Mac to verify everything looks clean.")
                checkRow("house_fl01_spine", "2. Main Floor Hallway Spine", "Walk main hallway peeking into every open doorway.")
                checkRow("house_fl01_rooms", "3. Main Floor Rooms", "Kitchen, living, office, baths — 1 scan per room.")
                checkRow("house_stairs", "4. Stairwell Bridge(s)", "Dedicated `fl00-fl01` and `fl01-fl02` vertical bridge scans.")
                checkRow("house_other_floors", "5. Basement / Upper Floors / Garage", "Mechanical room, electrical panel, water main, upper bedrooms.")
                checkRow("house_ext", "6. House Exterior (`Outdoor → House`)", "Wide + close orbits + Door Bridge shot.")
                checkRow("house_site", "7. Property Walk (`Outdoor → Property`)", "Driveway, perimeter, well/septic, outbuildings, pins.")
            }

            guideCard(title: "Getting Files to Your Mac", icon: "square.and.arrow.up.fill", accent: SentinelTheme.aqua) {
                stepRow(1, "Fastest: AirDrop", "Open Sessions → tap a package → tap AirDrop / Files → send `.scpkg.zip` to your Mac.")
                stepRow(2, "Bulk Transfer: USB-C", "Plug iPhone into Mac → Finder → iPhone → Files → Sentinel Capture → drag all `.scpkg` folders straight into `raw-assets/` on your Mac.")
                stepRow(3, "On-Device Files App", "Open the iOS Files app → On My iPhone → Sentinel Capture to see every raw `.scpkg` folder directly.")
            }

            Button(role: .destructive) {
                completedIdsRaw = ""
            } label: {
                Label("Reset Checklist Progress", systemImage: "arrow.counterclockwise")
                    .font(.caption.bold())
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 10)
                    .background(SentinelTheme.bgElevated, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).stroke(SentinelTheme.red.opacity(0.45), lineWidth: 1))
                    .foregroundStyle(SentinelTheme.red)
            }
        }
    }

    // MARK: - Reusable Gruvbox Components

    private func calloutCard(title: String, icon: String, color: Color, body: String) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Label(title, systemImage: icon)
                .font(.subheadline.bold())
                .foregroundStyle(color)
            Text(body)
                .font(.caption)
                .foregroundStyle(SentinelTheme.fgPrimary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .sentinelCard(highlight: color)
    }

    private func guideCard<Content: View>(
        title: String,
        icon: String,
        accent: Color,
        @ViewBuilder content: () -> Content
    ) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Label(title, systemImage: icon)
                .font(.subheadline.bold())
                .foregroundStyle(accent)
            content()
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .sentinelCard()
    }

    private func stepRow(_ num: Int, _ title: String, _ detail: String) -> some View {
        HStack(alignment: .top, spacing: 10) {
            Text("\(num)")
                .font(.caption.bold().monospacedDigit())
                .frame(width: 22, height: 22)
                .background(SentinelTheme.orange.opacity(0.22), in: Circle())
                .foregroundStyle(SentinelTheme.orange)
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.caption.bold())
                    .foregroundStyle(SentinelTheme.fgPrimary)
                Text(detail)
                    .font(.caption2)
                    .foregroundStyle(SentinelTheme.fgMuted)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private func modeExplainer(_ name: String, color: Color, desc: String) -> some View {
        HStack(alignment: .top, spacing: 10) {
            Text(name.uppercased())
                .font(.system(size: 10, weight: .bold, design: .monospaced))
                .frame(width: 72)
                .padding(.vertical, 4)
                .background(color.opacity(0.2), in: Capsule())
                .foregroundStyle(color)
            Text(desc)
                .font(.caption2)
                .foregroundStyle(SentinelTheme.fgPrimary)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private func bulletRow(_ title: String, _ detail: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text("• \(title)")
                .font(.caption.bold())
                .foregroundStyle(SentinelTheme.fgPrimary)
            Text(detail)
                .font(.caption2)
                .foregroundStyle(SentinelTheme.fgMuted)
                .padding(.leading, 10)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private func legendRow(_ pill: String, _ color: Color, _ desc: String) -> some View {
        HStack(alignment: .top, spacing: 10) {
            Text(pill)
                .font(.system(size: 10, weight: .bold, design: .monospaced))
                .padding(.horizontal, 8)
                .padding(.vertical, 4)
                .background(color.opacity(0.18), in: Capsule())
                .foregroundStyle(color)
            Text(desc)
                .font(.caption2)
                .foregroundStyle(SentinelTheme.fgPrimary)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
    }

    private func checkRow(_ id: String, _ title: String, _ subtitle: String) -> some View {
        let checked = completedIds.contains(id)
        return Button {
            toggleCheck(id)
        } label: {
            HStack(alignment: .top, spacing: 10) {
                Image(systemName: checked ? "checkmark.circle.fill" : "circle")
                    .font(.body)
                    .foregroundStyle(checked ? SentinelTheme.green : SentinelTheme.fgMuted)
                    .padding(.top, 1)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(.caption.bold())
                        .strikethrough(checked)
                        .foregroundStyle(checked ? SentinelTheme.fgMuted : SentinelTheme.fgPrimary)
                    Text(subtitle)
                        .font(.caption2)
                        .foregroundStyle(SentinelTheme.fgMuted)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
            }
            .padding(8)
            .background(
                checked ? SentinelTheme.green.opacity(0.08) : SentinelTheme.bgSurface.opacity(0.45),
                in: RoundedRectangle(cornerRadius: 10, style: .continuous)
            )
        }
        .buttonStyle(.plain)
    }
}

private enum GuideSection: String, CaseIterable, Identifiable {
    case quickStart
    case indoor
    case outdoor
    case hudLegend
    case exportChecklist

    var id: String { rawValue }

    var title: String {
        switch self {
        case .quickStart: return "Quick Start"
        case .indoor: return "Indoor"
        case .outdoor: return "Outdoor"
        case .hudLegend: return "HUD Legend"
        case .exportChecklist: return "House Checklist"
        }
    }

    var icon: String {
        switch self {
        case .quickStart: return "bolt.fill"
        case .indoor: return "camera.viewfinder"
        case .outdoor: return "sun.horizon.fill"
        case .hudLegend: return "info.circle.fill"
        case .exportChecklist: return "checklist"
        }
    }

    @MainActor
    var accent: Color {
        switch self {
        case .quickStart: return SentinelTheme.orange
        case .indoor: return SentinelTheme.yellow
        case .outdoor: return SentinelTheme.green
        case .hudLegend: return SentinelTheme.aqua
        case .exportChecklist: return SentinelTheme.purple
        }
    }
}
