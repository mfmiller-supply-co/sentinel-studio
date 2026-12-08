#!/usr/bin/env python3
"""
Sentinel Studio — Headless Blender 4.1 Asset Template & AI Mesh Minter
======================================================================
Generates crisp, origin-centered, archviz-grade PBR `.glb` equipment & seasonal
assets on demand from either:
  1. Built-in high-detail parametric Blender templates keyed by `equipment_class`
  2. An AI-synthesized Blender geometry snippet via Gemini (`--prompt` + optional `--photo`)

Every generated light / seasonal_light model separates non-emissive hardware/wire
from emissive bulb meshes (`LightBulbs_bulbs`) with named emissive materials so
Sentinel's dynamic lighting rig can control them cleanly.

Usage:
  /Applications/Blender.app/Contents/MacOS/Blender --background \
      --python tools/blender_asset_mint.py -- \
      --class doorbell_camera --name "Side Doorbell" \
      --size 0.06,0.04,0.17 --out /path/to/model.glb

  /Applications/Blender.app/Contents/MacOS/Blender --background \
      --python tools/blender_asset_mint.py -- \
      --class seasonal_decor --name "Snowman" --size 0.55,0.55,1.25 \
      --prompt "Classic 3-tier snowman with carrot nose, coal buttons, red scarf, black top hat" \
      --gemini-key "$GEMINI_API_KEY" --out /path/to/snowman.glb
"""

import argparse
import base64
import json
import math
import os
import re
import sys
import urllib.request
import urllib.error

import bpy
import bmesh
from mathutils import Matrix, Vector


def parse_args():
    argv = sys.argv
    if "--" in argv:
        argv = argv[argv.index("--") + 1 :]
    else:
        argv = []
    p = argparse.ArgumentParser()
    p.add_argument("--class", dest="eq_class", default="generic_equipment")
    p.add_argument("--name", default="Equipment")
    p.add_argument("--size", default="0.45,0.35,0.65")
    p.add_argument("--out", required=True)
    p.add_argument("--prompt", default="")
    p.add_argument("--photo", default="")
    p.add_argument("--gemini-key", default="")
    p.add_argument("--gemini-model", default="gemini-2.5-flash")
    p.add_argument("--color-hex", default="")
    return p.parse_args(argv)


def clear_scene():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def hex_to_rgba(h, fallback=(0.55, 0.58, 0.62, 1.0)):
    s = (h or "").strip().lstrip("#")
    if len(s) == 6:
        try:
            r = int(s[0:2], 16) / 255.0
            g = int(s[2:4], 16) / 255.0
            b = int(s[4:6], 16) / 255.0
            return (r, g, b, 1.0)
        except ValueError:
            pass
    return fallback


def make_mat(name, rgba, metallic=0.0, roughness=0.55, emissive=None, emissive_strength=1.0):
    if name in bpy.data.materials:
        return bpy.data.materials[name]
    m = bpy.data.materials.new(name=name)
    m.use_nodes = True
    bsdf = m.node_tree.nodes.get("Principled BSDF")
    if bsdf:
        bsdf.inputs["Base Color"].default_value = rgba
        bsdf.inputs["Metallic"].default_value = metallic
        bsdf.inputs["Roughness"].default_value = roughness
        if len(rgba) >= 4 and rgba[3] < 0.99:
            bsdf.inputs["Alpha"].default_value = rgba[3]
            m.blend_method = "BLEND"
        if emissive is not None:
            em_in = bsdf.inputs.get("Emission Color") or bsdf.inputs.get("Emission")
            if em_in is not None:
                em_in.default_value = (emissive[0], emissive[1], emissive[2], 1.0)
            es_in = bsdf.inputs.get("Emission Strength")
            if es_in is not None:
                es_in.default_value = emissive_strength
    return m


