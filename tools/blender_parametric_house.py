#!/usr/bin/env python3
"""
Sentinel Digital Twin — Universal Parametric House Shell Builder (Headless Blender 4.1)

Takes ANY house_spec.json (from Apple RoomPlan StructureBuilder, 2D Blueprint Wall Tracer,
or manual room definitions) and builds crisp architectural PBR .glb layers:
  - Interior architectural shell (smooth drywall, cut door/window openings, floors, trim)
  - Exterior shell (lap siding, window glass, gabled roof with overhang)
  - Structural framing layer (16" OC 2x6 studs, plates, floor joists)

Usage:
  Blender --background --python tools/blender_parametric_house.py -- spec.json out_dir/
"""
import json
import math
import os
import sys

import bpy
import bmesh
from mathutils import Vector, Matrix


def clear_scene():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def make_mat(name, rgba, roughness=0.72, metallic=0.0):
    if name in bpy.data.materials:
        return bpy.data.materials[name]
    m = bpy.data.materials.new(name=name)
    m.use_nodes = True
    bsdf = m.node_tree.nodes.get("Principled BSDF")
    if bsdf:
        bsdf.inputs["Base Color"].default_value = rgba
        bsdf.inputs["Roughness"].default_value = roughness
        bsdf.inputs["Metallic"].default_value = metallic
    return m


def add_box_mesh(bm, center, size, rot_z=0.0):
    m = Matrix.Translation(center) @ Matrix.Rotation(rot_z, 4, "Z") @ Matrix.Diagonal((size[0], size[1], size[2], 1.0))
    bmesh.ops.create_cube(bm, size=1.0, matrix=m)


def build_wall_segments_with_openings(bm, x0, y0, x1, y1, z_base, height, thickness, openings):
    dx = x1 - x0
    dy = y1 - y0
    length = math.hypot(dx, dy)
    if length < 0.05:
        return
    angle = math.atan2(dy, dx)
    ux, uy = dx / length, dy / length

    # Sort openings along wall axis [offset_m, offset_m + width_m]
    clean_ops = []
    for op in openings or []:
        w = max(0.3, min(length - 0.1, float(op.get("width_m", 0.9))))
        off = max(0.05, min(length - w - 0.05, float(op.get("offset_m", length * 0.5 - w * 0.5))))
        sill = max(0.0, float(op.get("sill_z", 0.0 if op.get("kind") == "door" else 0.9)))
        oh = max(0.4, min(height - sill - 0.05, float(op.get("height_m", 2.1 if op.get("kind") == "door" else 1.2))))
        clean_ops.append((off, off + w, sill, sill + oh, op.get("kind", "door")))
    clean_ops.sort(key=lambda o: o[0])

    def add_span(s0, s1, zb, zt):
        if s1 - s0 < 0.02 or zt - zb < 0.02:
            return
        mid = 0.5 * (s0 + s1)
        cx = x0 + ux * mid
        cy = y0 + uy * mid
        cz = z_base + 0.5 * (zb + zt)
        add_box_mesh(bm, Vector((cx, cy, cz)), (s1 - s0, thickness, zt - zb), angle)

    cursor = 0.0
    for s0, s1, sill, top, _kind in clean_ops:
        if s0 > cursor:
            add_span(cursor, s0, 0.0, height)
        # Below opening (window sill wall)
        if sill > 0.02:
            add_span(s0, s1, 0.0, sill)
        # Header above opening
        if top < height - 0.02:
            add_span(s0, s1, top, height)
        cursor = max(cursor, s1)
    if cursor < length:
        add_span(cursor, length, 0.0, height)


def create_obj_from_bmesh(name, bm, mat):
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.collection.objects.link(obj)
    if mat:
        obj.data.materials.append(mat)
    return obj


def export_glb(out_path):
    os.makedirs(os.path.dirname(out_path), exist_ok=True)
    bpy.ops.export_scene.gltf(
        filepath=out_path,
        export_format="GLB",
        export_yup=True,
        export_apply=True,
    )


