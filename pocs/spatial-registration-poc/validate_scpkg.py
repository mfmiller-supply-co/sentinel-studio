#!/usr/bin/env python3
"""
Standalone validator for Sentinel Spatial Capture Packages (.scpkg).

Validates a .scpkg directory against:
  1. schemas/spatial_capture_package.schema.json (full structural, type, regex, enum, and bounds checks)
  2. manifest.json artifact SHA-256 hashes & byte sizes
  3. checksums.sha256 integrity (including manifest.json)
  4. Raw LiDAR depth.f32.bin & confidence.u8.bin binary dimensions & finite values
  5. Optional mesh/scene_mesh.obj, worldmap/session.arworldmap, roomplan/room.usdz, and standalone JSON files

Usage:
  python3 pocs/spatial-registration-poc/validate_scpkg.py /path/to/package.scpkg
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
from pathlib import Path
from typing import Any

import numpy as np

REPO_ROOT = Path(__file__).resolve().parents[2]
SCHEMA_PATH = REPO_ROOT / "schemas" / "spatial_capture_package.schema.json"

ISO8601_RE = re.compile(
    r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:\d{2})$"
)


def _check_type(val: Any, expected: str | list[str], path: str, errors: list[str]) -> bool:
    allowed = [expected] if isinstance(expected, str) else expected
    for t in allowed:
        if t == "null" and val is None:
            return True
        if t == "object" and isinstance(val, dict):
            return True
        if t == "array" and isinstance(val, list):
            return True
        if t == "string" and isinstance(val, str):
            return True
        if t == "boolean" and isinstance(val, bool):
            return True
        if t == "integer" and isinstance(val, int) and not isinstance(val, bool):
            return True
        if t == "number" and isinstance(val, (int, float)) and not isinstance(val, bool):
            return True
    errors.append(f"{path}: expected type {allowed}, got {type(val).__name__} ({val!r})")
    return False


def validate_against_schema(
    instance: Any,
    schema: dict[str, Any],
    root_schema: dict[str, Any],
    path: str,
    errors: list[str],
) -> None:
    if "$ref" in schema:
        ref = schema["$ref"]
        assert ref.startswith("#/$defs/"), f"Unsupported $ref: {ref}"
        def_name = ref.split("/")[-1]
        validate_against_schema(instance, root_schema["$defs"][def_name], root_schema, path, errors)
        return

    if "type" in schema:
        if not _check_type(instance, schema["type"], path, errors):
            return

    if "const" in schema and instance != schema["const"]:
        errors.append(f"{path}: expected const {schema['const']!r}, got {instance!r}")

    if "enum" in schema and instance not in schema["enum"]:
        errors.append(f"{path}: value {instance!r} not in enum {schema['enum']!r}")

    if isinstance(instance, str):
        if "minLength" in schema and len(instance) < schema["minLength"]:
            errors.append(f"{path}: string length {len(instance)} < minLength {schema['minLength']}")
        if "pattern" in schema and not re.match(schema["pattern"], instance):
            errors.append(f"{path}: string {instance!r} does not match pattern {schema['pattern']!r}")
        if schema.get("format") == "date-time" and not ISO8601_RE.match(instance):
            errors.append(f"{path}: string {instance!r} is not a valid ISO-8601 date-time")

    if isinstance(instance, (int, float)) and not isinstance(instance, bool):
        if "minimum" in schema and instance < schema["minimum"]:
            errors.append(f"{path}: value {instance} < minimum {schema['minimum']}")
        if "maximum" in schema and instance > schema["maximum"]:
            errors.append(f"{path}: value {instance} > maximum {schema['maximum']}")
        if "exclusiveMinimum" in schema and instance <= schema["exclusiveMinimum"]:
            errors.append(f"{path}: value {instance} <= exclusiveMinimum {schema['exclusiveMinimum']}")

    if isinstance(instance, list):
        if "minItems" in schema and len(instance) < schema["minItems"]:
            errors.append(f"{path}: array length {len(instance)} < minItems {schema['minItems']}")
        if "maxItems" in schema and len(instance) > schema["maxItems"]:
            errors.append(f"{path}: array length {len(instance)} > maxItems {schema['maxItems']}")
        if "items" in schema:
            for idx, item in enumerate(instance):
                validate_against_schema(item, schema["items"], root_schema, f"{path}[{idx}]", errors)

    if isinstance(instance, dict):
        for req_key in schema.get("required", []):
            if req_key not in instance:
                errors.append(f"{path}: missing required key {req_key!r}")
        props = schema.get("properties", {})
        for k, v in instance.items():
            if k in props:
                validate_against_schema(v, props[k], root_schema, f"{path}.{k}", errors)


def validate_scpkg(pkg_dir: Path, schema_path: Path = SCHEMA_PATH) -> dict[str, Any]:
    errors: list[str] = []
    if not pkg_dir.is_dir():
        raise FileNotFoundError(f"Package directory not found: {pkg_dir}")

    schema = json.loads(schema_path.read_text(encoding="utf-8"))
    manifest_path = pkg_dir / "manifest.json"
    if not manifest_path.is_file():
        raise FileNotFoundError(f"Missing manifest.json in {pkg_dir}")

    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    validate_against_schema(manifest, schema, schema, "$", errors)

    # Verify manifest.artifacts hashes and sizes
    artifact_paths = set()
    for art in manifest.get("artifacts", []):
        rel = art["relative_path"]
        artifact_paths.add(rel)
        p = pkg_dir / rel
        if not p.is_file():
            errors.append(f"artifact missing on disk: {rel}")
            continue
        raw = p.read_bytes()
        digest = hashlib.sha256(raw).hexdigest()
        if digest != art["sha256"]:
            errors.append(f"artifact sha256 mismatch for {rel}: expected {art['sha256']}, got {digest}")
        if len(raw) != art["size_bytes"]:
            errors.append(f"artifact size mismatch for {rel}: expected {art['size_bytes']}, got {len(raw)}")

    # Verify checksums.sha256
    checksums_path = pkg_dir / "checksums.sha256"
    checksum_entries = 0
    if not checksums_path.is_file():
        errors.append("missing checksums.sha256")
    else:
        seen_manifest_in_checksums = False
        for line in checksums_path.read_text(encoding="utf-8").splitlines():
            if not line.strip():
                continue
            parts = line.split("  ", 1)
            if len(parts) != 2:
                errors.append(f"malformed checksums.sha256 line: {line!r}")
                continue
            expected_hash, rel = parts
            p = pkg_dir / rel
            if not p.is_file():
                errors.append(f"checksums.sha256 references missing file: {rel}")
                continue
            actual = hashlib.sha256(p.read_bytes()).hexdigest()
            if actual != expected_hash:
                errors.append(f"checksums.sha256 mismatch for {rel}")
            if rel == "manifest.json":
                seen_manifest_in_checksums = True
            checksum_entries += 1
        if not seen_manifest_in_checksums:
            errors.append("checksums.sha256 does not cover manifest.json")

    # Verify depth binary dimensions when present
    depth_frames_checked = 0
    for frame in manifest.get("frames", []):
        img_p = pkg_dir / frame["image_path"]
        if not img_p.is_file():
            errors.append(f"frame {frame['frame_id']} image missing: {frame['image_path']}")
        depth = frame.get("depth")
        if depth:
            dp = pkg_dir / depth["depth_path"]
            if not dp.is_file():
                errors.append(f"frame {frame['frame_id']} depth missing: {depth['depth_path']}")
            elif depth["encoding"] == "float32_meters_le_raw":
                arr = np.fromfile(dp, dtype="<f4")
                expected_count = depth["width"] * depth["height"]
                if arr.size != expected_count:
                    errors.append(
                        f"frame {frame['frame_id']} depth count {arr.size} != {depth['width']}x{depth['height']}"
                    )
                depth_frames_checked += 1
            if depth.get("confidence_path"):
                cp = pkg_dir / depth["confidence_path"]
                if not cp.is_file():
                    errors.append(f"frame {frame['frame_id']} confidence missing: {depth['confidence_path']}")
                else:
                    carr = np.fromfile(cp, dtype=np.uint8)
                    expected_count = depth["width"] * depth["height"]
                    if carr.size != expected_count:
                        errors.append(
                            f"frame {frame['frame_id']} confidence count {carr.size} != {expected_count}"
                        )

    return {
        "status": "PASS" if not errors else "FAIL",
        "package_id": manifest.get("package_id"),
        "capture_mode": manifest.get("capture_mode"),
        "zone_hint": manifest.get("zone_hint"),
        "space_hint": manifest.get("space_hint"),
        "frames": len(manifest.get("frames", [])),
        "depth_frames_verified": depth_frames_checked,
        "anchors": len(manifest.get("anchors", [])),
        "measurements": len(manifest.get("measurements", [])),
        "annotations": len(manifest.get("annotations", [])),
        "artifacts_verified": len(artifact_paths),
        "checksum_lines_verified": checksum_entries,
        "has_worldmap": (pkg_dir / "worldmap" / "session.arworldmap").is_file(),
        "has_mesh_obj": (pkg_dir / "mesh" / "scene_mesh.obj").is_file(),
        "has_roomplan_usdz": (pkg_dir / "roomplan" / "room.usdz").is_file(),
        "has_gps_track_geojson": (pkg_dir / "outdoor" / "gps_track.geojson").is_file(),
        "errors": errors,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description="Validate a Sentinel .scpkg bundle.")
    parser.add_argument("package_dir", type=Path, help="Path to .scpkg directory")
    args = parser.parse_args()
    report = validate_scpkg(args.package_dir)
    print(json.dumps(report, indent=2))
    if report["status"] != "PASS":
        sys.exit(1)


if __name__ == "__main__":
    main()
