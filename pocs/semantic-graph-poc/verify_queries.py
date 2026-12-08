#!/usr/bin/env python3
"""
Phase 0 PoC 2 — SQLite Semantic Spatial Graph & R*Tree Verification Harness.

Loads the canonical Diesel-compatible migration `schemas/migrations/0001_digital_twin_core/up.sql`
verbatim into an in-memory SQLite database, populates an EXPLICITLY SYNTHETIC calibration test rig
(NOT actual house geometry), and verifies:
  - All 8 required operational queries from the Sentinel Digital Twin specification
  - 3D R*Tree bounding-box spatial containment/intersection queries
  - Epistemic provenance integrity (`measured`, `documented`, `inferred`, `unknown`)
  - Clean rollback via `down.sql`
"""

from pathlib import Path
import json
import sqlite3
import sys


REPO_ROOT = Path(__file__).resolve().parents[2]
MIGRATION_DIR = REPO_ROOT / "schemas" / "migrations" / "0001_digital_twin_core"
UP_SQL = MIGRATION_DIR / "up.sql"
DOWN_SQL = MIGRATION_DIR / "down.sql"


def seed_synthetic_calibration_rig(conn: sqlite3.Connection) -> None:
    """Populate a small synthetic calibration fixture (two rooms + core utilities)."""
    # 1. Provenance records across epistemic tiers
    conn.executemany(
        """
        INSERT INTO provenance_records
            (id, verification_tier, source_type, source_manifest_id, capture_date, revision, verification_status, estimated_accuracy_mm, confidence, notes)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        """,
        [
            ("prov_laser_01", "measured", "laser_tape", "man_cal_001", "2026-12-06", 1, "verified", 3.0, 0.99, "Synthetic calibration laser measurement"),
            ("prov_panel_01", "documented", "panel_directory", "man_cal_002", "2026-12-06", 1, "verified", 15.0, 0.92, "Panel directory + photo verification"),
            ("prov_framing_01", "documented", "framing_photo", "man_cal_003", "2026-12-06", 1, "spot_checked", 50.0, 0.85, "Pre-drywall wall framing photo"),
            ("prov_inferred_01", "inferred", "manual_estimate", None, "2026-12-06", 1, "unverified", 250.0, 0.45, "Hidden cable run inferred between panel and wall outlet"),
        ],
    )

    # 2. Spatial hierarchy (Site -> Building -> Floor 1 -> 2 Rooms + 1 Wall)
    elements = [
        ("site_cal", None, "site", "property", "Synthetic Calibration Site", 0, 0, 0, -5, 20, -5, 20, -3, 10, 1, "site_terrain", "prov_laser_01"),
        ("bldg_cal", "site_cal", "building", "architectural", "Calibration Test Rig", 0, 0, 0, 0, 10, 0, 8, -2.5, 6, 2, "exterior_shell", "prov_laser_01"),
        ("fl_01", "bldg_cal", "floor", "architectural", "Ground Floor (Cal)", 0, 0, 0, 0, 10, 0, 8, 0, 2.7, 3, "arch_floor_01", "prov_laser_01"),
        ("rm_fl01_mech", "fl_01", "room", "architectural", "Mechanical Room (Cal)", 0, 0, 0, 0, 4, 0, 4, 0, 2.7, 4, "arch_floor_01", "prov_laser_01"),
        ("rm_fl01_office", "fl_01", "room", "architectural", "Office (Cal)", 4, 0, 0, 4, 9, 0, 4, 0, 2.7, 5, "arch_floor_01", "prov_laser_01"),
        ("wl_fl01_office_north", "rm_fl01_office", "wall", "architectural", "Office North Wall (Cal)", 4, 4, 0, 4, 9, 3.85, 4.0, 0, 2.7, 6, "arch_floor_01", "prov_laser_01"),
    ]
    conn.executemany(
        """
        INSERT INTO spatial_elements
            (id, parent_id, element_type, layer, name,
             origin_x, origin_y, origin_z,
             bbox_min_x, bbox_max_x, bbox_min_y, bbox_max_y, bbox_min_z, bbox_max_z,
             rtree_rowid, glb_chunk_key, provenance_id)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        """,
        elements,
    )
    conn.executemany(
        """
        INSERT INTO spatial_bboxes_rtree (id, min_x, max_x, min_y, max_y, min_z, max_z)
        VALUES (?, ?, ?, ?, ?, ?, ?)
        """,
        [(e[14], e[8], e[9], e[10], e[11], e[12], e[13]) for e in elements],
    )

    # 3. Physical assets (both smart & non-smart equipment)
    conn.executemany(
        """
        INSERT INTO physical_assets
            (id, spatial_element_id, room_id, asset_category, name, manufacturer, model_number, install_date, warranty_expires, provenance_id)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        """,
        [
            ("ast_water_heater", "rm_fl01_mech", "rm_fl01_mech", "plumbing", "Heat Pump Water Heater (Cal)", "Rheem", "PROPH50", "2023-05-10", "2033-05-10", "prov_laser_01"),
            ("ast_net_switch", "rm_fl01_mech", "rm_fl01_mech", "networking", "Core PoE Switch (Cal)", "Ubiquiti", "USW-Pro-24-PoE", "2024-01-15", "2026-01-15", "prov_panel_01"),
            ("ast_air_handler", "rm_fl01_mech", "rm_fl01_mech", "hvac", "Heat Pump Air Handler (Cal)", "Mitsubishi", "SVZ-KP24", "2023-05-10", "2033-05-10", "prov_laser_01"),
        ],
    )

    # 4. Authoritative Sentinel device bindings (NO operational state duplicated)
    conn.executemany(
        """
        INSERT INTO device_spatial_bindings
            (sentinel_device_id, room_id, mount_element_id, physical_asset_id, layer, anchor_x, anchor_y, anchor_z, provenance_id)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
        """,
        [
            ("dev_office_temp_01", "rm_fl01_office", "wl_fl01_office_north", None, "environmental", 6.2, 3.85, 1.45, "prov_laser_01"),
            ("dev_office_desk_lamp", "rm_fl01_office", None, None, "electrical", 5.5, 2.0, 0.80, "prov_laser_01"),
            ("dev_core_switch", "rm_fl01_mech", None, "ast_net_switch", "networking", 0.6, 3.5, 1.80, "prov_panel_01"),
            ("dev_office_thermostat", "rm_fl01_office", "wl_fl01_office_north", None, "hvac", 5.0, 3.85, 1.50, "prov_laser_01"),
        ],
    )

    # 5. Infrastructure graph nodes (Electrical + Networking + Plumbing + HVAC)
    conn.executemany(
        """
        INSERT INTO system_nodes
            (id, domain, node_type, label, spatial_element_id, room_id, physical_asset_id, sentinel_device_id, backup_power_protected, provenance_id, properties_json)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        """,
        [
            # Electrical
            ("el_grid", "electrical", "grid_feed", "Utility Grid Service 200A", None, "rm_fl01_mech", None, None, 0, "prov_panel_01", "{}"),
            ("el_pnl_main", "electrical", "panel", "Main Panel 200A", None, "rm_fl01_mech", None, None, 0, "prov_panel_01", '{"amps":200}'),
            ("el_xfer_gen", "electrical", "transfer_switch", "Generator Transfer Subpanel", None, "rm_fl01_mech", None, None, 1, "prov_panel_01", '{"backup_source":"generator"}'),
            ("el_ckt_14_office", "electrical", "circuit", "Breaker 14 - Office Outlets", None, "rm_fl01_mech", None, None, 0, "prov_panel_01", '{"amps":15,"volts":120}'),
            ("el_ckt_02_rack", "electrical", "circuit", "Gen Breaker 2 - Network Rack", None, "rm_fl01_mech", None, None, 1, "prov_panel_01", '{"amps":20,"volts":120}'),
            ("el_out_off_01", "electrical", "outlet", "Office North Duplex Outlet 1", "wl_fl01_office_north", "rm_fl01_office", None, "dev_office_desk_lamp", 0, "prov_laser_01", '{"gfci":false}'),
            ("el_out_off_02", "electrical", "outlet", "Office East Duplex Outlet 2", None, "rm_fl01_office", None, None, 0, "prov_laser_01", '{"gfci":false}'),
            ("el_out_mech_rack", "electrical", "outlet", "Mechanical Rack Dedicated Outlet", None, "rm_fl01_mech", "ast_net_switch", "dev_core_switch", 1, "prov_panel_01", '{"ups_backed":true}'),
            # Networking
            ("net_sw_core_p07", "networking", "net_switch", "USW-Pro-24 Port 7 (PoE+)", None, "rm_fl01_mech", "ast_net_switch", "dev_core_switch", 1, "prov_panel_01", '{"poe_watts":30}'),
            ("net_pp_p07", "networking", "patch_port", "Patch Panel Port P07", None, "rm_fl01_mech", None, None, 1, "prov_panel_01", "{}"),
            ("net_cbl_off_01", "networking", "ethernet_cable", "Cat6A-FL01-OFF-01", None, None, None, None, 1, "prov_inferred_01", '{"category":"Cat6A","length_m":14.5}'),
            ("net_jck_off_01", "networking", "wall_jack", "Office North Wall Jack J01", "wl_fl01_office_north", "rm_fl01_office", None, None, 1, "prov_laser_01", '{"keystone":"blue"}'),
            # Plumbing
            ("pl_src_well", "plumbing", "water_source", "Well Entry Main 1-in PEX", None, "rm_fl01_mech", None, None, 0, "prov_laser_01", "{}"),
            ("pl_vlv_main", "plumbing", "shutoff_valve", "Main House Water Shutoff Ball Valve", None, "rm_fl01_mech", None, None, 0, "prov_laser_01", '{"valve_type":"1in_quarter_turn_ball","access":"waist_height_west_wall"}'),
            ("pl_fix_wh", "plumbing", "plumbing_fixture", "Heat Pump Water Heater Feed", None, "rm_fl01_mech", "ast_water_heater", None, 0, "prov_laser_01", "{}"),
            ("pl_fix_sink", "plumbing", "plumbing_fixture", "Utility Sink Cold/Hot", None, "rm_fl01_mech", None, None, 0, "prov_laser_01", "{}"),
            # HVAC
            ("hvac_ahu_01", "hvac", "air_handler", "Main Floor Air Handler", None, "rm_fl01_mech", "ast_air_handler", None, 0, "prov_laser_01", "{}"),
            ("hvac_zone_main", "hvac", "hvac_zone", "Zone 1 — Ground Floor", None, None, None, None, 0, "prov_panel_01", "{}"),
            ("hvac_tstat_off", "hvac", "thermostat", "Office Smart Thermostat", "wl_fl01_office_north", "rm_fl01_office", None, "dev_office_thermostat", 0, "prov_laser_01", "{}"),
        ],
    )

    # 6. Directed infrastructure edges
    conn.executemany(
        """
        INSERT INTO system_edges (id, domain, edge_type, source_node_id, target_node_id, provenance_id)
        VALUES (?, ?, ?, ?, ?, ?)
        """,
        [
            # Electrical tree
            ("ed_e1", "electrical", "powers", "el_grid", "el_pnl_main", "prov_panel_01"),
            ("ed_e2", "electrical", "powers", "el_pnl_main", "el_ckt_14_office", "prov_panel_01"),
            ("ed_e3", "electrical", "powers", "el_pnl_main", "el_xfer_gen", "prov_panel_01"),
            ("ed_e4", "electrical", "powers", "el_xfer_gen", "el_ckt_02_rack", "prov_panel_01"),
            ("ed_e5", "electrical", "powers", "el_ckt_14_office", "el_out_off_01", "prov_inferred_01"),
            ("ed_e6", "electrical", "powers", "el_ckt_14_office", "el_out_off_02", "prov_inferred_01"),
            ("ed_e7", "electrical", "powers", "el_ckt_02_rack", "el_out_mech_rack", "prov_panel_01"),
            # Networking trace: switch -> patch -> cable -> wall jack
            ("ed_n1", "networking", "patches_to", "net_sw_core_p07", "net_pp_p07", "prov_panel_01"),
            ("ed_n2", "networking", "terminates_at", "net_pp_p07", "net_cbl_off_01", "prov_panel_01"),
            ("ed_n3", "networking", "terminates_at", "net_cbl_off_01", "net_jck_off_01", "prov_inferred_01"),
            # Plumbing tree
            ("ed_p1", "plumbing", "supplies_water", "pl_src_well", "pl_vlv_main", "prov_laser_01"),
            ("ed_p2", "plumbing", "supplies_water", "pl_vlv_main", "pl_fix_wh", "prov_laser_01"),
            ("ed_p3", "plumbing", "supplies_water", "pl_vlv_main", "pl_fix_sink", "prov_laser_01"),
            # HVAC links
            ("ed_h1", "hvac", "serves_zone", "hvac_ahu_01", "hvac_zone_main", "prov_panel_01"),
            ("ed_h2", "hvac", "monitors", "hvac_tstat_off", "hvac_zone_main", "prov_laser_01"),
        ],
    )

    conn.execute(
        "INSERT INTO hvac_zone_rooms (hvac_zone_node_id, room_id, is_primary) VALUES ('hvac_zone_main', 'rm_fl01_office', 1)"
    )

    # 7. Framing photo anchored to office north wall + equipment manual
    conn.executemany(
        """
        INSERT INTO media_documents
            (id, doc_category, title, nas_relative_path, sha256, mime_type, capture_date, camera_x, camera_y, camera_z, look_dir_x, look_dir_y, look_dir_z)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        """,
        [
            (
                "doc_framing_off_n_01",
                "framing_photo",
                "Office North Wall Pre-Drywall Rough-In (Cal)",
                "01_raw/cal/20190722_fl01_office-north-wall_framing_001.jpg",
                "a" * 64,
                "image/jpeg",
                "2019-07-22",
                6.5, 1.5, 1.5, 0.0, 1.0, 0.0,
            ),
            (
                "doc_wh_manual",
                "equipment_manual",
                "Rheem PROPH50 Installation & Service Manual",
                "01_raw/cal/20230510_fl01_water-heater_manual_01.pdf",
                "b" * 64,
                "application/pdf",
                "2023-05-10",
                None, None, None, None, None, None,
            ),
        ],
    )
    conn.executemany(
        "INSERT INTO element_documents (document_id, spatial_element_id, physical_asset_id, relation_type) VALUES (?, ?, ?, ?)",
        [
            ("doc_framing_off_n_01", "wl_fl01_office_north", None, "depicts"),
            ("doc_wh_manual", None, "ast_water_heater", "manual_for"),
        ],
    )

    # 8. Maintenance record for water heater
    conn.execute(
        """
        INSERT INTO maintenance_records
            (id, physical_asset_id, performed_at, maintenance_type, summary, performed_by, cost_usd, next_due_date, document_id)
        VALUES
            ('mnt_wh_01', 'ast_water_heater', '2026-05-12', 'preventive', 'Flushed tank, inspected anode rod, cleaned intake air filter', 'Homeowner', 0.0, '2027-05-12', 'doc_wh_manual')
        """
    )