def build_polygon_slab(name, polygon, z_bottom, thickness, mat):
    if len(polygon) < 3:
        return None
    bm = bmesh.new()
    bottom_verts = [bm.verts.new((float(p[0]), float(p[1]), z_bottom)) for p in polygon]
    try:
        face = bm.faces.new(bottom_verts)
        geom = bmesh.ops.extrude_face_region(bm, geom=[face])
        extruded = [e for e in geom["geom"] if isinstance(e, bmesh.types.BMVert)]
        bmesh.ops.translate(bm, verts=extruded, vec=(0.0, 0.0, thickness))
        bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    except Exception:
        bm.free()
        return None
    return create_obj_from_bmesh(name, bm, mat)


def compute_bounds(walls, rooms, z_base, ceiling_h):
    xs, ys = [], []
    for w in walls:
        xs.extend([float(w["x0"]), float(w["x1"])])
        ys.extend([float(w["y0"]), float(w["y1"])])
    for r in rooms:
        for p in r.get("polygon", []):
            xs.append(float(p[0]))
            ys.append(float(p[1]))
    if not xs:
        return [0.0, 0.0, z_base], [8.0, 6.0, z_base + ceiling_h]
    return [min(xs), min(ys), z_base], [max(xs), max(ys), z_base + ceiling_h]


