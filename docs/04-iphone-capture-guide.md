# 04 — Field Capture Guide: iPhone 18 Pro

This is a step-by-step Standard Operating Procedure (SOP) for capturing your house and property systematically using an **iPhone 18 Pro**, a **laser distance meter** (recommended) or 25 ft steel tape measure, and zero mandatory cloud services.

Following this guide ensures every room, stairwell, exterior elevation, and utility space can be aligned cleanly into a single dimensionally verified model without discovering missing bridges or unrecoverable drift later.

---

## 1. Recommended Apps & Export Settings

### Preferred Option (Maximum Sensor Preservation): **Sentinel Capture** (Custom Native iOS App)
Once built and deployed to your iPhone 18 Pro (see [12-sentinel-capture-ios.md](12-sentinel-capture-ios.md) and [ios/SentinelCapture/](../ios/SentinelCapture/README.md)), **Sentinel Capture** is the primary field capture tool because it preserves **all raw sensor streams simultaneously** in open `.scpkg` bundles transferred over your local LAN:
- Synchronized 4K/high-res RGB frames + exact same-timestamp 6-DoF `ARFrame.camera.transform` + dynamic `camera.intrinsics` ($K$)
- Raw LiDAR `sceneDepth` Float32 depth maps + `confidenceMap`
- `ARWorldMap` persistence + named architectural landmark `ARAnchor`s for cross-session relocalization
- Dedicated `RoomPlan` structure mode + CoreLocation GPS/heading priors + in-session measurements & equipment annotations.

### Off-the-Shelf Local-First Apps (Immediate Fallback / Complementary Mesh Capture)
Install these two local-first apps (zero subscription required for core local exports):

### App A: **3D Scanner App** (by Laan Labs)
- **Use for:** RoomPlan parametric rough-ins AND raw LiDAR point clouds (`.las` / `.ply`).
- **Settings:**
  - Mode 1 (Parametric): **RoomPlan** → Export **USDZ** (keep parametric entities intact).
  - Mode 2 (Dense Reference): **LiDAR Advanced** → Resolution: **10–15 mm** (5 mm only for tight utility closets/mechanical rooms), Range: **Max (5 m+)**, Confidence: **High**, Masking: **Off** (keep structure).
  - Export Formats (save BOTH for every scan):
    - Point Cloud: **LAS** (uncompressed, High Density, RGB included) — *primary engineering source*
    - Mesh: **OBJ** (High-res texture) or **GLB** — *quick visual inspection*

### App B: **Scaniverse** (by Niantic)
- **Use for:** Fast, clean, textured on-device LiDAR meshes (especially complex rooms, basements, garages, and standalone equipment).
- **Settings:**
  - Mode: **Mesh** (not Splats for structural measurement; optionally capture Gaussian Splat in addition for visual reference only).
  - Processing: **Detail** (on-device).
  - Range: **5.0 m** (or max LiDAR range for large vaulted rooms).
  - Export Formats: **OBJ** (textured) + **LAS / PLY** (point cloud).

### Native iPhone Camera (Exterior & Detail Photogrammetry + Documentation)
- **Use for:** Exterior elevations, roofline, decks, yard grading, electrical panels, plumbing manifolds, equipment nameplates, and framing/utility close-ups.
- **Settings:**
  - Lens: Lock to the **1× Main Wide (24 mm equivalent)** camera for photogrammetry. **NEVER** use Macro auto-switching, Digital Zoom, Live Photos, or Ultra-Wide (0.5×) in the same photogrammetry set unless separated into a distinct calibration group (heavy barrel distortion degrades SfM accuracy).
  - Format: **HEIC (Most Compatible / High Quality)** for bulk photogrammetry (or **ProRAW / DNG** for dark mechanical rooms / panel labels).
  - Exposure/Focus: Tap-and-hold **AE/AF Lock** on a mid-tone surface per facade so adjacent photos have consistent exposure.
  - Location Metadata: Keep **GPS / Compass Heading ON** for exterior photos (helps orient north and cluster shots automatically).

---

## 2. Pre-Capture Preparation (Do Once Per Floor)

