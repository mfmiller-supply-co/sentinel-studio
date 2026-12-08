# 10 — Prioritized Physical Collection Checklist

Use this actionable checklist to gather physical source material in the highest-leverage order. You do **not** need everything before we start—completing **Priority 1** unlocks Phase 1 immediately!

---

## Priority 1 — Immediate Foundation (Unlocks Phase 1 Pilot & Global Datum)
*Collect these first; they establish ground truth and let us validate the entire pipeline on one pilot room.*

- [ ] **Architectural Floor Plans & Elevations:** Digital PDFs/DWGs if available, or flat well-lit photos/300 DPI scans of paper blueprints (every floor + exterior elevations + foundation plan).
- [ ] **Basic House Overview Notes:** Number of stories (basement/crawlspace/main/upper/attic), approximate year built, any post-construction renovations that deviate from original plans, and any outbuildings.
- [ ] **Pilot Room Package (Pick 1 Room — e.g., Mechanical Room or Kitchen + Adjacent Hallway):**
  - [ ] *(Preferred once Xcode prototype is deployed)* **Sentinel Capture `.scpkg`** session capturing pose-synced 4K photos + `sceneDepth` + `ARWorldMap` + 3+ named landmark anchors.
  - [ ] iPhone 18 Pro **RoomPlan** scan (`.usdz` via Sentinel Capture RoomPlan mode or 3D Scanner App).
  - [ ] iPhone 18 Pro **Raw LiDAR** scan (`.las` + `.obj` via 3D Scanner App or Scaniverse).
  - [ ] **4 Manual Laser/Tape Reference Measurements** for the pilot room: Length, Width, Ceiling Height, and Doorway Jamb Wall Thickness.
  - [ ] *(Optional, highly recommended)* Print 6–10 **AprilTag `36h11` (150 mm)** fiducial cards to tape temporarily at doorway jambs/stair landings for automated ±3 mm cross-session alignment.
- [ ] **Sample Historical Framing Photos (5–10 original unmodified files with intact EXIF!):** Export originals directly (never WhatsApp/iMessage screenshots that strip EXIF) so we can verify the historical EXIF + PnP localization pipeline early.
- [ ] **Confirm Decisions (`DEC-DT-01`–`08`):** Workstation GPU/OS, macOS/Xcode availability for Sentinel Capture iOS, NAS share path, AprilTag preference, and Sentinel core repository location.

---

## Priority 2 — Whole-House Interior Shell (Unlocks ML0 → ML1)
*Capture floor-by-floor following [04-iphone-capture-guide.md](04-iphone-capture-guide.md).*

- [ ] **Hallway Spine Scans** (1 per floor, peeking 1.5 m into every open doorway).
- [ ] **Room-by-Room Scans** (RoomPlan USDZ + Raw LiDAR LAS/OBJ for every room, closet, garage, basement, attic).
- [ ] **Stairwell Vertical Bridge Scans** (1 continuous scan per staircase overlapping 2 m onto both landings).
- [ ] **Room Reference Measurement Sheet:** Length, width, ceiling height, and doorway wall thickness for each room, PLUS **floor-to-floor vertical rise** at each staircase.
- [ ] **Exterior Perimeter Control Spans:** At least 3 unobstructed exterior foundation wall lengths (front, left/right side, garage door width) measured by laser/tape to verify multi-room wall closure.

---

## Priority 3 — Core Infrastructure & Emergency Systems (Unlocks ML2)
*Highest day-to-day operational value in Sentinel.*

### Electrical
- [ ] Clear, sharp photos of **Main Electrical Panel** (door open, deadfront ON — do not remove cover unless qualified & safe) showing all breakers and the circuit directory.
- [ ] Photos of any **Subpanels**, **Generator Inlet**, **Transfer Switch / Interlock**, and exterior **Utility Meter / Main Disconnect**.
- [ ] Circuit-to-room / outlet / critical-load mapping notes (note which circuits are backed up by generator/UPS/battery).

### Networking & Security
- [ ] Photos of **Network Rack / Patch Panel / Switches / Router / ONT** with port labels legible.
- [ ] Table or notes mapping **Patch Panel Port ↔ Cable Label ↔ Room / Wall Jack / PoE Device**.
- [ ] List/locations of **UniFi Protect Cameras**, Wi-Fi APs, and door/motion sensors (note approximate mounting height and aim direction).

### Plumbing
- [ ] Clear photos + exact room/wall location of the **Main Water Shutoff Valve** and any **branch/exterior hose-bibb shutoffs**.
- [ ] Photos of **Water Heater**, **Well Pressure Tank / Filter / Softener**, and **Plumbing Manifold** (capture model/serial nameplates).
- [ ] **Septic System & Well Documentation:** Permit drawings, septic tank lid & leach field locations, well depth/pump specs.

### HVAC & Environmental
- [ ] Photos + model/serial plates of **Heat Pump Outdoor Condenser**, **Indoor Air Handler / Furnace**, **Zone Damper Controller**, and **Thermostats**.
- [ ] List of which **rooms belong to each HVAC zone** and supply/return register locations.
- [ ] Mounting location for the **Sentinel Modular PoE Weather Station** (`sentinel-weather-station`).

---

## Priority 4 — Concealed As-Built History & Asset Records (Unlocks ML3)
*Preserves priceless behind-the-wall knowledge before it's forgotten.*

- [ ] **Construction / Pre-Drywall Framing Photos:** Gather existing photo archives (phone backups, cloud albums, builder emails); group roughly by floor/room/wall as time allows.
- [ ] **Equipment Manuals, Warranties & Invoices (PDFs):** HVAC, water heater, appliances, generator, roof, windows, septic pump, well pump, network gear.
- [ ] **Recent Maintenance Log Notes:** Last HVAC service, filter sizes, water heater flush/anode date, septic pump-out date, roof/gutter work.

---

## Priority 5 — Exterior Envelope & Property Context (Unlocks ML4)
*Best captured on a bright overcast, leaf-off day.*

- [ ] **Property Survey / Plat Map / Deed Plot:** Shows lot boundaries, easements, setbacks, and True North arrow.
- [ ] **3-Ring Exterior Photogrammetry Photo Set** (per Section 5 of `04-iphone-capture-guide.md`) including open-doorway tie shots to lock exterior to interior.
- [ ] **Outdoor Feature Notes/Photos:** Decks, patios, walkways, driveway, drainage/French drains, major trees, outbuildings, propane/fuel tanks, and exterior electrical/water runs.
- [ ] **Optional Furniture / Interior Stills:** Current interior photos for visual context and future renovation/furniture planning.
