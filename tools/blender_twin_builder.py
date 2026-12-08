#!/usr/bin/env python3
"""
Sentinel Digital Twin — Headless Blender 4.1+ Architectural & Equipment Builder
==============================================================================
Drives Blender completely headless (`--background --python`) to turn iPhone
RoomPlan / LiDAR scans or an AI-authored `house_spec.json` into:
  1. Clean, archviz-grade per-room `.glb` shells (real wall thickness, doorways,
     windows, trim/baseboards, realistic PBR materials, proper Y-up glTF export)
  2. Detailed, multi-part, origin-centered equipment `.glb` models
  3. A master `house_master.blend` containing the entire house
  4. A ready-to-apply `house_plan.json` for `sentinel-twin --house apply-plan`

Usage:
  # Convert one or more iPhone .scpkg folders into an editable house_spec.json (no Blender needed):
  python3 tools/blender_twin_builder.py roomplan-to-spec \
      --scpkg-dir ~/Library/Application\ Support/Sentinel\ Studio/my-house/incoming_packages \
      --out-spec house_spec.json

  # Build all rooms (.glb), equipment (.glb), house_master.blend, and house_plan.json in Blender 4.1:
  /Applications/Blender.app/Contents/MacOS/Blender --background \
      --python tools/blender_twin_builder.py -- house-from-spec \
      --spec house_spec.json --out-dir blender-out
"""

import argparse
import json
import math
import os
import sys
from pathlib import Path


# ---------------------------------------------------------------------------
# CLI Argument Splitting (Blender passes everything after `--` to script)
# ---------------------------------------------------------------------------
def parse_script_argv():
    argv = sys.argv
    if "--" in argv:
        return argv[argv.index("--") + 1 :]
    return argv[1:]


