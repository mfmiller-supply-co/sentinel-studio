#!/usr/bin/env python3
"""
Sentinel Studio — Headless Blender 4.1 USDZ / OBJ -> Metric-Scale GLB Converter
===============================================================================
Converts an iPhone Object Capture `.usdz` (or `.obj`/`.glb`) into an optimized,
origin-centered, texture-packed, web-friendly `.glb` for Sentinel's reusable
Asset Library, preserving true real-world metric dimensions (with optional
AprilTag 150mm scale calibration factor).

Usage:
  /Applications/Blender.app/Contents/MacOS/Blender --background \
      --python tools/blender_usdz_to_glb.py -- \
      --in /path/to/model.usdz \
      --out /path/to/library_model.glb \
      --scale-factor 1.0 \
      --max-tris 18000
"""

import argparse
import json
import math
import os
import sys

import bpy
from mathutils import Vector


def parse_args():
    argv = sys.argv
    if "--" in argv:
        argv = argv[argv.index("--") + 1 :]
    else:
        argv = []
    p = argparse.ArgumentParser()
    p.add_argument("--in", dest="in_path", required=True)
    p.add_argument("--out", dest="out_path", required=True)
    p.add_argument("--scale-factor", type=float, default=1.0)
    p.add_argument("--target-height", type=float, default=0.0, help="Optional explicit height in meters if > 0")
    p.add_argument("--max-tris", type=int, default=18000)
    return p.parse_args(argv)


def clear_scene():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def import_source_model(in_path):
    ext = os.path.splitext(in_path)[1].lower()
    if ext in (".usdz", ".usd", ".usda", ".usdc"):
        bpy.ops.wm.usd_import(
            filepath=in_path,
            import_materials=True,
            import_usd_preview=True,
            import_textures_mode="IMPORT_PACK",
        )
    elif ext in (".glb", ".gltf"):
        bpy.ops.import_scene.gltf(filepath=in_path)
    elif ext == ".obj":
        if hasattr(bpy.ops.wm, "obj_import"):
            bpy.ops.wm.obj_import(filepath=in_path)
        else:
            bpy.ops.import_scene.obj(filepath=in_path)
    else:
        raise ValueError(f"Unsupported input format: {ext}")


def mesh_objects():
    return [o for o in bpy.context.scene.objects if o.type == "MESH" and len(o.data.polygons) > 0]


def compute_world_bounds(objs):
    mn = Vector((1e18, 1e18, 1e18))
    mx = Vector((-1e18, -1e18, -1e18))
    for obj in objs:
        for corner in obj.bound_box:
            wc = obj.matrix_world @ Vector(corner)
            mn.x = min(mn.x, wc.x)
            mn.y = min(mn.y, wc.y)
            mn.z = min(mn.z, wc.z)
            mx.x = max(mx.x, wc.x)
            mx.y = max(mx.y, wc.y)
            mx.z = max(mx.z, wc.z)
    return mn, mx


def total_triangles(objs):
    total = 0
    for o in objs:
        for poly in o.data.polygons:
            total += max(1, len(poly.vertices) - 2)
    return total


def main():
    args = parse_args()
    in_path = os.path.abspath(args.in_path)
    out_path = os.path.abspath(args.out_path)
    if not os.path.isfile(in_path):
        raise FileNotFoundError(f"Input model not found: {in_path}")

    clear_scene()
    import_source_model(in_path)

    objs = mesh_objects()
    if not objs:
        raise RuntimeError(f"No mesh geometry found inside {in_path}")

    # Bake parent transforms cleanly onto every mesh object
    bpy.context.view_layer.update()
    bpy.ops.object.select_all(action="DESELECT")
    for o in objs:
        o.select_set(True)
    bpy.context.view_layer.objects.active = objs[0]
    try:
        bpy.ops.object.parent_clear(type="CLEAR_KEEP_TRANSFORM")
        bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
    except Exception:
        pass

    bpy.context.view_layer.update()
    mn, mx = compute_world_bounds(objs)
    dims = mx - mn

    # Compute final uniform metric scale (Apple USDZ uses centimeters or meters depending on USD metersPerUnit;
    # Blender's usd_import automatically honors metersPerUnit, so dims are already in meters!)
    scale = float(args.scale_factor) if args.scale_factor > 0.0 else 1.0
    if args.target_height > 0.0 and dims.z > 1e-4:
        scale = args.target_height / dims.z

    # Center cleanly around (0, 0, 0) in Blender Z-up so glTF Y-up export places the object centered at origin
    # matching Sentinel Studio's Equipment3DModel (center_x, center_y, center_z) convention!
    center = (mn + mx) * 0.5
    for o in objs:
        for v in o.data.vertices:
            v.co = (v.co - center) * scale
        o.data.update()

    # Decimate cleanly if triangle budget exceeded so Three.js & Metal PBR stay 60fps
    cur_tris = total_triangles(objs)
    if args.max_tris > 0 and cur_tris > args.max_tris:
        ratio = max(0.05, min(0.95, float(args.max_tris) / float(cur_tris)))
        for o in objs:
            if len(o.data.polygons) < 60:
                continue
            bpy.ops.object.select_all(action="DESELECT")
            o.select_set(True)
            bpy.context.view_layer.objects.active = o
            mod = o.modifiers.new(name="SentinelDecimate", type="DECIMATE")
            mod.decimate_type = "COLLAPSE"
            mod.ratio = ratio
            mod.use_collapse_triangulate = True
            try:
                bpy.ops.object.modifier_apply(modifier=mod.name)
            except Exception:
                o.modifiers.remove(mod)

    bpy.context.view_layer.update()
    mn2, mx2 = compute_world_bounds(objs)
    final_dims = mx2 - mn2
    final_tris = total_triangles(objs)

    # Pack all imported textures into the blend before GLB export
    try:
        bpy.ops.file.pack_all()
    except Exception:
        pass

    os.makedirs(os.path.dirname(out_path), exist_ok=True)
    bpy.ops.object.select_all(action="DESELECT")
    for o in objs:
        o.select_set(True)
    bpy.ops.export_scene.gltf(
        filepath=out_path,
        export_format="GLB",
        use_selection=True,
        export_yup=True,
        export_materials="EXPORT",
        export_image_format="JPEG",
        export_jpeg_quality=85,
        export_normals=True,
    )

    print(
        json.dumps(
            {
                "ok": True,
                "out": out_path,
                "width_m": round(float(final_dims.x), 4),
                "depth_m": round(float(final_dims.y), 4),
                "height_m": round(float(final_dims.z), 4),
                "triangles": int(final_tris),
                "applied_scale": round(scale, 5),
            }
        )
    )


if __name__ == "__main__":
    main()