def run_verification() -> None:
    conn = sqlite3.connect(":memory:")
    conn.row_factory = sqlite3.Row

    # Apply canonical up.sql verbatim
    conn.executescript(UP_SQL.read_text(encoding="utf-8"))
    seed_synthetic_calibration_rig(conn)

    # Query 1: Find all devices in a room
    q1 = conn.execute(
        """
        SELECT d.sentinel_device_id, d.layer, d.anchor_x, d.anchor_y, d.anchor_z, p.verification_tier
        FROM device_spatial_bindings d
        JOIN provenance_records p ON p.id = d.provenance_id
        WHERE d.room_id = 'rm_fl01_office'
        ORDER BY d.sentinel_device_id
        """
    ).fetchall()
    assert [r["sentinel_device_id"] for r in q1] == [
        "dev_office_desk_lamp",
        "dev_office_temp_01",
        "dev_office_thermostat",
    ], f"Q1 failed: {q1}"

    # Query 2: Find every outlet connected to an electrical circuit (with provenance!)
    q2 = conn.execute(
        """
        SELECT n.id, n.label, r.name AS room_name, p.verification_tier AS edge_tier
        FROM system_edges e
        JOIN system_nodes n ON n.id = e.target_node_id
        LEFT JOIN spatial_elements r ON r.id = n.room_id
        JOIN provenance_records p ON p.id = e.provenance_id
        WHERE e.source_node_id = 'el_ckt_14_office'
          AND e.edge_type = 'powers'
          AND n.node_type = 'outlet'
        ORDER BY n.id
        """
    ).fetchall()
    assert [r["id"] for r in q2] == ["el_out_off_01", "el_out_off_02"]
    assert all(r["edge_tier"] == "inferred" for r in q2), "Inferred hidden run must be preserved!"

    # Query 3: Identify the Ethernet cable (and upstream patch/switch) serving a wall jack
    q3 = conn.execute(
        """
        WITH RECURSIVE upstream(node_id, depth) AS (
            SELECT 'net_jck_off_01', 0
            UNION ALL
            SELECT e.source_node_id, u.depth + 1
            FROM system_edges e
            JOIN upstream u ON e.target_node_id = u.node_id
            WHERE e.domain = 'networking'
        )
        SELECT u.depth, n.id, n.node_type, n.label
        FROM upstream u
        JOIN system_nodes n ON n.id = u.node_id
        ORDER BY u.depth ASC
        """
    ).fetchall()
    assert [(r["node_type"], r["id"]) for r in q3] == [
        ("wall_jack", "net_jck_off_01"),
        ("ethernet_cable", "net_cbl_off_01"),
        ("patch_port", "net_pp_p07"),
        ("net_switch", "net_sw_core_p07"),
    ]

    # Query 4: Locate water shutoff valve + downstream affected fixtures
    q4_valve = conn.execute(
        """
        SELECT n.id, n.label, r.name AS room_name, n.properties_json
        FROM system_nodes n
        JOIN spatial_elements r ON r.id = n.room_id
        WHERE n.domain = 'plumbing' AND n.node_type = 'shutoff_valve'
        """
    ).fetchone()
    assert q4_valve["id"] == "pl_vlv_main"
    q4_downstream = conn.execute(
        """
        WITH RECURSIVE downstream(node_id) AS (
            SELECT target_node_id FROM system_edges WHERE source_node_id = 'pl_vlv_main' AND edge_type = 'supplies_water'
            UNION ALL
            SELECT e.target_node_id FROM system_edges e JOIN downstream d ON e.source_node_id = d.node_id WHERE e.edge_type = 'supplies_water'
        )
        SELECT n.id FROM downstream d JOIN system_nodes n ON n.id = d.node_id ORDER BY n.id
        """
    ).fetchall()
    assert [r["id"] for r in q4_downstream] == ["pl_fix_sink", "pl_fix_wh"]

    # Query 5: Identify HVAC zone serving a room + air handler & thermostat
    q5 = conn.execute(
        """
        SELECT z.id AS zone_id, z.label AS zone_label,
               equip.id AS equip_id, equip.node_type AS equip_type
        FROM hvac_zone_rooms hzr
        JOIN system_nodes z ON z.id = hzr.hvac_zone_node_id
        JOIN system_edges e ON e.target_node_id = z.id
        JOIN system_nodes equip ON equip.id = e.source_node_id
        WHERE hzr.room_id = 'rm_fl01_office'
        ORDER BY equip.id
        """
    ).fetchall()
    assert [(r["zone_id"], r["equip_id"]) for r in q5] == [
        ("hvac_zone_main", "hvac_ahu_01"),
        ("hvac_zone_main", "hvac_tstat_off"),
    ]

    # Query 6: Determine which equipment/devices lose power during an outage (WITH generator transfer active)
    q6_with_gen = conn.execute(
        """
        WITH RECURSIVE grid_unprotected(node_id) AS (
            SELECT 'el_grid'
            UNION ALL
            SELECT e.target_node_id
            FROM system_edges e
            JOIN grid_unprotected g ON e.source_node_id = g.node_id
            JOIN system_nodes tgt ON tgt.id = e.target_node_id
            WHERE e.edge_type = 'powers'
              AND tgt.backup_power_protected = 0
        )
        SELECT n.id, n.sentinel_device_id
        FROM grid_unprotected g
        JOIN system_nodes n ON n.id = g.node_id
        WHERE n.node_type = 'outlet'
        ORDER BY n.id
        """
    ).fetchall()
    # Office outlets lose power; generator-backed mechanical rack stays ONLINE!
    assert [r["id"] for r in q6_with_gen] == ["el_out_off_01", "el_out_off_02"]

    # Query 7: Locate construction photographs associated with a particular wall
    q7 = conn.execute(
        """
        SELECT m.id, m.title, m.capture_date, m.camera_x, m.camera_y, m.camera_z
        FROM element_documents ed
        JOIN media_documents m ON m.id = ed.document_id
        WHERE ed.spatial_element_id = 'wl_fl01_office_north'
          AND m.doc_category = 'framing_photo'
        """
    ).fetchall()
    assert len(q7) == 1 and q7[0]["id"] == "doc_framing_off_n_01"

    # Query 8: Find maintenance records for a physical asset
    q8 = conn.execute(
        """
        SELECT mr.id, mr.performed_at, mr.summary, mr.next_due_date, a.name
        FROM maintenance_records mr
        JOIN physical_assets a ON a.id = mr.physical_asset_id
        WHERE mr.physical_asset_id = 'ast_water_heater'
        ORDER BY mr.performed_at DESC
        """
    ).fetchall()
    assert len(q8) == 1 and q8[0]["next_due_date"] == "2027-05-12"

    # Bonus Query 9: 3D R*Tree bounding-box point containment (point at x=6.0, y=2.0, z=1.2 -> inside Office!)
    q_rtree = conn.execute(
        """
        SELECT se.id, se.element_type
        FROM spatial_bboxes_rtree rt
        JOIN spatial_elements se ON se.rtree_rowid = rt.id
        WHERE rt.min_x <= 6.0 AND rt.max_x >= 6.0
          AND rt.min_y <= 2.0 AND rt.max_y >= 2.0
          AND rt.min_z <= 1.2 AND rt.max_z >= 1.2
          AND se.element_type = 'room'
        """
    ).fetchall()
    assert [r["id"] for r in q_rtree] == ["rm_fl01_office"]

    # Verify clean Diesel down.sql rollback
    conn.executescript(DOWN_SQL.read_text(encoding="utf-8"))
    remaining = conn.execute(
        "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'"
    ).fetchall()
    assert remaining == [], f"Tables left behind after down.sql: {remaining}"

    print(
        json.dumps(
            {
                "status": "PASS",
                "checks_verified": [
                    "diesel_up_sql_migration",
                    "q1_devices_in_room",
                    "q2_circuit_outlets_with_provenance",
                    "q3_ethernet_jack_to_switch_trace",
                    "q4_water_shutoff_and_downstream_blast_radius",
                    "q5_hvac_zone_and_equipment",
                    "q6_power_outage_impact_with_generator_exclusion",
                    "q7_wall_framing_photos",
                    "q8_asset_maintenance_history",
                    "q9_sqlite_3d_rtree_spatial_containment",
                    "diesel_down_sql_rollback",
                ],
            },
            indent=2,
        )
    )


if __name__ == "__main__":
    run_verification()