1. **Clear & Open Sightlines:**
   - Open all interior doors to **~90°** (never flat against a wall where the door leaf merges into the drywall, and never closed—open doorways are the geometric bridges that lock rooms together!).
   - Open curtains/blinds enough to reveal window jambs and sills (or close matte blinds if bright sunlight causes heavy window blowout—see Section 6).
   - Pull chairs/clutter at least 30 cm away from wall corners where practical; **room corners and wall-to-floor intersections are gold**.
2. **Lighting:**
   - Turn ON all overhead and ambient room lights uniformly.
   - Avoid harsh direct sunbeams streaming across one wall (causes sharp contrast that confuses ARKit visual odometry). Overcast daylight + interior lights ON is ideal.
3. **Physical Reference Measurements (The "Anchor Sheet"):**
   - Before or immediately after scanning each room, measure and log into your room sheet (or `inventory/source_material_inventory.template.csv`):
     - **Length (wall-to-wall, unobstructed at ~1.2 m height)** — 1 reading
     - **Width (wall-to-wall, perpendicular)** — 1 reading
     - **Ceiling Height (finished floor to finished ceiling)** — 1 reading (2 if vaulted/sloped)
     - **One Interior Doorway Opening** (jamb-to-jamb width + floor-to-head height + wall thickness through the jamb!)
     - **Floor-to-Floor Height** at each staircase (measure vertical rise from lower FFL to upper FFL — critical for multi-floor alignment!).
   - *Tip:* Measure wall thickness at doorways/windows wherever exposed; this removes the #1 ambiguity when aligning adjacent rooms!

---

## 3. Room-by-Room Interior Scanning Procedure

**Golden Rule:** Keep individual LiDAR scans **under 2–3 minutes and under ~35 m² (375 sq ft)**. Splitting a floor into overlapping room scans eliminates cumulative SLAM drift ("double walls").

### Step-by-Step Room Scan Pattern
1. **Start at the Primary Doorway:**
   - Stand ~1.5 m **outside** the room in the adjoining hallway/room, facing into the room.
   - Begin recording while slowly sweeping the doorway jamb, threshold, and ~1.5 m of hallway wall on both sides. *(This creates the mandatory registration overlap bridge!)*
2. **Walk the Perimeter (Slow, Smooth, Loop-Closing):**
   - Move at **~0.3 m/s (1 ft/sec)**—half normal walking speed. Keep elbows tucked against ribs to damp hand jitter.
   - Keep the iPhone **1.0 m – 2.5 m** from the wall surface (the LiDAR accuracy sweet spot; closer than 0.5 m loses context, farther than 4.5 m increases noise).
   - Scan in a slow vertical sine wave: sweep from **floor baseboard → mid-wall → ceiling crown** as you sidestep along the perimeter.
   - Pause briefly (1–2 sec) at every **corner**, **door jamb**, **window sill**, **outlet/switch bank**, and **HVAC register**.
3. **Close the Loop:**
   - Walk all the way around the room and **return to your exact starting doorway**, re-scanning the doorway frame and threshold from inside before stopping. Loop closure lets ARKit reconcile trajectory drift mathematically.
4. **Capture Strategy by Room Type:**
   - **Standard Bedrooms / Office / Living Rooms:** 1 RoomPlan USDZ + 1 Raw LiDAR LAS/OBJ scan.
   - **Hallways (Long Corridors > 5 m):** Walk slowly down one side, loop back along the opposite side, peeking ~1 m into EVERY open doorway along the hall. Treat the hallway as the **master spine** for that floor!
   - **Kitchen / Bathrooms:** Pay special attention to toe-kicks, countertop edges, sink plumbing (open under-sink cabinet doors for a quick detail sweep if possible), and shower curb heights.
   - **Utility / Mechanical / Basement / Electrical Rooms:** Scan at **higher resolution (5–10 mm)**, take dedicated close-up still photos of the open electrical panel (deadfront on, circuit directory readable), water main shutoff, manifold, HVAC air handler nameplate, and network rack/patch panel.

---

## 4. Multi-Floor Capture & Vertical Alignment

