#!/usr/bin/env python3
"""Automated test suite for PoC 3 (Asset Manifest Builder & Bit-Rot Verifier)."""

import json
from pathlib import Path
import tempfile
import unittest

from manifest_tool import build_manifest, parse_capture_filename, verify_manifest


class TestManifestTool(unittest.TestCase):
    def test_naming_convention_validation(self) -> None:
        meta = parse_capture_filename("20261210_fl01_kitchen_lidar_01.las")
        self.assertEqual(meta["zone"], "fl01")
        self.assertEqual(meta["space"], "kitchen")
        self.assertEqual(meta["modality"], "lidar")

        with self.assertRaises(ValueError):
            parse_capture_filename("Kitchen Scan Final (2).las")

    def test_ingest_verify_and_bitrot_detection(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            scan_file = root / "20261210_fl01_cal-room_lidar_01.las"
            plan_file = root / "20261210_multi_cal-plan_plan_01.pdf"
            scan_file.write_bytes(b"SYNTHETIC_LIDAR_CALIBRATION_PAYLOAD_V1")
            plan_file.write_bytes(b"SYNTHETIC_PLAN_PDF_HEADER")

            manifest = build_manifest(root, manifest_id="raw_20261210_cal_session")
            self.assertEqual(manifest["schema_version"], "1.0.0")
            self.assertEqual(len(manifest["assets"]), 2)
            self.assertEqual(verify_manifest(root, manifest), [])

            # Simulate silent 1-byte bit-rot (same file size!)
            corrupted = bytearray(scan_file.read_bytes())
            corrupted[0] ^= 0xFF
            scan_file.write_bytes(bytes(corrupted))

            errors = verify_manifest(root, manifest)
            self.assertEqual(len(errors), 1)
            self.assertIn("BIT_ROT_OR_TAMPER", errors[0])

            # Simulate missing file
            plan_file.unlink()
            errors2 = verify_manifest(root, manifest)
            self.assertEqual(len(errors2), 2)
            self.assertTrue(any("MISSING" in e for e in errors2))


if __name__ == "__main__":
    suite = unittest.defaultTestLoader.loadTestsFromTestCase(TestManifestTool)
    result = unittest.TextTestRunner(verbosity=2).run(suite)
    if not result.wasSuccessful():
        raise SystemExit(1)
    print(json.dumps({"status": "PASS", "tests_run": result.testsRun}, indent=2))