# ---------------------------------------------------------------------------
# Pure-Python: Apple RoomPlan (.scpkg) -> house_spec.json Converter
# ---------------------------------------------------------------------------
def roomplan_scpkg_to_spec(scpkg_root: Path, out_spec: Path):
    pkg_dirs = []
    if (scpkg_root / "manifest.json").is_file() or (scpkg_root / "roomplan").is_dir():
        pkg_dirs.append(scpkg_root)
    elif scpkg_root.is_dir():
        for child in sorted(scpkg_root.iterdir()):
            if child.is_dir() and (
                child.name.endswith(".scpkg")
                or (child / "manifest.json").is_file()
                or (child / "roomplan" / "room.json").is_file()
            ):
                pkg_dirs.append(child)

    floors = [
        {"id": "fl_basement", "name": "Basement / Lower Level", "elevation_z": -2.7},
        {"id": "fl_main", "name": "Main Floor (Level 1)", "elevation_z": 0.0},
        {"id": "fl_upper", "name": "Upper Floor (Level 2)", "elevation_z": 2.8},
    ]
    rooms = []
    assets = []

    x_cursor = 0.0
    for idx, pdir in enumerate(pkg_dirs):
        manifest = {}
        mpath = pdir / "manifest.json"
        if mpath.is_file():
            try:
                manifest = json.loads(mpath.read_text())
            except Exception:
                pass

        room_name = (
            manifest.get("space_hint")
            or manifest.get("room_name")
            or pdir.stem.replace("_", " ").replace("-", " ").title()
        )
        zone_hint = (manifest.get("zone_hint") or "").lower()
        floor_id = "fl_main"
        floor_z = 0.0
        if "basement" in zone_hint or "lower" in zone_hint or "basement" in room_name.lower():
            floor_id = "fl_basement"
            floor_z = -2.7
        elif "upper" in zone_hint or "second" in zone_hint or "2" in zone_hint or "attic" in zone_hint:
            floor_id = "fl_upper"
            floor_z = 2.8

        slug = "".join(c.lower() if c.isalnum() else "_" for c in room_name).strip("_") or f"room_{idx+1}"
        room_id = f"rm_{slug}_{idx+1}"

        # Parse RoomPlan room.json if present for real metric wall bounds & openings
        rp_path = pdir / "roomplan" / "room.json"
        min_x, max_x = 0.0, 4.4
        min_y, max_y = 0.0, 3.6
        ceil_h = 2.55
        openings = []

        if rp_path.is_file():
            try:
                rp = json.loads(rp_path.read_text())
                xs, ys, hs = [], [], []
                for w in rp.get("walls", []):
                    t = w.get("transform") or []
                    d = w.get("dimensions") or [2.0, 2.5, 0.14]
                    if len(t) == 16:
                        # ARKit Y-up column-major translation -> Building Z-up: bx=tx, by=-tz
                        tx, ty, tz = float(t[12]), float(t[13]), float(t[14])
                        half_w = float(d[0]) * 0.5
                        xs.extend([tx - half_w, tx + half_w])
                        ys.extend([-tz - half_w, -tz + half_w])
                        hs.append(float(d[1]))
                if xs and ys:
                    w_span = max(2.0, max(xs) - min(xs))
                    d_span = max(2.0, max(ys) - min(ys))
                    min_x, max_x = x_cursor, x_cursor + round(w_span, 2)
                    min_y, max_y = 0.0, round(d_span, 2)
                    if hs:
                        ceil_h = round(max(2.2, min(4.0, sum(hs) / len(hs))), 2)
                for door in rp.get("doors", []):
                    d = door.get("dimensions") or [0.85, 2.05, 0.15]
                    openings.append({
                        "kind": "door",
                        "wall": "south",
                        "offset_m": round((max_x - min_x) * 0.5, 2),
                        "width_m": round(float(d[0]), 2),
                        "height_m": round(float(d[1]), 2),
                        "sill_m": 0.0,
                    })
                for win in rp.get("windows", []):
                    d = win.get("dimensions") or [1.1, 1.2, 0.15]
                    openings.append({
                        "kind": "window",
                        "wall": "east",
                        "offset_m": round((max_y - min_y) * 0.5, 2),
                        "width_m": round(float(d[0]), 2),
                        "height_m": round(float(d[1]), 2),
                        "sill_m": 0.95,
                    })
            except Exception:
                pass
        else:
            min_x, max_x = x_cursor, x_cursor + 4.4

        floor_mat = "concrete" if ("mech" in slug or "garage" in slug or "basement" in slug or "utility" in slug) else "hardwood_oak"
        wall_mat = "cmu_block" if ("mech" in slug or "basement" in slug) else "drywall_warm"

        rooms.append({
            "id": room_id,
            "name": room_name,
            "floor_id": floor_id,
            "source_scpkg": str(pdir),
            "bounds_min": [round(min_x, 3), round(min_y, 3), floor_z],
            "bounds_max": [round(max_x, 3), round(max_y, 3), round(floor_z + ceil_h, 3)],
            "wall_thickness_m": 0.14,
            "floor_material": floor_mat,
            "wall_material": wall_mat,
            "openings": openings[:4],
        })

        # Lift manual annotations from iPhone into initial asset placements
        ann_path = pdir / "annotations" / "manual_annotations.json"
        if ann_path.is_file():
            try:
                anns = json.loads(ann_path.read_text())
                if isinstance(anns, dict):
                    anns = anns.get("annotations", [])
                for ai, ann in enumerate(anns):
                    cls = ann.get("equipment_class") or ann.get("category") or "electrical_panel"
                    label = ann.get("label") or ann.get("name") or cls.replace("_", " ").title()
                    pos = ann.get("position_arkit") or ann.get("position") or [0.5, 1.0, -0.5]
                    bx = round(min_x + max(0.25, min(max_x - min_x - 0.25, float(pos[0]) + (max_x - min_x) * 0.5)), 2)
                    by = round(min_y + max(0.25, min(max_y - min_y - 0.25, -float(pos[2]) + (max_y - min_y) * 0.5)), 2)
                    bz = round(floor_z + max(0.35, min(ceil_h - 0.3, float(pos[1]))), 2)
                    assets.append({
                        "id": f"ast_{slug}_{ai+1}",
                        "equipment_class": cls,
                        "name": label,
                        "room_id": room_id,
                        "center": [bx, by, bz],
                        "yaw_deg": 0.0,
                        "notes": ann.get("notes"),
                    })
            except Exception:
                pass

        x_cursor = round(max_x + 0.14, 2)

    spec = {
        "schema_version": "1.0",
        "floors": floors,
        "rooms": rooms,
        "assets": assets,
        "routes": [],
    }
    out_spec.parent.mkdir(parents=True, exist_ok=True)
    out_spec.write_text(json.dumps(spec, indent=2) + "\n")
    print(json.dumps({"ok": True, "rooms_extracted": len(rooms), "assets_extracted": len(assets), "out_spec": str(out_spec)}, indent=2))


