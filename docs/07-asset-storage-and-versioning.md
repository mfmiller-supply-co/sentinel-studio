# 07 — Asset Storage, Immutability & Versioning Strategy

Raw iPhone LiDAR clouds, 48 MP photogrammetry photo sets, framing archives, and processed reconstructions quickly reach **50–300+ GB**. Putting large binaries into Git breaks repository clones and wastes storage, while storing unmanifested folders on a NAS loses provenance and reproducibility.

This strategy separates **Version-Controlled Source of Truth (Git)** from **Content-Addressed Binary Storage (NAS)**.

---

## 1. Storage Separation Matrix

| Lifecycle Tier | Examples | Storage Location | Mutability | Versioned In Git? |
| :--- | :--- | :--- | :--- | :--- |
| **01 — Raw Source Material** | Original `.las`, `.usdz`, `.heic`, `.dng`, `.pdf` plans, framing `.jpg`s, manuals | **NAS** (`/01_raw/`) | **Strictly Immutable (Write-Once)** | **NO** — only JSON/TOML intake manifest + SHA-256 hashes |
| **02 — Processed Scans & Point Clouds** | PDAL-cleaned `.laz`, CloudCompare registered clouds, photogrammetry `.rcproj`/dense `.ply` | **NAS** (`/02_processed/`) | Versioned directories (`v001/`, `v002/`) | **NO** — PDAL JSON scripts & registration matrices ARE in Git |
| **03 — Reconstruction Outputs** | Intermediate photogrammetry `.obj`, cross-section `.dxf` slices | **NAS** (`/03_reconstructions/`) | Rebuildable from Stage 01 + scripts | **NO** — build manifest only |
| **04 — Editable Canonical BIM Models** | Canonical `house.ifc` (IFC4.3 STEP text), Blender working `.blend` scenes | **Canonical `.ifc`**: Git (if <25 MB) + NAS mirror; **`.blend`**: NAS (`/04_canonical/`) | Revisioned (`v1.0.0`, `v1.1.0`) | `.ifc` (or IFC diff/export manifest) + all TOML infrastructure manifests **YES** |
| **05 — Semantic Metadata & Schemas** | Diesel migrations, SQLite schemas, circuit/network/plumbing/HVAC TOML seeds, provenance manifests | **Git Repository** | Standard Git commits & PRs | **YES** (100% in Git) |
| **06 — Optimized Runtime Assets** | Compiled chunked `.glb` (meshopt + KTX2), LODs, `runtime-manifest.json` | **NAS** (`/05_runtime/<semver>/`) synced to Sentinel host local SSD | Immutable per SemVer release | `runtime-manifest.json` (hashes/sizes) **YES**; `.glb` binaries **NO** |
| **07 — Generated Previews & Orthos** | Auto-generated 2D floor plan SVGs, thumbnails, QA deviation heatmaps | **NAS** (`/06_previews/<semver>/`) | Rebuildable | **NO** (except lightweight doc diagrams) |
| **08 — Historical Revisions** | Superseded scans, pre-renovation IFC snapshots, archived releases | **NAS** (`/07_archive/`) | Read-only archive | Historical manifests preserved in Git history |

---

## 2. NAS Directory & Content-Addressed Layout

Mount the NAS locally (e.g., `\\nas.local\sentinel-twin` on Windows / `/mnt/sentinel-twin` on Linux):

```text
sentinel-twin/
├── objects/
│   └── sha256/
│       ├── a1/a1b2c3...         # Optional content-addressed deduplicated blob store
│       └── ...
├── 01_raw/                      # READ-ONLY after ingest (ZFS/Btrfs snapshot protected)
│   ├── 20261210_plans/
│   ├── 20261210_fl01_lidar/
│   ├── 20261214_ext_photogrammetry/
│   ├── 20190700_construction_framing/
│   └── 20261210_manuals_docs/
├── 02_processed/
│   ├── pointclouds_cleaned/
│   └── pointclouds_registered/
├── 03_reconstructions/
│   ├── photogrammetry_exterior/
│   └── floor_slices_dxf/
├── 04_canonical/
│   ├── ifc/                     # house_v0.1.0.ifc, house_v1.0.0.ifc
│   └── blender/                 # Authoring .blend scenes (linked to canonical .ifc)
├── 05_runtime/
│   ├── v0.1.0/                  # Chunked .glb + runtime-manifest.json
│   └── current -> v0.1.0/       # Atomic symlink / active release pointer
├── 06_previews/
└── 07_archive/
```

---

## 3. Asset Management Tooling Choice: Manifest + Content-Addressed NAS vs. Git LFS vs. DVC

| Option | Verdict | Rationale |
| :--- | :--- | :--- |
| **Git LFS** | **Reject** | Ties large binaries to Git remote LFS server quotas/bandwidth, lacks native cross-branch deduplication, and makes bare NAS archival awkward |
| **git-annex** | **Reject** | Symlink model is fragile on Windows + Blender/CloudCompare/RealityCapture toolchains |
| **Content-Addressed NAS + Git-Tracked Manifests (Recommended Primary)** | **Adopt** | Zero extra infrastructure dependencies; normal files on disk work natively with Blender, CloudCompare, PDAL, and RealityCapture on Windows/Linux/macOS; SHA-256 manifests (`schemas/asset_manifest.schema.json`) guarantee bit-rot detection and deterministic lineage; trivial to verify via `pocs/asset-manifest-poc/` |
| **DVC (Optional Future Enhancement)** | **Optional** | Can layer cleanly on top of the exact same NAS SMB/SSH/MinIO remote later if multi-machine automated cache pulls become desirable |

---

## 4. Versioning & Release Rules

1. **Raw Captures:** Append-only, date-prefixed (`YYYYMMDD`). Never mutate or delete raw files—even if superseded by a better scan, preserve them so future 2030+ reconstruction algorithms (e.g., neural/Gaussian/SfM breakthroughs) can reprocess original imagery without rescanning the house.
2. **Canonical Model & Runtime Releases:** Use **Semantic Versioning (`MAJOR.MINOR.PATCH`)**:
   - `MAJOR`: Physical structural renovation or breaking schema/ID migration.
   - `MINOR`: New floor/layer/maturity milestone added (e.g., adding basement, adding electrical layer, adding exterior photogrammetry).
   - `PATCH`: Dimensional refinements, texture tweaks, metadata/provenance updates without structural change.
3. **Backup & Bit-Rot Protection (3-2-1 Rule):**
   - **Copy 1 (Primary):** Local NAS with checksumming filesystem (ZFS or Btrfs scrub monthly) + read-only snapshots of `01_raw/`.
   - **Copy 2 (Local Secondary):** Sentinel host SSD holds active `05_runtime/current/` + SQLite DB backups; periodic copy of `01_raw/` + `04_canonical/` to an offline USB drive.
   - **Copy 3 (Offsite Encrypted):** Encrypted backup (e.g., `restic` / `borg`) of `01_raw/`, `04_canonical/`, and Git repo to offsite storage so a house fire or hardware failure never destroys the property's insurance, framing, and engineering records!
4. **Integrity Verification:** Run `asset-manifest-cli verify` monthly (or via Sentinel scheduled job) to confirm every file hash in `manifests/` matches the bytes on disk with zero silent bit-rot.
