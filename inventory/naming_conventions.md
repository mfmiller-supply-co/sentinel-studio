# Capture Naming Conventions & Folder Taxonomy

Consistent naming makes raw source intake deterministic, script-verifiable (`pocs/asset-manifest-poc/`), and human-readable decades from now.

## 1. Session & File Naming Pattern

```text
Session Folder:
  <YYYYMMDD>_<scope>_<modality>[_<seq>]

Individual Artifact File:
  <YYYYMMDD>_<zone>_<space>_<modality>_<seq>.<ext>
```

### Field Vocabulary

| Field | Format / Allowed Values | Examples |
| :--- | :--- | :--- |
| `<YYYYMMDD>` | Capture date (or `00000000` if historical date unknown; use `YYYYMM00` if only month known) | `20261210`, `20190600` |
| `<zone>` | Floor or site zone code: `site`, `ext`, `fl00` (basement/crawl), `fl01` (main/ground), `fl02` (second), `fl03`, `attic`, `garage`, `outbldg1`, `fl00-fl01` (bridge), `fl01-fl02` (bridge), `multi` | `fl01`, `ext`, `fl01-fl02` |
| `<space>` | Lowercase kebab-case canonical space/element slug (no spaces, no underscores) | `kitchen`, `hall-main`, `stair-main`, `mech-room`, `north-facade`, `elec-panel-main`, `lot-boundary` |
| `<modality>` | `plan`, `survey`, `roomplan`, `lidar`, `photo`, `framing`, `doc`, `manual`, `meas`, `panel`, `thermal` | `lidar`, `framing`, `plan` |
| `<seq>` | Zero-padded integer (`01`..`99` for scans/docs, `001`..`999` for photo bursts) | `01`, `042` |

## 2. Canonical Examples

- Architectural plan PDF: `20180415_multi_as-built-plans_plan_01.pdf`
- RoomPlan scan: `20261210_fl01_living-room_roomplan_01.usdz`
- Dense LiDAR point cloud: `20261210_fl01_living-room_lidar_01.las`
- Stairwell vertical bridge: `20261210_fl01-fl02_stair-main_lidar_01.las`
- Exterior photogrammetry set: `20261214_ext_house-orbit-ring1_photo_001.heic` … `_148.heic`
- Framing construction photo: `20190722_fl01_kitchen-north-wall_framing_004.jpg`
- Electrical panel photo: `20261210_fl00_elec-panel-main_panel_01.heic`
- Equipment manual PDF: `20210500_fl00_heat-pump-air-handler_manual_01.pdf`
- Manual laser measurements: `20261210_fl01_ground-truth_meas_01.csv`

## 3. Rules

1. **ASCII lowercase only** (`a-z`, `0-9`, `-`, `_`, `.`). Never use spaces, parentheses, or `#` in filenames.
2. **Underscores (`_`) separate schema fields; hyphens (`-`) separate words inside a field.** This guarantees unambiguous regex parsing.
3. **Never overwrite a raw capture.** If you re-scan a room to fix drift, increment `<seq>` (e.g., `_02.las`) and mark `_01.las` as `superseded` in the inventory manifest.