# ---------------------------------------------------------------------------
# Blender 4.1+ PBR Material & Geometry Helpers
# ---------------------------------------------------------------------------
def build_house_in_blender(spec_path: Path, out_dir: Path, render_preview_path: str | None = None):
    import bpy
    import bmesh
    from mathutils import Vector

    spec = json.loads(spec_path.read_text())
    out_dir.mkdir(parents=True, exist_ok=True)
    rooms_out = out_dir / "rooms"
    models_out = out_dir / "models"
    rooms_out.mkdir(parents=True, exist_ok=True)
    models_out.mkdir(parents=True, exist_ok=True)

    # Clean empty Blender scene
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    scene.unit_settings.system = "METRIC"
    scene.unit_settings.scale_length = 1.0

    # Shared PBR Material Cache (Blender 4.1 Principled BSDF compatible)
    mat_cache = {}

    def get_mat(name, base_rgba, metallic=0.0, roughness=0.55, emission_rgba=None, emission_strength=0.0, alpha=1.0):
        if name in mat_cache:
            return mat_cache[name]
        mat = bpy.data.materials.new(name=name)
        mat.use_nodes = True
        nodes = mat.node_tree.nodes
        bsdf = nodes.get("Principled BSDF")
        bsdf.inputs["Base Color"].default_value = base_rgba
        bsdf.inputs["Metallic"].default_value = metallic
        bsdf.inputs["Roughness"].default_value = roughness
        if alpha < 0.99:
            bsdf.inputs["Alpha"].default_value = alpha
            mat.blend_method = "BLEND"
        if emission_rgba is not None and emission_strength > 0.0:
            if "Emission Color" in bsdf.inputs:
                bsdf.inputs["Emission Color"].default_value = emission_rgba
            if "Emission Strength" in bsdf.inputs:
                bsdf.inputs["Emission Strength"].default_value = emission_strength
        mat_cache[name] = mat
        return mat

    # Architectural & Industrial PBR Palette
    MAT_SPECS = {
        "concrete":       ((0.36, 0.36, 0.35, 1.0), 0.0, 0.88),
        "epoxy_garage":   ((0.30, 0.32, 0.34, 1.0), 0.05, 0.38),
        "hardwood_oak":   ((0.46, 0.33, 0.21, 1.0), 0.0, 0.45),
        "tile_slate":     ((0.24, 0.26, 0.28, 1.0), 0.05, 0.42),
        "carpet_warm":    ((0.42, 0.39, 0.35, 1.0), 0.0, 0.94),
        "drywall_warm":   ((0.76, 0.74, 0.69, 1.0), 0.0, 0.84),
        "plaster_white":  ((0.84, 0.83, 0.80, 1.0), 0.0, 0.78),
        "cmu_block":      ((0.52, 0.51, 0.49, 1.0), 0.0, 0.90),
        "panel_wood":     ((0.40, 0.29, 0.19, 1.0), 0.0, 0.55),
        "trim_white":     ((0.86, 0.85, 0.82, 1.0), 0.0, 0.42),
        "steel_gray":     ((0.44, 0.47, 0.50, 1.0), 0.78, 0.34),
        "steel_dark":     ((0.14, 0.16, 0.18, 1.0), 0.75, 0.38),
        "enamel_white":   ((0.86, 0.87, 0.89, 1.0), 0.12, 0.26),
        "enamel_navy":    ((0.13, 0.22, 0.34, 1.0), 0.25, 0.32),
        "galvanized":     ((0.64, 0.66, 0.68, 1.0), 0.85, 0.36),
        "copper":         ((0.78, 0.42, 0.24, 1.0), 0.92, 0.24),
        "brass":          ((0.76, 0.60, 0.22, 1.0), 0.90, 0.26),
        "pvc_white":      ((0.85, 0.85, 0.84, 1.0), 0.0, 0.35),
        "plastic_black":  ((0.08, 0.08, 0.09, 1.0), 0.05, 0.45),
        "valve_red":      ((0.75, 0.12, 0.12, 1.0), 0.10, 0.32),
        "valve_blue":     ((0.12, 0.38, 0.76, 1.0), 0.10, 0.32),
        "warning_yellow": ((0.88, 0.66, 0.10, 1.0), 0.05, 0.38),
        "glass_clear":    ((0.68, 0.82, 0.90, 1.0), 0.05, 0.08),
    }

    def mat_named(key):
        rgba, met, rgh = MAT_SPECS.get(key, ((0.6, 0.6, 0.6, 1.0), 0.0, 0.6))
        alpha = 0.28 if key == "glass_clear" else 1.0
        return get_mat(f"mat_{key}", rgba, metallic=met, roughness=rgh, alpha=alpha)

    def mat_led(name, rgba):
        return get_mat(f"mat_led_{name}", rgba, metallic=0.0, roughness=0.2, emission_rgba=rgba, emission_strength=3.5)

    def make_box(name, center, size, mat, coll, bevel=0.0):
        mesh = bpy.data.meshes.new(name)
        bm = bmesh.new()
        bmesh.ops.create_cube(bm, size=1.0)
        sx, sy, sz = size
        bmesh.ops.scale(bm, vec=(sx, sy, sz), verts=bm.verts)
        if bevel > 0.0 and min(sx, sy, sz) > bevel * 2.5:
            bmesh.ops.bevel(bm, geom=bm.edges[:], offset=bevel, segments=2, affect="EDGES", clamp_overlap=True)
        bm.to_mesh(mesh)
        bm.free()
        obj = bpy.data.objects.new(name, mesh)
        obj.location = Vector(center)
        obj.data.materials.append(mat)
        coll.objects.link(obj)
        return obj

    def make_cylinder(name, center, radius, depth, mat, coll, segments=28, rot_xyz=(0.0, 0.0, 0.0)):
        mesh = bpy.data.meshes.new(name)
        bm = bmesh.new()
        bmesh.ops.create_cone(
            bm, cap_ends=True, cap_tris=False, segments=segments,
            radius1=radius, radius2=radius, depth=depth
        )
        bm.to_mesh(mesh)
        bm.free()
        obj = bpy.data.objects.new(name, mesh)
        obj.location = Vector(center)
        obj.rotation_euler = rot_xyz
        obj.data.materials.append(mat)
        coll.objects.link(obj)
        return obj

    def export_collection_glb(coll, out_glb: Path):
        bpy.ops.object.select_all(action="DESELECT")
        objs = list(coll.objects)
        if not objs:
            return
        for o in objs:
            o.select_set(True)
        bpy.context.view_layer.objects.active = objs[0]
        bpy.ops.export_scene.gltf(
            filepath=str(out_glb),
            export_format="GLB",
            use_selection=True,
            export_yup=True,
            export_apply=True,
            export_materials="EXPORT",
            export_normals=True,
        )

    def apply_opening_boolean(wall_obj, cutout_box):
        mod = wall_obj.modifiers.new(name="OpeningCut", type="BOOLEAN")
        mod.operation = "DIFFERENCE"
        mod.solver = "EXACT"
        mod.object = cutout_box
        bpy.ops.object.select_all(action="DESELECT")
        wall_obj.select_set(True)
        bpy.context.view_layer.objects.active = wall_obj
        bpy.ops.object.modifier_apply(modifier=mod.name)
        bpy.data.objects.remove(cutout_box, do_unlink=True)

    # -----------------------------------------------------------------------
    # 1. Build Architectural Room Shells
    # -----------------------------------------------------------------------
    plan_rooms = []
    for rm in spec.get("rooms", []):
        rid = rm["id"]
        rname = rm.get("name", rid)
        bmin = rm.get("bounds_min", [0.0, 0.0, 0.0])
        bmax = rm.get("bounds_max", [4.4, 3.6, 2.55])
        x0, y0, z0 = float(bmin[0]), float(bmin[1]), float(bmin[2])
        x1, y1, z1 = float(bmax[0]), float(bmax[1]), float(bmax[2])
        w = max(0.6, x1 - x0)
        d = max(0.6, y1 - y0)
        h = max(1.8, z1 - z0)
        cx = (x0 + x1) * 0.5
        cy = (y0 + y1) * 0.5
        wt = float(rm.get("wall_thickness_m", 0.14))

        coll = bpy.data.collections.new(f"Room_{rid}")
        scene.collection.children.link(coll)

        floor_mat = mat_named(rm.get("floor_material", "concrete"))
        wall_mat = mat_named(rm.get("wall_material", "drywall_warm"))
        trim_mat = mat_named("trim_white")
        glass_mat = mat_named("glass_clear")

        # Floor slab (top surface flush at z0)
        slab_t = 0.12
        make_box(f"{rid}_floor", (cx, cy, z0 - slab_t * 0.5), (w + wt * 2.0, d + wt * 2.0, slab_t), floor_mat, coll)

        # 4 Perimeter Walls (outer faces offset by wall_thickness so interior stays exact [x0..x1, y0..y1])
        # Optional `skip_walls: ["west", ...]` prevents duplicate coplanar walls between adjacent rooms!
        skip = {s.lower() for s in rm.get("skip_walls", [])}
        walls = {}
        if "north" not in skip:
            walls["north"] = make_box(f"{rid}_wall_north", (cx, y1 + wt * 0.5, z0 + h * 0.5), (w + wt * 2.0, wt, h), wall_mat, coll)
        if "south" not in skip:
            walls["south"] = make_box(f"{rid}_wall_south", (cx, y0 - wt * 0.5, z0 + h * 0.5), (w + wt * 2.0, wt, h), wall_mat, coll)
        if "west" not in skip:
            walls["west"] = make_box(f"{rid}_wall_west", (x0 - wt * 0.5, cy, z0 + h * 0.5), (wt, d, h), wall_mat, coll)
        if "east" not in skip:
            walls["east"] = make_box(f"{rid}_wall_east", (x1 + wt * 0.5, cy, z0 + h * 0.5), (wt, d, h), wall_mat, coll)

        # Cut realistic doorways & windows with trim frames
        for oi, op in enumerate(rm.get("openings", [])):
            side = op.get("wall", "south").lower()
            if side not in walls:
                continue
            kind = op.get("kind", "door")
            ow = float(op.get("width_m", 0.86 if kind == "door" else 1.15))
            oh = float(op.get("height_m", 2.05 if kind == "door" else 1.20))
            sill = float(op.get("sill_m", 0.0 if kind == "door" else 0.92))
            off = float(op.get("offset_m", (w if side in ("north", "south") else d) * 0.5))

            if side in ("north", "south"):
                ox = max(x0 + ow * 0.5 + 0.15, min(x1 - ow * 0.5 - 0.15, x0 + off))
                oy = (y1 + wt * 0.5) if side == "north" else (y0 - wt * 0.5)
                cut_sz = (ow, wt + 0.12, oh)
                frame_l = (ox - ow * 0.5, oy, z0 + sill + oh * 0.5)
                frame_r = (ox + ow * 0.5, oy, z0 + sill + oh * 0.5)
                frame_t = (ox, oy, z0 + sill + oh)
                jamb_sz = (0.045, wt + 0.03, oh)
                head_sz = (ow + 0.09, wt + 0.03, 0.05)
                glass_sz = (ow - 0.06, 0.015, oh - 0.06)
            else:
                ox = (x1 + wt * 0.5) if side == "east" else (x0 - wt * 0.5)
                oy = max(y0 + ow * 0.5 + 0.15, min(y1 - ow * 0.5 - 0.15, y0 + off))
                cut_sz = (wt + 0.12, ow, oh)
                frame_l = (ox, oy - ow * 0.5, z0 + sill + oh * 0.5)
                frame_r = (ox, oy + ow * 0.5, z0 + sill + oh * 0.5)
                frame_t = (ox, oy, z0 + sill + oh)
                jamb_sz = (wt + 0.03, 0.045, oh)
                head_sz = (wt + 0.03, ow + 0.09, 0.05)
                glass_sz = (0.015, ow - 0.06, oh - 0.06)

            oz = z0 + sill + oh * 0.5
            cut = make_box(f"{rid}_cut_{oi}", (ox, oy, oz), cut_sz, trim_mat, coll)
            apply_opening_boolean(walls[side], cut)

            # Door / Window trim jambs + header (+ glass pane for windows)
            make_box(f"{rid}_jambL_{oi}", frame_l, jamb_sz, trim_mat, coll)
            make_box(f"{rid}_jambR_{oi}", frame_r, jamb_sz, trim_mat, coll)
            make_box(f"{rid}_head_{oi}", frame_t, head_sz, trim_mat, coll)
            if kind == "window":
                make_box(f"{rid}_sill_{oi}", (ox, oy, z0 + sill), head_sz, trim_mat, coll)
                make_box(f"{rid}_glass_{oi}", (ox, oy, oz), glass_sz, glass_mat, coll)

        # Clean interior baseboards
        bb_h, bb_t = 0.095, 0.016
        make_box(f"{rid}_bb_n", (cx, y1 - bb_t * 0.5, z0 + bb_h * 0.5), (w, bb_t, bb_h), trim_mat, coll)
        make_box(f"{rid}_bb_s", (cx, y0 + bb_t * 0.5, z0 + bb_h * 0.5), (w, bb_t, bb_h), trim_mat, coll)
        make_box(f"{rid}_bb_w", (x0 + bb_t * 0.5, cy, z0 + bb_h * 0.5), (bb_t, d, bb_h), trim_mat, coll)
        make_box(f"{rid}_bb_e", (x1 - bb_t * 0.5, cy, z0 + bb_h * 0.5), (bb_t, d, bb_h), trim_mat, coll)

        glb_out = rooms_out / f"{rid}.glb"
        export_collection_glb(coll, glb_out)

        plan_rooms.append({
            "id": rid,
            "name": rname,
            "floor_id": rm.get("floor_id"),
            "glb_path": str(glb_out.resolve()),
            "bounds_min": [x0, y0, z0],
            "bounds_max": [x1, y1, z1],
            "description": rm.get("description") or f"Blender archviz shell ({w:.2f}m x {d:.2f}m x {h:.2f}m)",
        })

    # -----------------------------------------------------------------------
    # 2. Build Multi-Part Realistic Equipment Models (Origin-Centered Local!)
    # -----------------------------------------------------------------------
    DEFAULT_SIZES = {
        "electrical_panel": [0.16, 0.42, 0.88],
        "subpanel":         [0.14, 0.36, 0.62],
        "transfer_switch":  [0.18, 0.36, 0.52],
        "water_heater":     [0.62, 0.62, 1.62],
        "shutoff_valve":    [0.18, 0.14, 0.22],
        "hvac_air_handler": [0.64, 0.58, 1.56],
        "furnace":          [0.62, 0.72, 1.38],
        "heat_pump":        [0.88, 0.88, 0.96],
        "network_rack":     [0.60, 0.58, 0.72],
        "ups_battery":      [0.44, 0.48, 0.24],
        "sump_pump":        [0.54, 0.54, 0.62],
        "water_softener":   [0.44, 0.44, 1.32],
        "security_camera":  [0.14, 0.14, 0.14],
        "washer":           [0.68, 0.74, 0.98],
        "dryer":            [0.68, 0.74, 0.98],
        "refrigerator":     [0.90, 0.82, 1.78],
        "ev_charger":       [0.16, 0.26, 0.38],
    }

    def build_equipment_geometry(aid, eq_class, sz, coll):
        sx, sy, sz_h = float(sz[0]), float(sz[1]), float(sz[2])
        steel = mat_named("steel_gray")
        dark = mat_named("steel_dark")
        enamel = mat_named("enamel_white")
        navy = mat_named("enamel_navy")
        galv = mat_named("galvanized")
        copper = mat_named("copper")
        brass = mat_named("brass")
        pvc = mat_named("pvc_white")
        black = mat_named("plastic_black")
        red = mat_named("valve_red")
        blue = mat_named("valve_blue")
        yellow = mat_named("warning_yellow")
        led_g = mat_led("green", (0.15, 0.95, 0.35, 1.0))
        led_b = mat_led("cyan", (0.15, 0.75, 1.0, 1.0))

        if eq_class in ("electrical_panel", "subpanel", "transfer_switch"):
            # Flush steel NEMA enclosure + recessed front door + handle + warning decal + top conduit hubs
            make_box(f"{aid}_box", (0.0, 0.0, 0.0), (sx * 0.88, sy, sz_h), steel, coll, bevel=0.008)
            make_box(f"{aid}_door", (sx * 0.46, 0.0, 0.0), (sx * 0.12, sy * 0.90, sz_h * 0.92), dark if eq_class == "transfer_switch" else steel, coll, bevel=0.005)
            make_box(f"{aid}_latch", (sx * 0.53, sy * 0.34, 0.0), (0.02, 0.03, 0.10), black, coll)
            make_box(f"{aid}_label", (sx * 0.53, 0.0, sz_h * 0.28), (0.008, sy * 0.36, 0.06), yellow, coll)
            for ci, cy_off in enumerate((-sy * 0.24, 0.0, sy * 0.24)):
                make_cylinder(f"{aid}_conduit_{ci}", (0.0, cy_off, sz_h * 0.5 + 0.06), 0.018, 0.12, galv, coll)

        elif eq_class in ("water_heater", "water_softener"):
            # Tall insulated steel tank + top dome/control + hot/cold copper risers + thermostat + drip pan
            rad = min(sx, sy) * 0.47
            body_h = sz_h * 0.84
            make_cylinder(f"{aid}_pan", (0.0, 0.0, -sz_h * 0.5 + 0.03), rad * 1.07, 0.06, galv, coll)
            make_cylinder(f"{aid}_tank", (0.0, 0.0, -sz_h * 0.04), rad, body_h, enamel if eq_class == "water_heater" else navy, coll, segments=36)
            make_cylinder(f"{aid}_topcap", (0.0, 0.0, sz_h * 0.40), rad * 0.96, sz_h * 0.12, dark, coll, segments=32)
            # Hot (red) and Cold (blue) vertical copper nipples
            make_cylinder(f"{aid}_hot", (0.0, -rad * 0.36, sz_h * 0.48), 0.014, 0.18, copper, coll)
            make_cylinder(f"{aid}_cold", (0.0, rad * 0.36, sz_h * 0.48), 0.014, 0.18, copper, coll)
            make_cylinder(f"{aid}_hot_ring", (0.0, -rad * 0.36, sz_h * 0.46), 0.022, 0.02, red, coll)
            make_cylinder(f"{aid}_cold_ring", (0.0, rad * 0.36, sz_h * 0.46), 0.022, 0.02, blue, coll)
            # Front LCD / control panel
            make_box(f"{aid}_ctrl", (rad * 0.96, 0.0, sz_h * 0.18), (0.04, 0.16, 0.18), dark, coll, bevel=0.004)
            make_box(f"{aid}_screen", (rad * 0.99, 0.0, sz_h * 0.20), (0.01, 0.10, 0.06), led_b, coll)

        elif eq_class in ("hvac_air_handler", "furnace"):
            # Multi-section air handler cabinet + filter access door + upper supply plenum + side return boot
            cab_h = sz_h * 0.72
            plen_h = sz_h * 0.28
            make_box(f"{aid}_cabinet", (0.0, 0.0, -sz_h * 0.5 + cab_h * 0.5), (sx, sy, cab_h), steel, coll, bevel=0.012)
            make_box(f"{aid}_door_top", (sx * 0.505, 0.0, -sz_h * 0.5 + cab_h * 0.72), (0.02, sy * 0.88, cab_h * 0.44), dark, coll, bevel=0.005)
            make_box(f"{aid}_door_bot", (sx * 0.505, 0.0, -sz_h * 0.5 + cab_h * 0.24), (0.02, sy * 0.88, cab_h * 0.38), galv, coll, bevel=0.005)
            make_box(f"{aid}_plenum", (0.0, 0.0, sz_h * 0.5 - plen_h * 0.5), (sx * 0.86, sy * 0.86, plen_h), galv, coll, bevel=0.006)
            make_box(f"{aid}_filter_slot", (sx * 0.51, 0.0, -sz_h * 0.5 + cab_h * 0.48), (0.025, sy * 0.82, 0.05), yellow, coll)

        elif eq_class == "shutoff_valve":
            # Copper pipe section + brass ball valve body + quarter-turn red lever handle
            make_cylinder(f"{aid}_pipe", (0.0, 0.0, 0.0), 0.018, sz_h, copper, coll)
            make_cylinder(f"{aid}_body", (0.0, 0.0, 0.0), 0.032, 0.08, brass, coll)
            make_cylinder(f"{aid}_stem", (0.032, 0.0, 0.0), 0.010, 0.04, brass, coll, rot_xyz=(0.0, math.pi * 0.5, 0.0))
            make_box(f"{aid}_lever", (0.055, 0.045, 0.0), (0.015, 0.12, 0.024), red, coll, bevel=0.004)

        elif eq_class in ("network_rack", "ups_battery"):
            # Wall/floor 19-inch rack cabinet + dark glass door + 4 rack-mount 1U/2U chassis + status LEDs
            make_box(f"{aid}_frame", (0.0, 0.0, 0.0), (sx, sy, sz_h), dark, coll, bevel=0.008)
            slots = 5 if eq_class == "network_rack" else 2
            for si in range(slots):
                uz = -sz_h * 0.36 + (si / max(1, slots - 1)) * (sz_h * 0.72) if slots > 1 else 0.0
                make_box(f"{aid}_u_{si}", (sx * 0.04, 0.0, uz), (sx * 0.94, sy * 0.88, sz_h * 0.11), steel if si % 2 == 0 else black, coll)
                make_box(f"{aid}_led_{si}", (sx * 0.515, -sy * 0.34, uz), (0.008, 0.02, 0.014), led_g if si % 2 == 0 else led_b, coll)

        elif eq_class == "sump_pump":
            # Sealed sump basin lid + PVC discharge riser + check valve + battery backup box
            rad = min(sx, sy) * 0.48
            make_cylinder(f"{aid}_crock", (0.0, 0.0, -sz_h * 0.5 + 0.05), rad, 0.10, black, coll, segments=32)
            make_cylinder(f"{aid}_riser", (-rad * 0.25, 0.0, 0.0), 0.026, sz_h * 0.96, pvc, coll)
            make_cylinder(f"{aid}_checkvalve", (-rad * 0.25, 0.0, 0.08), 0.038, 0.12, black, coll)
            make_box(f"{aid}_battery", (rad * 0.30, 0.0, -sz_h * 0.5 + 0.16), (0.20, 0.26, 0.22), dark, coll, bevel=0.006)
            make_box(f"{aid}_bat_led", (rad * 0.30 + 0.102, 0.0, -sz_h * 0.5 + 0.22), (0.008, 0.04, 0.015), led_g, coll)

        elif eq_class == "security_camera":
            make_cylinder(f"{aid}_base", (0.0, 0.0, sz_h * 0.35), sx * 0.42, sz_h * 0.28, enamel, coll)
            make_cylinder(f"{aid}_dome", (0.0, 0.0, 0.0), sx * 0.34, sz_h * 0.48, dark, coll)
            make_cylinder(f"{aid}_lens", (sx * 0.26, 0.0, -0.01), sx * 0.14, 0.04, black, coll, rot_xyz=(0.0, math.pi * 0.5, 0.0))

        else:
            # Clean beveled modern appliance / equipment chassis
            make_box(f"{aid}_body", (0.0, 0.0, 0.0), (sx, sy, sz_h), enamel, coll, bevel=0.014)
            make_box(f"{aid}_panel", (sx * 0.502, 0.0, sz_h * 0.36), (0.014, sy * 0.84, sz_h * 0.12), dark, coll, bevel=0.004)
            make_box(f"{aid}_led", (sx * 0.512, sy * 0.24, sz_h * 0.36), (0.008, 0.04, 0.016), led_b, coll)

    plan_assets = []
    for ast in spec.get("assets", []):
        aid = ast["id"]
        eq_class = ast.get("equipment_class", "electrical_panel")
        sz = ast.get("size") or DEFAULT_SIZES.get(eq_class, [0.50, 0.40, 0.70])
        center = ast.get("center", [1.0, 1.0, float(sz[2]) * 0.5])
        yaw_deg = float(ast.get("yaw_deg", 0.0))

        # Build local origin-centered model for standalone `.glb` export
        local_coll = bpy.data.collections.new(f"Asset_{aid}")
        scene.collection.children.link(local_coll)
        build_equipment_geometry(aid, eq_class, sz, local_coll)

        glb_out = models_out / f"{aid}.glb"
        export_collection_glb(local_coll, glb_out)

        # Now place the collection objects at their real world house pose inside house_master.blend!
        parent_empty = bpy.data.objects.new(f"Rig_{aid}", None)
        parent_empty.location = Vector((float(center[0]), float(center[1]), float(center[2])))
        parent_empty.rotation_euler = (0.0, 0.0, math.radians(yaw_deg))
        local_coll.objects.link(parent_empty)
        for obj in list(local_coll.objects):
            if obj != parent_empty:
                obj.parent = parent_empty

        entry = {
            "id": aid,
            "equipment_class": eq_class,
            "name": ast.get("name", aid),
            "room_id": ast.get("room_id"),
            "center": [float(center[0]), float(center[1]), float(center[2])],
            "size": [float(sz[0]), float(sz[1]), float(sz[2])],
            "yaw_deg": yaw_deg,
            "mount_type": ast.get("mount_type"),
            "manufacturer": ast.get("manufacturer"),
            "model_number": ast.get("model_number"),
            "serial_number": ast.get("serial_number"),
            "install_date": ast.get("install_date"),
            "warranty_expires": ast.get("warranty_expires"),
            "backup_power_protected": ast.get("backup_power_protected"),
            "glb_path": str(glb_out.resolve()),
            "specs": ast.get("specs"),
            "parts": ast.get("parts", []),
            "maintenance": ast.get("maintenance", []),
        }
        plan_assets.append(entry)

    # Save master Blender file for optional future edits or Cycles renders
    master_blend = out_dir / "house_master.blend"
    bpy.ops.wm.save_as_mainfile(filepath=str(master_blend))

    # Emit ready-to-apply `house_plan.json` for `sentinel-twin apply-plan`
    house_plan = {
        "floors": spec.get("floors", []),
        "rooms": plan_rooms,
        "assets": plan_assets,
        "routes": spec.get("routes", []),
    }
    plan_path = out_dir / "house_plan.json"
    plan_path.write_text(json.dumps(house_plan, indent=2) + "\n")

    print(json.dumps({
        "ok": True,
        "blender_version": bpy.app.version_string,
        "master_blend": str(master_blend.resolve()),
        "house_plan_json": str(plan_path.resolve()),
        "rooms_built": len(plan_rooms),
        "assets_built": len(plan_assets),
    }, indent=2))


def main():
    parser = argparse.ArgumentParser(description="Sentinel Headless Blender 4.1+ Twin Builder")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_rp = sub.add_parser("roomplan-to-spec", help="Convert iPhone .scpkg RoomPlan scans to house_spec.json")
    p_rp.add_argument("--scpkg-dir", required=True)
    p_rp.add_argument("--out-spec", required=True)

    p_hs = sub.add_parser("house-from-spec", help="Generate Blender rooms (.glb), equipment (.glb), .blend, and house_plan.json")
    p_hs.add_argument("--spec", required=True)
    p_hs.add_argument("--out-dir", required=True)

    args = parser.parse_args(parse_script_argv())
    if args.cmd == "roomplan-to-spec":
        roomplan_scpkg_to_spec(Path(args.scpkg_dir).expanduser(), Path(args.out_spec).expanduser())
    elif args.cmd == "house-from-spec":
        build_house_in_blender(Path(args.spec).expanduser(), Path(args.out_dir).expanduser())


if __name__ == "__main__":
    main()