def init_materials(accent_hex=""):
    accent = hex_to_rgba(accent_hex, (0.98, 0.78, 0.32, 1.0))
    return {
        "dark_metal": make_mat("DarkMetal", (0.11, 0.12, 0.13, 1.0), 0.75, 0.34),
        "stainless": make_mat("BrushedStainless", (0.76, 0.78, 0.80, 1.0), 0.88, 0.26),
        "panel_gray": make_mat("PanelSteelGray", (0.46, 0.48, 0.50, 1.0), 0.52, 0.42),
        "white": make_mat("ArchitecturalWhite", (0.92, 0.92, 0.90, 1.0), 0.02, 0.42),
        "black_matte": make_mat("MatteBlack", (0.07, 0.075, 0.085, 1.0), 0.12, 0.58),
        "glass": make_mat("ClearGlass", (0.70, 0.82, 0.90, 0.45), 0.0, 0.08),
        "copper": make_mat("CopperPipe", (0.76, 0.42, 0.24, 1.0), 0.88, 0.28),
        "brass": make_mat("ChampagneBrass", (0.78, 0.65, 0.36, 1.0), 0.85, 0.30),
        "wood": make_mat("WarmOak", (0.56, 0.40, 0.24, 1.0), 0.0, 0.68),
        "red": make_mat("SafetyRed", (0.78, 0.10, 0.10, 1.0), 0.08, 0.38),
        "blue": make_mat("WaterBlue", (0.14, 0.42, 0.76, 1.0), 0.10, 0.42),
        "green": make_mat("Evergreen", (0.10, 0.32, 0.14, 1.0), 0.0, 0.76),
        "orange": make_mat("PumpkinOrange", (0.82, 0.32, 0.05, 1.0), 0.02, 0.52),
        "hvac_gray": make_mat("TraneGray", (0.28, 0.30, 0.32, 1.0), 0.52, 0.40),
        "cream": make_mat("WarmCream", (0.88, 0.85, 0.78, 1.0), 0.05, 0.44),
        "wire": make_mat("HolidayWireGreen", (0.05, 0.13, 0.06, 1.0), 0.0, 0.75),
        "led_cyan": make_mat("StatusCyan", (0.12, 0.86, 0.96, 1.0), 0.0, 0.15, emissive=(0.12, 0.88, 1.0), emissive_strength=1.0),
        "led_green": make_mat("StatusGreen", (0.14, 0.92, 0.32, 1.0), 0.0, 0.15, emissive=(0.14, 0.95, 0.32), emissive_strength=1.0),
        "bulb_warm": make_mat("HolidayBulbWarmWhite", (1.00, 0.93, 0.74, 1.0), 0.0, 0.15, emissive=(1.00, 0.92, 0.68), emissive_strength=1.0),
        "bulb_red": make_mat("HolidayBulbRed", (0.96, 0.10, 0.12, 1.0), 0.0, 0.15, emissive=(0.98, 0.12, 0.14), emissive_strength=1.0),
        "bulb_green": make_mat("HolidayBulbGreen", (0.10, 0.92, 0.24, 1.0), 0.0, 0.15, emissive=(0.12, 0.96, 0.26), emissive_strength=1.0),
        "bulb_blue": make_mat("HolidayBulbBlue", (0.12, 0.42, 0.98, 1.0), 0.0, 0.15, emissive=(0.14, 0.46, 1.00), emissive_strength=1.0),
        "bulb_gold": make_mat("HolidayBulbGold", (1.00, 0.78, 0.08, 1.0), 0.0, 0.15, emissive=(1.00, 0.80, 0.10), emissive_strength=1.0),
        "accent": make_mat("AccentFinish", accent, 0.15, 0.42),
    }


def add_box(col, name, loc, dim, mat, rot_euler=(0.0, 0.0, 0.0)):
    mesh = bpy.data.meshes.new(name)
    bm = bmesh.new()
    bmesh.ops.create_cube(bm, size=1.0)
    sx, sy, sz = max(dim[0], 1e-4), max(dim[1], 1e-4), max(dim[2], 1e-4)
    bmesh.ops.scale(bm, vec=(sx, sy, sz), verts=bm.verts)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    bm.to_mesh(mesh)
    bm.free()
    obj = bpy.data.objects.new(name, mesh)
    obj.location = loc
    obj.rotation_euler = rot_euler
    obj.data.materials.append(mat)
    col.objects.link(obj)
    return obj


