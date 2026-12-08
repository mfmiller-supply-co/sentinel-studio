# 15 — AI Equipment Intelligence, Clickable 3D Physical Models & Service Pages

This specification defines how raw `.scpkg` scans from **Sentinel Capture** are processed into **pertinent-only, dimensionally accurate, clickable 3D physical equipment models** inside Sentinel's 3D space—where clicking any electrical panel, water heater, shutoff valve, HVAC air handler, network rack, camera, or appliance opens its dedicated **Sentinel Service Page**.

---

## 1. Core Rule: Pertinent Home Infrastructure Only (Zero Decor)

Sentinel intentionally ignores decorative clutter (pillows, picture frames, chairs, rugs, knick-knacks) and extracts **only functional infrastructure and serviceable equipment** across 7 domains:

| Domain | Pertinent Equipment Classes |
| :--- | :--- |
| **`electrical`** | `electrical_panel`, `subpanel`, `transfer_switch`, `generator_inlet`, `electric_meter`, `ev_charger`, `ups_battery`, `solar_inverter`, `gfci_outlet` |
| **`plumbing`** | `water_heater`, `pressure_tank`, `water_softener`, `shutoff_valve`, `plumbing_manifold`, `sump_pump`, `water_meter`, `hose_bibb` |
| **`hvac`** | `hvac_air_handler`, `hvac_condenser`, `mini_split_head`, `hrv_erv`, `dehumidifier`, `thermostat`, `hvac_register` |
| **`networking`** | `network_rack`, `network_switch`, `patch_panel`, `router_gateway`, `ont_modem`, `wifi_ap`, `nas_server`, `ethernet_jack` |
| **`security`** | `security_camera`, `smart_lock`, `smoke_co_detector`, `water_leak_sensor` |
| **`environmental`** | `weather_station`, `env_sensor` |
| **`appliance`** | `refrigerator`, `range_oven`, `dishwasher`, `washer`, `dryer`, `garbage_disposal` |

---

## 2. Four-Stage Local-First Hybrid Pipeline (`tools/twin-pipeline/`)

```mermaid
flowchart LR
    SCPKG[".scpkg Bundle\n(4K RGB + 6-DoF + K + LiDAR Depth)"] --> DET["1. Vision + Nameplate OCR\n(Local Ollama / MLX VLM\nor Optional Gemini Vision)"]
    DET --> LIFT["2. LiDAR 3D Lifting & Multi-View Fusion\n(2D Box + depth.f32.bin -> 3D OBB)"]
    LIFT --> REV["3. Human Review Queue\n(equipment_detection_queue\npending_review -> approved)"]
    REV --> GLB["4. Clickable 3D GLB Minting\n(Parametric / Scan-Cropped / CAD\n+ glTF node.extras binding)"]
    GLB --> UI["Sentinel 3D Viewer\nClick Model -> /twin/assets/:id\n(Specs, Circuits, Valves, Manuals, Logs)"]
```

### Pluggable Vision & Nameplate OCR Backends
All backends share one strict JSON contract and the exact same Pertinent Equipment Taxonomy:
1. **`ollama` (Local Default):** Connects to local Ollama (`http://localhost:11434`, e.g., `qwen2.5vl:7b`) — 100% offline.
2. **`openai_compat` (Local MLX / LM Studio / llama.cpp):** Connects to any local OpenAI-compatible Vision server (`mlx_vlm.server`, LM Studio).
3. **`gemini` (Optional Cloud Assist via `GEMINI_API_KEY`):** Pipes high-res keyframes or close-up nameplate/breaker-directory shots to Gemini Vision (`gemini-2.5-flash` / `gemini-2.5-pro`) with structured JSON output when you want maximum OCR accuracy on faded labels or crowded electrical panels.
4. **`annotations` (Zero-Model Fallback):** Lifts manual `.scpkg` annotations (`annotations.json`) directly into the review queue with zero VLM required.

---

## 3. Three-Tier Clickable 3D Equipment Models

Every approved `physical_assets` row binds to an `equipment_3d_models` record pointing to a binary glTF 2.0 (`.glb`) asset whose root node embeds clickable metadata in `extras`:

```json
{
  "sentinel_element_id": "el_fl00_mech_panel_main",
  "physical_asset_id": "ast_el_pnl_main",
  "sentinel_device_id": null,
  "equipment_class": "electrical_panel",
  "domain": "electrical",
  "service_route": "/twin/assets/ast_el_pnl_main",
  "verification_tier": "measured"
}
```

- **Tier 1 (`parametric_procedural` — Default):** Generated automatically by `tools/twin-pipeline/twin_pipeline/equipment_glb_builder.py` to the exact LiDAR-measured `W × D × H` dimensions with recognizable multi-part engineering geometry (steel panel with door & breaker bay, cylindrical water heater with flue/pipes/control box, 19" network rack with U-rail switches, brass ball shutoff valve with colored lever, HVAC air handler with plenum, directional camera with toggleable 3D FOV frustum).
- **Tier 2 (`scan_cropped`):** High-detail mesh cropped directly from `mesh/scene_mesh.obj` or dense photogrammetry inside the asset's 3D OBB for bespoke manifolds/plumbing walls.
- **Tier 3 (`manufacturer_cad`):** Exact OEM `.glb` swapped in by `(manufacturer, model_number)` without breaking `physical_asset_id` or service history.

---

## 4. Sentinel Equipment Service Page (`/twin/assets/:physical_asset_id`)

Clicking any 3D equipment model in the local Workbench (`web/twin-workbench/`) or Sentinel Web UI opens its complete **Service Page**:
- **Identity & Engineering Specs:** Manufacturer, model #, serial #, install date, warranty expiration, measured `W × D × H`, room/wall location, provenance badge (`measured` / `documented` / `inferred`).
- **System Graph & Blast Radius:** Upstream/downstream links (feeding breaker/circuit, isolating water shutoff valve, Ethernet patch/switch port) with 1-click **3D Highlight** in the viewport.
- **Consumables & Replacement Parts (`asset_consumables_and_parts`):** Exact filter sizes, anode rods, cartridge SKUs, batteries, replacement intervals, and next due dates.
- **Maintenance & Service Log (`maintenance_records`):** Full chronological repair/inspection history + live logging.
- **Photos & Manuals (`media_documents`):** Close-up nameplate photos, breaker directory photos, framing X-ray photos behind that wall, and attached PDF manuals.
- **Live Sentinel Integration (`device_spatial_bindings`):** Optional link to `sentinel_device_id` for live telemetry & controls.
