---
name: sentinel-studio
description: Work on Sentinel Studio and Sentinel Capture — the native macOS GPUI/wgpu Metal PBR digital twin workbench, iOS RoomPlan/LiDAR capture app, .scpkg ingest pipeline, headless Blender builders, and .stwin exporter (mfmiller-supply-co/sentinel-studio).
---

# Sentinel Studio & Capture (`mfmiller-supply-co/sentinel-studio`)

Local-first spatial digital twin pipeline (`Apache-2.0`) connecting iPhone Pro RoomPlan/LiDAR scanning (`Sentinel Capture`), native macOS GPUI + `wgpu` Metal PBR authoring (`Sentinel Studio`), and verified `.stwin` bundle export to Sentinel Core.

## Repository Layout

- `crates/sentinel-studio` — Native macOS GPUI + `wgpu` Metal PBR 3D studio (onion-peel layers, Day/Night dusk glow, electrical outage & water shutoff graphs, sculpted `<kbd>` command palette & Vim-style chords)
- `crates/sentinel-twin` — Shared Rust core: Diesel SQLite + R*Tree spatial DB, Axum LAN ingest server, MCP spatial server, Vision AI OCR reconciliation, `.glb` Asset Library, MEP graph, and `.stwin` exporter
- `ios/SentinelCapture` — Native Swift 6 / SwiftUI / ARKit / RoomPlan / RealityKit capture app (`project.yml` via XcodeGen)
- `tools/` — Headless Blender 4.1 scripts (`blender_twin_builder.py`, `build_alder_ridge_demo.py`, `blender_usdz_to_glb.py`, `blender_asset_mint.py`)
- `schemas/` — SQLite + R*Tree migrations (`0001`–`0003`), `.scpkg` & `.stwin` JSON schemas, MCP spatial tool contracts
- `web/twin-workbench` — Optional Three.js / React / Vite web preview workbench
- `docs/` — Coordinate system, capture guide, `.scpkg` format, and Sentinel integration contracts

## Key Workflows

1. **Spatial schemas & migrations:** Inspect `schemas/` and `docs/` before changing `.scpkg` or `.stwin` manifests. Preserve SHA-256 checksum verification on every `.scpkg` ingest and `.stwin` export.
2. **Rust crates:** Build and test with standard Cargo commands (`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`). Keep `Cargo.lock` intact.
3. **Blender 4.1 asset pipeline:** Use headless scripts in `tools/` (`blender --background --python tools/<script>.py -- ...`) for deterministic USDZ-to-GLB conversion and Alder Ridge House parametric demo builds.
4. **Swift 6 iOS app (`ios/SentinelCapture`):** Maintain strict concurrency (`Sendable`, `@MainActor`), Simulator-safe previews, and never wipe personal device data during tests.
5. **Privacy & public safety:** Never commit personal home scans, private addresses, or LAN endpoints; validate all demos against the synthetic Alder Ridge House dataset in `demo/`.