def add_cyl(col, name, loc, radius, depth, mat, segs=24, rot_euler=(0.0, 0.0, 0.0)):
    mesh = bpy.data.meshes.new(name)
    bm = bmesh.new()
    bmesh.ops.create_cone(
        bm, cap_ends=True, cap_tris=False, segments=segs,
        radius1=max(radius, 1e-4), radius2=max(radius, 1e-4), depth=max(depth, 1e-4),
    )
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    bm.to_mesh(mesh)
    bm.free()
    obj = bpy.data.objects.new(name, mesh)
    obj.location = loc
    obj.rotation_euler = rot_euler
    obj.data.materials.append(mat)
    col.objects.link(obj)
    return obj


def add_cone(col, name, loc, r1, r2, depth, mat, segs=24, rot_euler=(0.0, 0.0, 0.0)):
    mesh = bpy.data.meshes.new(name)
    bm = bmesh.new()
    bmesh.ops.create_cone(
        bm, cap_ends=True, cap_tris=False, segments=segs,
        radius1=max(r1, 1e-4), radius2=max(r2, 1e-4), depth=max(depth, 1e-4),
    )
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    bm.to_mesh(mesh)
    bm.free()
    obj = bpy.data.objects.new(name, mesh)
    obj.location = loc
    obj.rotation_euler = rot_euler
    obj.data.materials.append(mat)
    col.objects.link(obj)
    return obj


def add_sphere(col, name, loc, radii, mat, u_segs=20, v_segs=14):
    mesh = bpy.data.meshes.new(name)
    bm = bmesh.new()
    bmesh.ops.create_uvsphere(bm, u_segments=u_segs, v_segments=v_segs, radius=1.0)
    rx, ry, rz = (radii, radii, radii) if isinstance(radii, (int, float)) else radii
    bmesh.ops.scale(bm, vec=(max(rx, 1e-4), max(ry, 1e-4), max(rz, 1e-4)), verts=bm.verts)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    bm.to_mesh(mesh)
    bm.free()
    obj = bpy.data.objects.new(name, mesh)
    obj.location = loc
    obj.data.materials.append(mat)
    col.objects.link(obj)
    return obj


