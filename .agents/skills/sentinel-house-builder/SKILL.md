---
name: sentinel-house-builder
description: Autonomously builds, models in headless Blender 4.1, rigs via declarative sentinel-twin CLI, visually self-verifies via headless Metal PBR snapshots, and exports a complete residential digital twin from iPhone Sentinel Capture (.scpkg) scans with zero manual GUI rigging.
---

# Sentinel Autonomous House Digital Twin Builder

Use this skill whenever the user has scanned rooms in their house with **Sentinel Capture (iOS)** and asks you to build their Blender house model, rig all equipment/routes, verify the 3D scene, and build/integrate the twin into Sentinel Core — **without requiring the user to touch any GUI rigging controls**.

## Core Paths & Binaries
- **Production House Workspace (`--house`):** `~/Library/Application Support/Sentinel Studio/my-house/`
  - Canonical SQLite DB: `~/Library/Application Support/Sentinel Studio/my-house/sentinel_house.sqlite`
  - Uploaded iPhone Scans: `~/Library/Application Support/Sentinel Studio/my-house/incoming_packages/*.scpkg`
- **AI Rigging CLI:** `~/.cargo/bin/sentinel-twin` (always pass `--house` for the user's real house!)
- **Headless Metal PBR Snapshot Renderer:** `~/.cargo/bin/sentinel-studio --house --snapshot <out.png>`
- **Headless Blender 4.1+ Binary:** `/Applications/Blender.app/Contents/MacOS/Blender`
- **Blender Archviz & Asset Generator:** `tools/blender_twin_builder.py`
- **Sentinel Core Endpoint:** `https://sentinel.local` (or `SENTINEL_CORE_URL`)

---

## Autonomous End-to-End Pipeline (6 Stages)

### Stage 1 — Discover & Ingest All iPhone Scans
1. Ensure the production house DB exists and inspect incoming `.scpkg` bundles:
   ```bash
   sentinel-twin init-house
   sentinel-twin --house inspect
   ```
2. For each `.scpkg` bundle in `incoming_packages/`, inspect its `manifest.json`, `roomplan/room.json`, `annotations/manual_annotations.json`, `apriltags/`, and keyframes.
3. Run ingest (and Vision AI if Ollama/MLX/Gemini is available, or `annotations` for instant deterministic lift):
   ```bash
   sentinel-twin --house ingest <path/to/pkg.scpkg> --backend ollama
   ```
4. If the user took a photo of an electrical panel breaker directory, run:
   ```bash
   sentinel-twin --house panel-ocr <panel_photo.jpg> --panel-asset <panel_asset_id> --backend gemini
   ```
5. Review keyframes directly with `read_file` to read manufacturer/model/serial nameplates, spot doors/windows/floor finishes, and verify exact wall mounting vs floor mounting for every piece of equipment.

---

### Stage 2 — Extract & Refine `house_spec.json`
1. Generate an initial metric `house_spec.json` straight from the iPhone RoomPlan scans:
   ```bash
   python3 tools/blender_twin_builder.py \
     roomplan-to-spec \
     --scpkg-dir "$HOME/Library/Application Support/Sentinel Studio/my-house/incoming_packages" \
     --out-spec /tmp/house_spec.json
   ```
2. Refine `/tmp/house_spec.json` using real room adjacencies (AprilTag offsets or blueprint dimensions — set `"skip_walls": ["west"]` on the shared side of an adjacent room so shared interior partition walls are never duplicated), real door/window openings, accurate floor/wall materials (`concrete`, `hardwood_oak`, `tile_slate`, `epoxy_garage`, `carpet_warm`, `drywall_warm`, `cmu_block`, `plaster_white`), all pertinent equipment assets (electrical panels, shutoff valves, water heater, HVAC, sump pump, network rack, appliances — ignoring furniture/decor), exact `center` `[x, y, z]` (remember: for `floor`-mounted assets, set `z = floor_z + size_z / 2`), realistic `size` `[sx, sy, sz]`, `yaw_deg`, OCR metadata (`manufacturer`, `model_number`, `serial_number`, `specs`, `parts`), and physical 3D system `routes` (`electrical`/`powers`, `plumbing`/`feeds_water`, `hvac`/`serves_hvac`, `network`/`network_uplink`, `security`/`monitors`).

---

### Stage 3 — Generate Master `.blend` + Realistic PBR `.glb` Assets Headlessly in Blender 4.1
Run Blender completely headless (zero GUI windows):
```bash
/Applications/Blender.app/Contents/MacOS/Blender --background \
  --python tools/blender_twin_builder.py -- \
  house-from-spec \
  --spec /tmp/house_spec.json \
  --out-dir "$HOME/Library/Application Support/Sentinel Studio/my-house/blender_build"
```
This outputs:
- `house_master.blend` (complete multi-room editable Blender master file)
- `rooms/<room_id>.glb` (archviz room shells with real wall thickness, recessed doorway/window cutouts, trim, baseboards, PBR materials)
- `models/<asset_id>.glb` (origin-centered multi-part PBR equipment models)
- `house_plan.json` (pre-wired declarative rigging manifest for `sentinel-twin apply-plan`)

---

### Stage 4 — Declarative Idempotent Rigging + Automated Validation
Apply the entire house rigging plan atomically (safe to re-run as many times as needed — updates existing rooms/assets/GLBs in place without duplicates):
```bash
sentinel-twin --house apply-plan "$HOME/Library/Application Support/Sentinel Studio/my-house/blender_build/house_plan.json"
```
Check the returned JSON `validation` block (or run `sentinel-twin --house validate`):
- `missing_room_glb` / `missing_asset_glb` (error)
- `asset_overlap` (flags > 5 cm 3D collisions between equipment)
- `floating_floor_asset` / `sunken_floor_asset` (flags floor-mounted equipment not resting flush on the floor)
- `asset_outside_room_bounds` (flags coordinates outside the assigned room)

Fix any issue by updating `/tmp/house_spec.json` (or calling `sentinel-twin --house rig-asset <id> --x ... --y ... --z ... --yaw ...`) and re-running until `error_count == 0` and `warning_count == 0`.

---

### Stage 5 — Headless Metal PBR Visual Self-Verification Loop
Render multiple angles completely offscreen on Apple Silicon Metal GPU (zero GUI windows stolen):
```bash
sentinel-studio --house --snapshot /tmp/verify_iso.png --yaw -28 --pitch 36 --zoom 1.05
sentinel-studio --house --snapshot /tmp/verify_back.png --yaw 152 --pitch 36 --zoom 1.05
sentinel-studio --house --snapshot /tmp/verify_top.png --yaw 0 --pitch 82 --zoom 1.0
sentinel-studio --house --snapshot /tmp/verify_walls.png --yaw -28 --pitch 36 --solid-walls
```
Inspect each PNG directly with `read_file`. Verify:
- Rooms align cleanly along shared walls with no gaps or overlaps
- Wall-mounted panels/valves hug their walls and face into the room (`yaw_deg`)
- Floor-mounted equipment sits flush on the floor slab with clean spacing
- 3D conduit/pipe routes connect logically without crossing doors or open air awkwardly

Loop Stage 3–5 until visually spotless!

---

### Stage 6 — Export `.stwin` & Integrate with Sentinel Core
1. Run outage and water-shutoff graph checks:
   ```bash
   sentinel-twin --house outage --backup true
   sentinel-twin --house valve <main_water_shutoff_id>
   ```
2. Export the verified `.stwin` runtime bundle:
   ```bash
   sentinel-twin --house export
   ```
3. Check Sentinel Core connectivity:
   ```bash
   sentinel-twin test-connection --sentinel-url https://sentinel.local
   ```
4. If `/api/v1/twin/health` is not mounted yet on Sentinel Core, build the Sentinel Core digital twin receiver + Three.js viewer integration, deploy it, and push the `.stwin` bundle:
   ```bash
   sentinel-twin push "$HOME/Library/Application Support/Sentinel Studio/my-house/sentinel_house_release.stwin" \
     --sentinel-url https://sentinel.local --token "$SENTINEL_API_TOKEN"
   ```
