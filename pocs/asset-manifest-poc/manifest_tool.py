#!/usr/bin/env python3
"""
Phase 0 PoC 3 — Content-Addressed Asset Manifest Builder & Integrity Verifier.

Validates raw capture filenames against `inventory/naming_conventions.md`, computes
SHA-256 content digests, emits JSON manifests conforming to `schemas/asset_manifest.schema.json`,
and detects missing files or silent bit-rot on NAS storage.
"""

from datetime import datetime, timezone
from pathlib import Path
import hashlib
import json
import re
from typing import Any


FILENAME_RE = re.compile(
    r"^(?P<date>\d{8})_(?P<zone>[a-z0-9-]+)_(?P<space>[a-z0-9-]+)_(?P<modality>plan|survey|roomplan|lidar|photo|framing|doc|manual|meas|panel|thermal|ifc|glb|manifest)_(?P<seq>\d{2,4})\.[a-z0-9]+$"
)


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def parse_capture_filename(filename: str) -> dict[str, str]:
    match = FILENAME_RE.match(filename)
    if not match:
        raise ValueError(
            f"Filename '{filename}' violates naming convention <YYYYMMDD>_<zone>_<space>_<modality>_<seq>.<ext>"
        )
    return match.groupdict()


def build_manifest(
    session_dir: Path,
    manifest_id: str,
    tier: str = "01_raw",
    nas_root_hint: str = "smb://nas.local/sentinel-twin",
    default_verification_tier: str = "measured",
) -> dict[str, Any]:
    assets = []
    for file_path in sorted(p for p in session_dir.rglob("*") if p.is_file()):
        meta = parse_capture_filename(file_path.name)
        date_raw = meta["date"]
        capture_date = (
            f"{date_raw[0:4]}-{date_raw[4:6]}-{date_raw[6:8]}"
            if date_raw != "00000000"
            else None
        )
        assets.append(
            {
                "relative_path": file_path.relative_to(session_dir).as_posix(),
                "sha256": sha256_file(file_path),
                "size_bytes": file_path.stat().st_size,
                "modality": meta["modality"],
                "zone": meta["zone"],
                "space": meta["space"],
                "capture_date": capture_date,
                "capture_device": "iPhone 18 Pro",
                "verification_tier": default_verification_tier,
                "status": "active",
                "linked_elements": [],
                "notes": None,
            }
        )

    return {
        "schema_version": "1.0.0",
        "manifest_id": manifest_id,
        "tier": tier,
        "release_version": None,
        "created_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "nas_root_hint": nas_root_hint,
        "parent_manifests": [],
        "assets": assets,
    }


def verify_manifest(session_dir: Path, manifest: dict[str, Any]) -> list[str]:
    """Return a list of integrity errors (empty list == 100% intact)."""
    errors: list[str] = []
    for asset in manifest.get("assets", []):
        target = session_dir / asset["relative_path"]
        if not target.exists():
            errors.append(f"MISSING: {asset['relative_path']}")
            continue
        actual_size = target.stat().st_size
        if actual_size != asset["size_bytes"]:
            errors.append(
                f"SIZE_MISMATCH: {asset['relative_path']} expected={asset['size_bytes']} actual={actual_size}"
            )
            continue
        actual_hash = sha256_file(target)
        if actual_hash != asset["sha256"]:
            errors.append(
                f"BIT_ROT_OR_TAMPER: {asset['relative_path']} expected={asset['sha256']} actual={actual_hash}"
            )
    return errors