def build_template(col, eq_class, size, mats):
    """High-detail parametric Blender templates for every Sentinel equipment & seasonal class."""
    w, d, h = size
    cls = eq_class.lower().strip()

    if cls == "light_fixture":
        # Architectural bronze/brass Philips Hue smart wall lantern or ceiling downlight
        if h <= 0.12 and max(w, d) >= 0.14:
            # Ceiling recessed Hue downlight
            r = min(w, d) * 0.5
            add_cyl(col, "HousingTrim", (0, 0, h * 0.18), r, h * 0.45, mats["white"], segs=24)
            add_cyl(col, "LightBulbs_bulbs", (0, 0, -h * 0.15), r * 0.78, h * 0.35, mats["bulb_warm"], segs=24)
        else:
            # Exterior/interior smart lantern sconce (front faces -Y)
            add_box(col, "Backplate", (0, d * 0.36, 0), (w * 0.68, d * 0.22, h * 0.85), mats["dark_metal"])
            add_box(col, "TopCap", (0, -d * 0.08, h * 0.36), (w, d * 0.78, h * 0.14), mats["dark_metal"])
            add_box(col, "BottomFrame", (0, -d * 0.08, -h * 0.40), (w * 0.88, d * 0.70, h * 0.10), mats["dark_metal"])
            add_box(col, "LightBulbs_bulbs", (0, -d * 0.08, -h * 0.02), (w * 0.62, d * 0.52, h * 0.66), mats["bulb_warm"])
        return

    if cls == "seasonal_light":
        # Graceful scalloped holiday string light strand with separate StringWire_wire & LightBulbs_bulbs!
        n_bulbs = max(6, min(28, int(round(w / 0.16))))
        prev = None
        for i in range(n_bulbs + 1):
            u = i / float(n_bulbs)
            x = (u - 0.5) * w
            z = h * 0.35 - (h * 0.65) * math.sin((u * 2.0 % 1.0) * math.pi)
            if prev is not None:
                mx, mz = (prev[0] + x) * 0.5, (prev[1] + z) * 0.5
                seg = math.hypot(x - prev[0], z - prev[1])
                ang = math.atan2(z - prev[1], x - prev[0])
                add_box(col, f"StringWire_{i}", (mx, 0.0, mz), (seg, 0.012, 0.012), mats["wire"], (0.0, -ang, 0.0))
            if i < n_bulbs:
                add_cyl(col, f"LightBulbs_bulbs_{i}", (x, -0.016, z - 0.024), 0.018, 0.036, mats["bulb_warm"], segs=10)
            prev = (x, z)
        return

    if cls == "seasonal_decor":
        # Sculpted ribbed autumn pumpkin w/ stem by default (custom shapes via --prompt!)
        r = min(w, d) * 0.5
        mesh = bpy.data.meshes.new("SeasonalDecor")
        bm = bmesh.new()
        bmesh.ops.create_uvsphere(bm, u_segments=20, v_segments=12, radius=1.0)
        for v in bm.verts:
            th = math.atan2(v.co.y, v.co.x)
            rib = 1.0 + 0.085 * math.cos(8.0 * th)
            v.co.x *= r * rib
            v.co.y *= r * rib
            v.co.z *= h * 0.44
        bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
        bm.to_mesh(mesh)
        bm.free()
        obj = bpy.data.objects.new("SeasonalDecor", mesh)
        obj.data.materials.append(mats["orange"])
        col.objects.link(obj)
        add_cone(col, "Stem", (0, 0, h * 0.42), r * 0.14, r * 0.08, h * 0.22, mats["wood"], segs=8, rot_euler=(0.15, 0.0, 0.0))
        return

    if cls == "doorbell_camera":
        # Ubiquiti UniFi G4 Doorbell Pro style
        add_box(col, "Housing", (0, 0, 0), (w, d * 0.85, h), mats["dark_metal"])
        add_box(col, "GlassFace", (0, -d * 0.45, h * 0.02), (w * 0.84, d * 0.16, h * 0.90), mats["black_matte"])
        add_cyl(col, "MainOptic", (0, -d * 0.54, h * 0.28), w * 0.24, 0.012, mats["stainless"], segs=18, rot_euler=(math.pi * 0.5, 0, 0))
        add_box(col, "Screen", (0, -d * 0.52, -h * 0.04), (w * 0.62, 0.008, h * 0.20), mats["led_cyan"])
        add_cyl(col, "RingButton", (0, -d * 0.54, -h * 0.30), w * 0.24, 0.012, mats["led_cyan"], segs=18, rot_euler=(math.pi * 0.5, 0, 0))
        return

    if cls == "security_camera":
        # UniFi Protect exterior wall/turret camera (lens faces -Y)
        r = min(w, h) * 0.44
        add_cyl(col, "WallPlate", (0, d * 0.36, 0), r * 1.05, d * 0.25, mats["white"], segs=20, rot_euler=(math.pi * 0.5, 0, 0))
        add_cyl(col, "CamBody", (0, -d * 0.05, 0), r * 0.86, d * 0.65, mats["white"], segs=20, rot_euler=(math.pi * 0.5, 0, 0))
        add_cyl(col, "LensRing", (0, -d * 0.42, 0), r * 0.64, d * 0.14, mats["black_matte"], segs=20, rot_euler=(math.pi * 0.5, 0, 0))
        add_cyl(col, "StatusRing", (0, -d * 0.48, 0), r * 0.36, 0.008, mats["led_cyan"], segs=18, rot_euler=(math.pi * 0.5, 0, 0))
        return

    if cls in ("electrical_panel", "electrical_subpanel", "transfer_switch", "disconnect_switch"):
        add_box(col, "Enclosure", (0, 0, 0), (w, d * 0.88, h), mats["panel_gray"])
        add_box(col, "FrontDoor", (0, -d * 0.46, 0), (w * 0.90, d * 0.12, h * 0.92), mats["panel_gray"])
        add_box(col, "Latch", (0, -d * 0.54, -h * 0.04), (w * 0.12, 0.015, h * 0.09), mats["dark_metal"])
        if cls in ("disconnect_switch", "transfer_switch"):
            add_box(col, "Handle", (w * 0.52, -d * 0.10, h * 0.14), (0.04, 0.06, h * 0.28), mats["red"])
        return

    if cls in ("water_heater", "well_pressure_tank", "water_softener"):
        r = min(w, d) * 0.48
        mat = mats["cream"] if cls == "well_pressure_tank" else (mats["dark_metal"] if cls == "water_softener" else mats["panel_gray"])
        add_cyl(col, "TankBody", (0, 0, -h * 0.04), r, h * 0.88, mat, segs=28)
        add_cyl(col, "PipeHot", (-r * 0.35, 0, h * 0.46), 0.014, h * 0.14, mats["copper"], segs=12)
        add_cyl(col, "PipeCold", (r * 0.35, 0, h * 0.46), 0.014, h * 0.14, mats["copper"], segs=12)
        badge_mat = mats["blue"] if cls == "well_pressure_tank" else mats["red"]
        add_box(col, "Badge", (0, -r - 0.004, h * 0.22), (r * 0.55, 0.012, h * 0.10), badge_mat)
        return

    if cls == "hvac_condenser":
        add_box(col, "BasePan", (0, 0, -h * 0.46), (w, d, h * 0.08), mats["dark_metal"])
        add_box(col, "LouverCabinet", (0, 0, 0), (w * 0.96, d * 0.96, h * 0.86), mats["hvac_gray"])
        add_box(col, "TopCap", (0, 0, h * 0.46), (w, d, h * 0.08), mats["dark_metal"])
        add_cyl(col, "FanGrille", (0, 0, h * 0.505), min(w, d) * 0.34, 0.025, mats["black_matte"], segs=24)
        return

    if cls in ("hvac_air_handler", "furnace"):
        add_box(col, "Cabinet", (0, 0, -h * 0.12), (w, d, h * 0.72), mats["panel_gray"])
        add_box(col, "Plenum", (0, 0, h * 0.36), (w * 0.94, d * 0.94, h * 0.28), mats["stainless"])
        add_box(col, "ControlPlate", (0, -d * 0.51, 0), (w * 0.40, 0.015, h * 0.16), mats["white"])
        return

    if cls in ("network_rack", "router", "switch", "server", "ups_battery"):
        add_box(col, "Chassis", (0, 0, 0), (w, d, h), mats["dark_metal"])
        rows = max(2, min(8, int(round(h / 0.09))))
        for ri in range(rows):
            z = -h * 0.40 + (ri / float(max(1, rows - 1))) * h * 0.80
            mat_f = mats["stainless"] if ri % 2 == 0 else mats["black_matte"]
            add_box(col, f"Unit_{ri}", (0, -d * 0.505, z), (w * 0.86, 0.018, h * 0.09), mat_f)
            add_box(col, f"LED_{ri}", (-w * 0.36, -d * 0.518, z), (0.025, 0.008, 0.012), mats["led_cyan"] if ri % 2 == 0 else mats["led_green"])
        return

    if cls in ("smart_thermostat", "smoke_detector", "wifi_ap"):
        if cls == "smart_thermostat":
            add_box(col, "Backplate", (0, d * 0.25, 0), (w * 0.94, d * 0.45, h * 0.94), mats["dark_metal"])
            add_box(col, "GlassScreen", (0, -d * 0.20, 0), (w, d * 0.48, h), mats["black_matte"])
            add_box(col, "Readout", (0, -d * 0.46, 0), (w * 0.45, 0.006, h * 0.30), mats["led_cyan"])
        else:
            r = min(w, d) * 0.5
            add_cyl(col, "Base", (0, 0, h * 0.22), r, h * 0.50, mats["white"], segs=28)
            add_cyl(col, "Dome", (0, 0, -h * 0.16), r * 0.86, h * 0.46, mats["white"], segs=28)
            add_cyl(col, "LED", (0, 0, -h * 0.42), r * 0.22, 0.008, mats["led_cyan"] if cls == "wifi_ap" else mats["led_green"], segs=18)
        return

    if cls in ("shutoff_valve", "sump_pump"):
        if cls == "shutoff_valve":
            add_cyl(col, "PipeBody", (0, 0, 0), min(w, h) * 0.22, d, mats["copper"], segs=16, rot_euler=(math.pi * 0.5, 0, 0))
            add_box(col, "ValveLever", (w * 0.22, 0, h * 0.28), (w * 0.65, 0.025, 0.03), mats["red"])
        else:
            r = min(w, d) * 0.45
            add_cyl(col, "PumpHousing", (0, 0, -h * 0.10), r, h * 0.72, mats["dark_metal"], segs=20)
            add_cyl(col, "DischargePipe", (r * 0.35, 0, h * 0.25), 0.032, h * 0.48, mats["white"], segs=14)
        return

    # Generic clean multi-part equipment cabinet fallback
    add_box(col, "Body", (0, 0, 0), (w, d * 0.92, h), mats["panel_gray"])
    add_box(col, "FrontFace", (0, -d * 0.48, 0), (w * 0.88, d * 0.08, h * 0.88), mats["dark_metal"])
    add_box(col, "StatusLED", (-w * 0.32, -d * 0.53, h * 0.32), (0.03, 0.01, 0.015), mats["led_green"])


