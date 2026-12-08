<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="branding/sentinel-logo-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="branding/sentinel-logo-light.svg" />
    <img alt="Sentinel Digital Twin" src="branding/sentinel-logo-dark.svg" width="400" />
  </picture>

  <h3>Spatial twin &amp; home infrastructure map for Sentinel.</h3>

  <p>
    Capture rooms, 3D objects, and property exteriors on <strong>iPhone Pro</strong>, rig and analyze them in a native <strong>macOS Metal PBR</strong> studio, and publish verified <code>.stwin</code> bundles to <strong>Sentinel</strong>.<br />
    Local-first · Rust &amp; Swift 6 · Open SQLite &amp; glTF/GLB · Zero cloud lock-in.
  </p>

  <p>
    <a href="https://mfmillersupplyco.com">M.F. Miller Supply Co.</a> ·
    <a href="#sentinel-studio-macos">Sentinel Studio</a> ·
    <a href="#sentinel-capture-ios">Sentinel Capture</a> ·
    <a href="#quick-start">Quick Start</a> ·
    <a href="#architecture--docs">Docs</a>
  </p>
</div>

---

## Overview

**Sentinel Digital Twin** is the spatial foundation of the **Sentinel** home-operations ecosystem — connecting the physical structure of a house and surrounding property with its utility runs, equipment inventory, maintenance records, seasonal setups, and live operational state.

1. **Capture on iPhone (`Sentinel Capture`):** Walk rooms with Apple RoomPlan + LiDAR photo keyframes, scan single physical objects at true metric scale with RealityKit Object Capture, and walk exterior/yard paths with True-North ARKit + GPS.
2. **Ingest, Model & Rig on Mac (`Sentinel Studio`):** Receive `.scpkg` scans over local Wi-Fi (or iCloud Drive / Files), automatically run Vision AI OCR & asset reconciliation, convert scanned objects into reusable `.glb` assets, inspect onion-peel architectural layers, and trace electrical outage & water shutoff graphs.
3. **Publish to Sentinel Core (`.stwin`):** Export and push the verified 3D scene + SQLite asset and MEP graph into **Sentinel** so every breaker, valve, camera, sensor, and seasonal light string is visually addressable and linked to live automation.

---

## Highlights

### Sentinel Studio (macOS)
- **Native GPUI + wgpu Metal PBR Engine:** Real-time 3D viewport with onion-peel layer isolation (`Exterior → Framing → 1st Floor → Lower → Site`), Day/Night dusk glow (`N`), seasonal decor filtering (`All | Winter | Autumn | Off`), 2D CAD view, and interactive 3D equipment rigging with Undo/Redo.
- **Automatic AI Ingest & Object Asset Library:** Incoming iPhone `.scpkg` uploads automatically verify SHA-256 checksums, match rooms, extract equipment labels/serials via Gemini or local Ollama Vision, convert scanned USDZ objects to `.glb` via headless Blender 4.1, and place them in 3D in one click.
- **Systems & Resilience Graph:** Inspect active MEP runs (`Electrical`, `Plumbing`, `HVAC`, `Network & Site`), simulate power outages (`UPS On` vs `Blackout`), and trace downstream water shutoff blast radius.
- **Keyboard-First Workflow:** Sculpted keycap Command Palette (`⌘K` with `Tab`/`Shift+Tab` and auto-scroll), Vim/Linear-style sequential chords (`g` Go To, `v` View, `l` Layers, `f` Floors, `t` Tools), and a `?` Keyboard Shortcuts modal.
- **Miller Slate & Multi-Theme Engine:** Defaults to the M.F. Miller Supply Co. **Miller Slate** palette (`#121417` obsidian, `#F1EEE7` warm ivory, `#D4884E` forged copper) alongside Gruvbox, Sentinel Obsidian, Catppuccin, Tokyo Night, Nord, and Rosé Pine.

### Sentinel Capture (iOS — Swift 6)
- **Unified Thumb-Zone Liquid Glass Camera:** Clean, unobstructed viewfinder across **Room**, **Object**, and **Yard** modes with serialized camera hardware handoff (`RoomPlan`, `ObjectCaptureSession`, `ARWorldTrackingConfiguration`).
- **True-Scale Single-Object 3D Scanner:** On-device Apple `ObjectCaptureSession` + `PhotogrammetrySession` with LiDAR metric scale and optional AprilTag `36h11` 150 mm calibration.
- **QR Pairing & Inherited Settings:** Scan the live QR code in **Sentinel Studio → Capture** to pair over Wi-Fi and automatically inherit theme, auto-upload preferences, and the active room roster (`/api/v1/capture/settings`).
- **Flexible Storage:** Save `.scpkg` bundles **On My iPhone**, in **iCloud Drive**, or in any custom Files / USB-C folder via persistent security-scoped bookmarks with one-tap migration.

---

## Repository Layout