Apple RoomPlan and iPhone LiDAR cannot reliably scan an entire multi-story house in one continuous take without severe drift. Instead, use the **Floor Spine + Stairwell Bridge** method:

1. **Scan Each Floor Independently** as a set of room scans overlapping that floor's hallway spine.
2. **Create Dedicated "Stairwell Bridge" Scans:**
   - Start on the **lower floor landing** (capturing 2 m of the lower hallway walls + doorway frames).
   - Walk slowly **up the entire staircase**, keeping walls, risers, treads, and handrail continuously in view (aim slightly downward at 30°–45° so treads and side walls stay tracked—never stare blankly at a flat white wall!).
   - Continue **2 m onto the upper floor landing**, capturing adjacent upper hallway walls and doorway frames.
   - *Bonus:* If a vertical exterior feature (e.g., an exterior corner window stack or chimney chase) is visible from multiple floors, note its horizontal offset for cross-checking.
3. **Record the Vertical Control Measurement:**
   - Measure **Lower FFL → Lower Ceiling**, **Stair total rise** (count risers × single riser height, or drop laser meter from upper landing handrail/nosings to lower FFL), and **Upper FFL → Upper Ceiling**.
   - This locks floor-to-floor elevation to **±3 mm** regardless of IMU pitch drift.

---

## 5. Exterior & Property Photography (Photogrammetry SOP)

**Why Photogrammetry Instead of LiDAR Outdoors?** Direct sunlight swamps iPhone's near-IR LiDAR projector, and roofs/second stories exceed LiDAR's effective range. Photogrammetry produces vastly cleaner exterior geometry and textures.

### Lighting & Weather Conditions
- **Best:** **Bright overcast day** (soft, even, shadowless illumination—no harsh moving shadows across siding or roof).
- **Acceptable:** Early morning or late afternoon with even shade; complete one full circuit within 20 minutes so shadows do not move.
- **Avoid:** Midday direct sun (harsh shadows), wet/shiny siding right after rain, windy days (swaying trees break SfM tie points), snow cover (hides grading/foundation).
- **Seasonal Note (Pennsylvania):** **Late autumn (leaf-off, pre-snow) or early spring** is ideal for capturing terrain grading, foundation walls, roofline, and lot boundaries unobscured by foliage.

### Overlap & Shooting Pattern (3-Ring Rule)
Maintain **75–80% horizontal overlap** and **65–70% vertical overlap** between consecutive photos. Every architectural feature should appear in at least **4–6 photos** from different angles.

1. **Ring 1 — Wide Orbit (8–12 m from house):**
   - Walk the entire perimeter taking a photo every **1.5–2.0 m** (approx. 10°–15° angular step around corners).
   - Frame the full height from **ground/foundation to roof ridge** with ~10% sky margin.
   - **Never skip corners!** Take 3–5 transitional shots fanning smoothly around every 90° exterior corner (front → 30° → 45° → 60° → side). Corners are where photogrammetry alignment breaks if you jump straight from facade to facade.
2. **Ring 2 — Mid-Range Elevation & High-Angle Pass (4–6 m from house):**
   - Walk closer around the perimeter, angling slightly upward (~20°–30°) to capture eaves, soffits, windows, trim, exterior outlets, hose bibbs, meter/service mast, HVAC condenser, and exterior cameras.
   - If you have an extendable painter's pole + Bluetooth shutter (or safe 2nd-story window vantage), capture a high-angle ring to capture porch roofs and low-slope areas.
3. **Ring 3 — Detail & Transition Ties:**
   - Close-up overlapping strips of: exterior electrical meter/disconnect, generator inlet/transfer equipment, HVAC condenser pad, exterior spigots, decks/stairs, and **open exterior doorways** (standing outside looking through an open front/back/garage door into the foyer/garage—this locks the exterior photogrammetry model directly to the interior LiDAR coordinate frame!).
4. **Exterior Scale Control:**
   - Measure and record **at least 3 long, unambiguous exterior spans** (e.g., total front foundation length, side foundation length, garage door opening width) with a laser distance meter or 100 ft fiberglass tape.