def synthesize_gemini_blender_code(prompt, eq_class, size, api_key, model, photo_path=""):
    """Calls Gemini to generate a concise, safe Blender Python geometry snippet using our helpers."""
    w, d, h = size
    system_prompt = (
        "You are an expert architectural 3D modeler writing Python code for Blender 4.1. "
        "Write ONLY Python statements (no imports, no def, no file I/O, no markdown fences) "
        "that construct a clean, origin-centered 3D model inside bounding box "
        f"width={w:.3f}m (X), depth={d:.3f}m (Y, front faces -Y), height={h:.3f}m (Z, centered at 0). "
        "Available variables & helper functions ONLY:\n"
        "  col (Blender Collection), mats (dict with keys: dark_metal, stainless, panel_gray, white, "
        "black_matte, glass, copper, brass, wood, red, blue, green, orange, hvac_gray, cream, wire, "
        "led_cyan, led_green, bulb_warm, bulb_red, bulb_green, bulb_blue, bulb_gold, accent), math.\n"
        "  add_box(col, name, (x,y,z), (sx,sy,sz), mat, rot_euler=(0,0,0))\n"
        "  add_cyl(col, name, (x,y,z), radius, depth, mat, segs=24, rot_euler=(0,0,0))\n"
        "  add_cone(col, name, (x,y,z), r1, r2, depth, mat, segs=24, rot_euler=(0,0,0))\n"
        "  add_sphere(col, name, (x,y,z), (rx,ry,rz), mat, u_segs=18, v_segs=12)\n"
        "For any glowing bulbs/lights, name those objects starting with 'LightBulbs_' and use bulb_* materials. "
        "Keep it 8 to 35 clean geometry calls so it looks sharp, detailed, and recognizable."
    )
    user_text = f"Asset class: {eq_class}. Description: {prompt}"
    parts = [{"text": system_prompt + "\n\n" + user_text}]

    if photo_path and os.path.isfile(photo_path):
        try:
            with open(photo_path, "rb") as fh:
                b64 = base64.b64encode(fh.read()).decode("ascii")
            ext = os.path.splitext(photo_path)[1].lower()
            mime = "image/png" if ext == ".png" else "image/jpeg"
            parts.append({"inline_data": {"mime_type": mime, "data": b64}})
        except Exception:
            pass

    body = json.dumps({
        "contents": [{"parts": parts}],
        "generationConfig": {"temperature": 0.25},
    }).encode("utf-8")

    url = f"https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent?key={api_key}"
    req = urllib.request.Request(url, data=body, headers={"Content-Type": "application/json"}, method="POST")
    with urllib.request.urlopen(req, timeout=45) as resp:
        data = json.loads(resp.read().decode("utf-8"))

    text = data["candidates"][0]["content"]["parts"][0]["text"].strip()
    text = re.sub(r"^```(?:python)?\s*", "", text)
    text = re.sub(r"\s*```$", "", text)
    return text