| Path | Description |
| --- | --- |
| `crates/sentinel-studio` | Native macOS GPUI + wgpu Metal PBR desktop studio (`sentinel-studio`) |
| `crates/sentinel-twin` | Shared Rust core: Diesel SQLite DB, Axum LAN server, MCP server, Vision AI ingest, Asset Library, MEP graph, and `.stwin` exporter (`sentinel-twin`) |
| `ios/SentinelCapture` | Native Swift 6 / SwiftUI / ARKit / RoomPlan / RealityKit iPhone Pro capture app (`project.yml` via XcodeGen) |
| `tools/` | Headless Blender 4.1 scripts: parametric twin builder (`blender_twin_builder.py`, `build_alder_ridge_demo.py`), USDZ→GLB converter (`blender_usdz_to_glb.py`), and AI mesh minter (`blender_asset_mint.py`) |
| `web/twin-workbench` | Optional Three.js / React / Vite web preview workbench |
| `schemas/` | SQLite + R*Tree migrations (`0001`–`0003`), `.scpkg` & manifest JSON schemas, and MCP spatial tool contracts |
| `branding/` | Canonical Sentinel Digital Twin SVG logos (dark & light) |
| `docs/` | Architecture, coordinate system, capture guide, `.scpkg` spec, and Sentinel integration contracts |
| `pocs/` | Isolated spatial math, semantic graph, and `.scpkg` verification PoCs |

---

## Quick Start

### 1. Build & Run Sentinel Studio (macOS)

```bash
# Build release binaries (sentinel-studio + sentinel-twin CLI/server)
cargo build --release --manifest-path crates/Cargo.toml --bins

# Validate the residential twin database & assets
./crates/target/release/sentinel-twin --house validate

# Launch Sentinel Studio (embedded LAN receiver listens on :8765)
./crates/target/release/sentinel-studio
```

### 2. Build & Install Sentinel Capture (iPhone Pro, Swift 6)

Requires macOS + Xcode with `xcodegen`:

```bash
cd ios/SentinelCapture
xcodegen generate
xcodebuild -project SentinelCapture.xcodeproj \
  -scheme SentinelCapture \
  -configuration Debug \
  -destination 'generic/platform=iOS' \
  -allowProvisioningUpdates build
```

Then open **Sentinel Studio → Capture (`g` then `c`)** on your Mac and scan the QR code from **Sentinel Capture → Settings → Scan Mac QR Code** to pair and inherit settings.

### 3. Headless Blender Twin & Asset Tools

```bash
# Rebuild house .glb layers and register into SQLite
/Applications/Blender.app/Contents/MacOS/Blender --background --python tools/build_alder_ridge_demo.py -- --out-dir demo/alder-ridge/blender_build

# Convert a scanned iPhone object USDZ to metric GLB
/Applications/Blender.app/Contents/MacOS/Blender --background --python tools/blender_usdz_to_glb.py -- input.usdz output.glb
```

---

## Keyboard Chords (Sentinel Studio)

Press `?` anywhere in **Sentinel Studio** for the full interactive keycap reference. Sequential chords wait briefly (`1.2s`) with a live floating HUD — no holding required:

| Chord | Actions |
| --- | --- |
| `g` + key | `h` 3D · `s` Systems · `v` Vision · `p` Plans · `c` Capture · `,` Settings |
| `v` + key | `3` 3D PBR · `i` Iso · `2` 2D Plan · `o` Orbit · `p` Pan · `m` Move · `n` Night · `d` Seasonal Decor · `r` Reset |
| `l` + key | `w` Walls · `m` MEP Runs · `p` Pins · `l` Labels · `o` Outage · `b` Rooms · `i` Inspector · `f` Full-Screen 3D |
| `f` + key | `a` All · `e` Exterior · `r` Framing · `1` 1st Floor · `0` Lower · `s` Site |
| `t` + key | `n` Next Theme · `p` Theme Picker · `u` Undo · `r` Redo · `s` Sync DB |
| Quick keys | `⌘K` Command Palette · `/` Search Assets · `u` Undo · `n` Night/Day · `?` Shortcuts |

---

## Architecture & Docs

- **Local-First & Open Formats:** Authoring in Blender / IFC + SQLite WAL metadata + glTF 2.0 / GLB runtime delivery — zero mandatory cloud dependencies.
- **Honest Provenance:** Every asset and utility run tracks `measured`, `documented`, `inferred`, or `unknown` verification tiers alongside source artifact SHA-256 hashes.
- **Authoritative Sentinel Registries:** Physical spatial anchors bind cleanly to `sentinel_device_id` without duplicating operational state.

Detailed specifications live in [`docs/`](docs/):
- [01 — Project Charter](docs/01-project-charter.md) · [05 — Canonical Data Model](docs/05-canonical-data-model.md) · [08 — Sentinel Integration Architecture](docs/08-sentinel-integration-architecture.md)
- [11 — Spatial Registration](docs/11-spatial-registration-architecture.md) · [12 — Sentinel Capture iOS](docs/12-sentinel-capture-ios.md) · [13 — `.scpkg` Bundle Spec](docs/13-spatial-capture-package-spec.md) · [15 — Equipment Intelligence & Service Pages](docs/15-equipment-intelligence-and-service-pages.md)