---

## 6. Handling Difficult Surfaces & Edge Cases

| Hazard | What Goes Wrong | Field Mitigation |
| :--- | :--- | :--- |
| **Mirrors** | LiDAR bounces into a "phantom room" behind the wall | Hang a towel, bedsheet, or place 3–4 painter's tape `X` marks across the mirror before scanning. |
| **Large Windows / Glass Doors** | IR passes straight through (holes) or reflects ghost geometry | Close matte curtains/blinds if you only need wall plane, OR leave open and place **blue painter's tape strips** on the glass corners + scan the window jamb/sill slowly from an angle. |
| **Glossy Stainless Appliances / TVs / Dark Polished Granite** | IR absorption or specular reflection causes missing chunks | Scan from multiple oblique angles (30°–45°); capture still photos for dimensions; never rely on LiDAR alone for black glass/granite. |
| **Blank White Walls / Long Uniform Hallways** | Visual odometry loses feature tracking and drifts | Temporarily stick 2–3 small pieces of blue painter's tape or sticky notes at eye level along featureless stretches to give ARKit rock-solid visual anchors. |
| **Occluded Spaces (Behind Sofas, Beds, Cabinets)** | Gaps in floor/wall boundary | Ensure at least both room corners and an unobstructed baseboard stretch on each wall are scanned so the wall plane can be mathematically extrapolated cleanly. |
| **Attic / Crawlspace / Exposed Framing** | Cluttered rafters/insulation confuse RoomPlan | Do **NOT** use RoomPlan here. Use **Scaniverse / 3D Scanner App raw LiDAR** + wide overlapping still photos with a bright LED work light held off-axis. |

---

## 7. Naming Conventions & File Formats

Follow the deterministic naming convention defined in [inventory/naming_conventions.md](../inventory/naming_conventions.md):

```text
<YYYYMMDD>_<floor>_<space>_<modality>_<seq>.<ext>

Examples:
  20261210_fl01_kitchen_roomplan_01.usdz
  20261210_fl01_kitchen_lidar_01.las
  20261210_fl01_kitchen_lidar_01.obj
  20261210_fl01-fl02_stair-main_lidar_01.las
  20261212_ext_north-facade_photo_001.heic
  20261212_fl00_elec-panel-main_doc_01.heic
```

**Approved Raw Export Formats:**
- Parametric room scan: `.usdz`
- Point cloud: `.las` (preferred) or `.ply` (binary)
- Reference textured mesh: `.obj` (with `.mtl` + `.jpg`/`.png`) or `.glb`
- Photogrammetry & doc stills: `.heic` / `.dng` / `.jpg` (never screenshots; keep original EXIF!)

---

## 8. On-Site Quality Verification Checklist (Before Leaving Any Room/Zone)

Before packing up or moving furniture back, verify **every** item directly on the iPhone screen:

- [ ] **No Double Walls:** Orbit the preview mesh/point cloud top-down. Every exterior and interior wall appears as a single crisp line—not split or fanned apart.
- [ ] **Square Corners:** 90° room corners look genuinely orthogonal (not bowed or skewed >2°).
- [ ] **Complete Doorway Overlap:** At least 1.0–1.5 m of the adjoining hallway/room is cleanly visible through the doorway.
- [ ] **No Giant Holes on Primary Walls:** All four walls, floor plane, ceiling plane, door frames, and window openings have solid coverage.
- [ ] **Spot-Check Measurement:** Use the app's ruler tool on one known wall and verify it is within **±3 cm (±1.2 in)** of your laser/tape reading. If off by >4 cm, delete and re-scan slower.
- [ ] **Reference Measurements Logged:** Length, width, ceiling height, and doorway wall thickness recorded in the inventory sheet.
- [ ] **Utility / Detail Photos Sharp:** Zoom to 100% on electrical panel directories, equipment model/serial plates, and valve tags to verify text is crystal-clear.
- [ ] **Local Export Confirmed:** Export files immediately to iPhone Files app (or AirDrop/USB-C directly to workstation/NAS staging folder) and verify non-zero file sizes before clearing app cache.