def exec_sandboxed_snippet(code, col, mats):
    """Executes AI-generated helper-only Blender geometry code in a strict sandbox."""
    banned = ("import ", "__", "open(", "exec(", "eval(", "os.", "sys.", "subprocess", "bpy.ops")
    for token in banned:
        if token in code:
            raise ValueError(f"Disallowed token in generated Blender code: {token}")
    safe_globals = {
        "__builtins__": {
            "range": range,
            "len": len,
            "min": min,
            "max": max,
            "abs": abs,
            "int": int,
            "float": float,
            "enumerate": enumerate,
            "zip": zip,
            "round": round,
            "tuple": tuple,
            "list": list,
        },
        "math": math,
        "col": col,
        "mats": mats,
        "add_box": add_box,
        "add_cyl": add_cyl,
        "add_cone": add_cone,
        "add_sphere": add_sphere,
    }
    exec(code, safe_globals, {})


def export_glb(col, out_path):
    os.makedirs(os.path.dirname(os.path.abspath(out_path)), exist_ok=True)
    bpy.ops.object.select_all(action="DESELECT")
    for obj in col.objects:
        obj.select_set(True)
    bpy.ops.export_scene.gltf(
        filepath=out_path,
        export_format="GLB",
        use_selection=True,
        export_yup=True,
        export_materials="EXPORT",
        export_normals=True,
    )