def main():
    argv = sys.argv
    if "--" not in argv:
        raise SystemExit("Usage: blender --background --python blender_parametric_house.py -- spec.json out_dir")
    args = argv[argv.index("--") + 1 :]
    spec_path, out_dir = args[0], args[1]

    with open(spec_path, "r", encoding="utf-8") as f:
        spec = json.load(f)

    floor_id = spec.get("floor_id", "fl_main")
    z_base = float(spec.get("elevation_z", 0.0))
    ceil_h = float(spec.get("ceiling_height_m", 2.75))
    wall_t = float(spec.get("wall_thickness_m", 0.14))
    pitch_deg = float(spec.get("roof_pitch_deg", 24.0))
    walls = spec.get("walls", [])
    rooms = spec.get("rooms", [])

    bmin, bmax = compute_bounds(walls, rooms, z_base, ceil_h)
    os.makedirs(out_dir, exist_ok=True)
    report = {
        "bounds_min": bmin,
        "bounds_max": bmax,
        "generated_files": {},
    }

    # 1. INTERIOR ARCHITECTURAL SHELL (walls with openings, floors, window glass)
    clear_scene()
    mat_drywall = make_mat("DrywallWarm", (0.87, 0.85, 0.81, 1.0), roughness=0.82)
    mat_floor_wood = make_mat("HardwoodOak", (0.48, 0.35, 0.23, 1.0), roughness=0.45)
    mat_floor_tile = make_mat("TileSlate", (0.58, 0.59, 0.60, 1.0), roughness=0.38)
    mat_glass = make_mat("WindowGlass", (0.55, 0.72, 0.82, 0.45), roughness=0.10)
    mat_trim = make_mat("BaseTrim", (0.93, 0.92, 0.90, 1.0), roughness=0.45)

    bm_walls = bmesh.new()
    bm_glass = bmesh.new()
    bm_trim = bmesh.new()

    for w in walls:
        x0, y0 = float(w["x0"]), float(w["y0"])
        x1, y1 = float(w["x1"]), float(w["y1"])
        h = float(w.get("height", ceil_h))
        t = float(w.get("thickness", wall_t))
        ops = w.get("openings", [])
        build_wall_segments_with_openings(bm_walls, x0, y0, x1, y1, z_base, h, t, ops)

        # Add clean window panes & doorway casing frames
        dx, dy = x1 - x0, y1 - y0
        length = math.hypot(dx, dy)
        if length > 0.05:
            ang = math.atan2(dy, dx)
            ux, uy = dx / length, dy / length
            for op in ops:
                ow = float(op.get("width_m", 0.9))
                off = float(op.get("offset_m", length * 0.5 - ow * 0.5))
                sill = float(op.get("sill_z", 0.0 if op.get("kind") == "door" else 0.9))
                oh = float(op.get("height_m", 2.1 if op.get("kind") == "door" else 1.2))
                mid = off + ow * 0.5
                cx, cy = x0 + ux * mid, y0 + uy * mid
                if op.get("kind") == "window":
                    add_box_mesh(bm_glass, Vector((cx, cy, z_base + sill + oh * 0.5)), (ow, 0.025, oh), ang)
                # Header trim bar
                add_box_mesh(bm_trim, Vector((cx, cy, z_base + sill + oh + 0.03)), (ow + 0.10, t + 0.03, 0.06), ang)

    create_obj_from_bmesh("InteriorWalls", bm_walls, mat_drywall)
    if len(bm_glass.verts) > 0:
        create_obj_from_bmesh("WindowGlass", bm_glass, mat_glass)
    else:
        bm_glass.free()
    if len(bm_trim.verts) > 0:
        create_obj_from_bmesh("OpeningTrim", bm_trim, mat_trim)
    else:
        bm_trim.free()

    # Room floor slabs (or single bounding floor if no polygons specified)
    if rooms:
        for idx, r in enumerate(rooms):
            poly = r.get("polygon", [])
            style = r.get("floor_style", "hardwood")
            mat = mat_floor_tile if style in ("tile", "concrete") else mat_floor_wood
            build_polygon_slab(f"Floor_{idx}", poly, z_base - 0.14, 0.14, mat)
    else:
        poly = [
            [bmin[0] - 0.1, bmin[1] - 0.1],
            [bmax[0] + 0.1, bmin[1] - 0.1],
            [bmax[0] + 0.1, bmax[1] + 0.1],
            [bmin[0] - 0.1, bmax[1] + 0.1],
        ]
        build_polygon_slab("Floor_Main", poly, z_base - 0.14, 0.14, mat_floor_wood)

    interior_glb = os.path.join(out_dir, f"{floor_id}_parametric_interior.glb")
    export_glb(interior_glb)
    report["generated_files"]["interior"] = interior_glb

    # 2. EXTERIOR SHELL + GABLED ROOF
    if spec.get("generate_exterior", True):
        clear_scene()
        mat_siding = make_mat("ExteriorSiding", (0.31, 0.36, 0.40, 1.0), roughness=0.76)
        mat_roof = make_mat("RoofShingle", (0.16, 0.17, 0.19, 1.0), roughness=0.86)
        mat_fascia = make_mat("FasciaTrim", (0.92, 0.91, 0.89, 1.0), roughness=0.45)

        bm_ext = bmesh.new()
        ext_walls = [w for w in walls if w.get("is_exterior", True)]
        if not ext_walls:
            ext_walls = walls
        for w in ext_walls:
            build_wall_segments_with_openings(
                bm_ext,
                float(w["x0"]),
                float(w["y0"]),
                float(w["x1"]),
                float(w["y1"]),
                z_base,
                float(w.get("height", ceil_h)),
                float(w.get("thickness", wall_t)) + 0.04,
                w.get("openings", []),
            )
        create_obj_from_bmesh("ExteriorWalls", bm_ext, mat_siding)

        # Gabled roof prism over bounding envelope with 0.45m eaves overhang
        ov = 0.45
        rx0, ry0 = bmin[0] - ov, bmin[1] - ov
        rx1, ry1 = bmax[0] + ov, bmax[1] + ov
        span_x = max(1.0, rx1 - rx0)
        span_y = max(1.0, ry1 - ry0)
        eave_z = z_base + ceil_h
        ridge_h = max(0.8, 0.5 * min(span_x, span_y) * math.tan(math.radians(pitch_deg)))

        bm_roof = bmesh.new()
        if span_x >= span_y:
            ym = 0.5 * (ry0 + ry1)
            pts = [
                (rx0, ry0, eave_z), (rx1, ry0, eave_z), (rx1, ym, eave_z + ridge_h), (rx0, ym, eave_z + ridge_h),
                (rx0, ry1, eave_z), (rx1, ry1, eave_z),
            ]
            vs = [bm_roof.verts.new(p) for p in pts]
            bm_roof.faces.new([vs[0], vs[1], vs[2], vs[3]])
            bm_roof.faces.new([vs[3], vs[2], vs[5], vs[4]])
            bm_roof.faces.new([vs[0], vs[3], vs[4]])
            bm_roof.faces.new([vs[1], vs[5], vs[2]])
        else:
            xm = 0.5 * (rx0 + rx1)
            pts = [
                (rx0, ry0, eave_z), (rx0, ry1, eave_z), (xm, ry1, eave_z + ridge_h), (xm, ry0, eave_z + ridge_h),
                (rx1, ry0, eave_z), (rx1, ry1, eave_z),
            ]
            vs = [bm_roof.verts.new(p) for p in pts]
            bm_roof.faces.new([vs[0], vs[1], vs[2], vs[3]])
            bm_roof.faces.new([vs[3], vs[2], vs[5], vs[4]])
            bm_roof.faces.new([vs[0], vs[3], vs[4]])
            bm_roof.faces.new([vs[1], vs[5], vs[2]])

        bmesh.ops.solidify(bm_roof, geom=bm_roof.faces[:], thickness=0.16)
        bmesh.ops.recalc_face_normals(bm_roof, faces=bm_roof.faces)
        create_obj_from_bmesh("GableRoof", bm_roof, mat_roof)

        # Clean fascia trim band
        bm_f = bmesh.new()
        add_box_mesh(bm_f, Vector((0.5 * (rx0 + rx1), ry0, eave_z)), (span_x, 0.05, 0.16), 0.0)
        add_box_mesh(bm_f, Vector((0.5 * (rx0 + rx1), ry1, eave_z)), (span_x, 0.05, 0.16), 0.0)
        create_obj_from_bmesh("Fascia", bm_f, mat_fascia)

        ext_glb = os.path.join(out_dir, "fl_exterior_parametric.glb")
        export_glb(ext_glb)
        report["generated_files"]["exterior"] = ext_glb

    # 3. STRUCTURAL FRAMING LAYER (16" OC 2x6 studs + top/bottom plates + floor joists)
    if spec.get("generate_framing", True):
        clear_scene()
        mat_lumber = make_mat("FramingSPF", (0.76, 0.62, 0.42, 1.0), roughness=0.78)
        bm_fr = bmesh.new()
        stud_oc = 0.4064  # 16 inches OC
        for w in walls:
            x0, y0 = float(w["x0"]), float(w["y0"])
            x1, y1 = float(w["x1"]), float(w["y1"])
            dx, dy = x1 - x0, y1 - y0
            length = math.hypot(dx, dy)
            if length < 0.2:
                continue
            ang = math.atan2(dy, dx)
            ux, uy = dx / length, dy / length
            h = float(w.get("height", ceil_h))
            # Bottom & double top plates
            midx, midy = 0.5 * (x0 + x1), 0.5 * (y0 + y1)
            add_box_mesh(bm_fr, Vector((midx, midy, z_base + 0.02)), (length, 0.11, 0.04), ang)
            add_box_mesh(bm_fr, Vector((midx, midy, z_base + h - 0.04)), (length, 0.11, 0.08), ang)
            # 16" OC vertical studs
            n_studs = max(2, int(length / stud_oc) + 1)
            for si in range(n_studs):
                s = min(length - 0.04, si * stud_oc + 0.02)
                sx, sy = x0 + ux * s, y0 + uy * s
                add_box_mesh(bm_fr, Vector((sx, sy, z_base + h * 0.5)), (0.04, 0.11, h - 0.12), ang)
        # Floor joists @ 16" OC along shorter span
        jx0, jy0, jx1, jy1 = bmin[0], bmin[1], bmax[0], bmax[1]
        span_x, span_y = max(0.5, jx1 - jx0), max(0.5, jy1 - jy0)
        n_j = max(2, int(span_x / stud_oc) + 1)
        for ji in range(n_j):
            jx = jx0 + min(span_x, ji * stud_oc)
            add_box_mesh(bm_fr, Vector((jx, 0.5 * (jy0 + jy1), z_base - 0.12)), (0.04, span_y, 0.22), 0.0)
        create_obj_from_bmesh("StructuralFraming", bm_fr, mat_lumber)

        fr_glb = os.path.join(out_dir, "fl_framing_parametric.glb")
        export_glb(fr_glb)
        report["generated_files"]["framing"] = fr_glb

    report_path = os.path.join(out_dir, "build_report.json")
    with open(report_path, "w", encoding="utf-8") as f:
        json.dump(report, f, indent=2)
    print(f"[sentinel-parametric] Built house layers -> {out_dir}")


if __name__ == "__main__":
    main()