def main():
    args = parse_args()
    try:
        parts = [float(x.strip()) for x in args.size.split(",")]
        size = (parts[0], parts[1], parts[2]) if len(parts) == 3 else (0.45, 0.35, 0.65)
    except Exception:
        size = (0.45, 0.35, 0.65)

    clear_scene()
    mats = init_materials(args.color_hex)
    col = bpy.data.collections.new("MintedAsset")
    bpy.context.scene.collection.children.link(col)

    used_mode = "template"
    api_key = args.gemini_key or os.environ.get("GEMINI_API_KEY", "")
    if args.prompt.strip() and api_key:
        try:
            code = synthesize_gemini_blender_code(
                args.prompt.strip(), args.eq_class, size, api_key, args.gemini_model, args.photo
            )
            exec_sandboxed_snippet(code, col, mats)
            if len(col.objects) > 0:
                used_mode = "gemini_blender"
        except Exception as exc:
            sys.stderr.write(f"[blender_asset_mint] Gemini synth fallback to template: {exc}\n")
            for o in list(col.objects):
                bpy.data.objects.remove(o, do_unlink=True)

    if len(col.objects) == 0:
        build_template(col, args.eq_class, size, mats)

    export_glb(col, args.out)
    print(json.dumps({"ok": True, "mode": used_mode, "out": args.out, "objects": len(col.objects)}))


if __name__ == "__main__":
    main()
