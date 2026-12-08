#!/usr/bin/env python3
"""
Sentinel Digital Twin — Public Demo Residence Builder ("Alder Ridge House")
===========================================================================
Completely original, fictional 2-story Modern Mountain Craftsman demo residence
designed to showcase every Sentinel Core + Sentinel Studio + Sentinel Capture
capability with zero personal/private household data.

Architecture:
  - 21.0 m x 10.2 m footprint, Ground Floor (9 rooms, double-height Great Room)
    + Upper Floor (5 rooms + glass-railed overlook loft)
    + Peel-back Steel & Timber Structural Framing layer
    + Standing-Seam Charcoal Metal Roofs w/ 12-panel Rooftop Solar PV Array
    + Rear Western Red Cedar Pergola Deck, Stone Firepit Courtyard, 3 Raised
      Cedar Garden Beds, Sentinel PoE Weather Station, and 14 individual
      4-season botanical trees (Douglas Fir, Red Oak, Japanese Maple, Birch, Dogwood)
  - Full live utility graph: 200A Smart Panel, Solar Inverter + Dual Home Batteries,
    Level 2 EV Charger, Municipal Water Main Shutoff + Filtration + Heat Pump Water
    Heater, Heat Pump Condenser + Air Handler, 12U UniFi/Sentinel Rack, 2x Wi-Fi 7
    Ceiling APs, 4x UniFi Protect PoE Cameras, and 30+ 3D color-coded routes
  - Full .stwin v1.2.0 4-season decor + Santa Tracker & seasonal event choreography

Usage (headless Blender 4.1+):
  /Applications/Blender.app/Contents/MacOS/blender --background \
    --python tools/build_alder_ridge_demo.py -- \
    --out-dir demo/alder-ridge/blender_build
"""

import argparse
import json
import math
import os
import random
import sys

import bmesh
import bpy
from mathutils import Matrix, Vector


# ── Master Dimensions (meters, Z-up right-handed) ────────────────────────────
HOUSE_W = 21.0
HOUSE_D = 10.2
GROUND_Z = 0.0
GROUND_H = 2.95
UPPER_Z = 3.15
UPPER_H = 2.75
GREAT_H = 5.90  # Double-height vaulted Great Room
WALL_EXT = 0.22
WALL_INT = 0.14


def parse_args():
    argv = sys.argv
    if "--" in argv:
        argv = argv[argv.index("--") + 1 :]
    else:
        argv = []
    p = argparse.ArgumentParser(description="Build Alder Ridge Demo Digital Twin in Blender")
    p.add_argument("--out-dir", required=True, help="Output directory for GLBs, master .blend, and plan JSON")
    return p.parse_args(argv)


def clear_scene():
    bpy.ops.wm.read_factory_settings(use_empty=True)


# ── Procedural Tileable PBR Textures (Zero external dependencies) ────────────
def _tileable_noise(w, h, gx, gy, seed=0):
    rng = random.Random(seed)
    grid = [[rng.random() for _ in range(gx)] for _ in range(gy)]
    out = [0.0] * (w * h)
    for y in range(h):
        fy = (y / h) * gy
        y0 = int(fy) % gy
        y1 = (y0 + 1) % gy
        ty = fy - int(fy)
        ty = ty * ty * (3.0 - 2.0 * ty)
        row0 = grid[y0]
        row1 = grid[y1]
        for x in range(w):
            fx = (x / w) * gx
            x0 = int(fx) % gx
            x1 = (x0 + 1) % gx
            tx = fx - int(fx)
            tx = tx * tx * (3.0 - 2.0 * tx)
            a = row0[x0] * (1.0 - tx) + row0[x1] * tx
            b = row1[x0] * (1.0 - tx) + row1[x1] * tx
            out[y * w + x] = a * (1.0 - ty) + b * ty
    return out


def _fbm(w, h, base=4, octaves=3, seed=0):
    acc = [0.0] * (w * h)
    amp = 0.55
    tot = 0.0
    for o in range(octaves):
        n = _tileable_noise(w, h, base * (1 << o), base * (1 << o), seed + o * 37)
        for i in range(w * h):
            acc[i] += n[i] * amp
        tot += amp
        amp *= 0.5
    return [v / tot for v in acc]


def _pack_image(name, rgb_srgb, w, h):
    img = bpy.data.images.new(name, width=w, height=h, alpha=False)
    pix = [1.0] * (w * h * 4)
    for i in range(w * h):
        r, g, b = rgb_srgb[i]
        p = i * 4
        pix[p] = max(0.0, min(1.0, r))
        pix[p + 1] = max(0.0, min(1.0, g))
        pix[p + 2] = max(0.0, min(1.0, b))
    img.pixels.foreach_set(pix)
    img.pack()
    return img


def make_mat(name, rgba, metallic=0.0, roughness=0.68, emissive=None, emissive_strength=1.0, alpha=1.0):
    m = bpy.data.materials.new(name=name)
    m.use_nodes = True
    nt = m.node_tree
    bsdf = nt.nodes.get("Principled BSDF")
    bsdf.inputs["Base Color"].default_value = (rgba[0], rgba[1], rgba[2], 1.0)
    bsdf.inputs["Metallic"].default_value = metallic
    bsdf.inputs["Roughness"].default_value = roughness
    if alpha < 0.99:
        bsdf.inputs["Alpha"].default_value = alpha
        m.blend_method = "BLEND"
    if emissive is not None:
        bsdf.inputs["Emission Color"].default_value = (emissive[0], emissive[1], emissive[2], 1.0)
        bsdf.inputs["Emission Strength"].default_value = emissive_strength
    return m


def make_tex_mat(name, rgb_srgb, w, h, metallic=0.0, roughness=0.72):
    m = bpy.data.materials.new(name=name)
    m.use_nodes = True
    nt = m.node_tree
    bsdf = nt.nodes.get("Principled BSDF")
    tex = nt.nodes.new("ShaderNodeTexImage")
    tex.image = _pack_image(f"tex_{name}", rgb_srgb, w, h)
    nt.links.new(tex.outputs["Color"], bsdf.inputs["Base Color"])
    bsdf.inputs["Metallic"].default_value = metallic
    bsdf.inputs["Roughness"].default_value = roughness
    return m


def _gen_charred_batten(w=256, h=256):
    n = _fbm(w, h, 6, 3, seed=11)
    rgb = []
    for y in range(h):
        for x in range(w):
            v = n[y * w + x]
            batten = 1.0 if (x % 32) < 4 else 0.0
            groove = -0.05 if (x % 32) in (4, 31) else 0.0
            base = 0.12 + 0.05 * v + 0.03 * batten + groove
            rgb.append((base * 1.04, base * 1.00, base * 0.96))
    return rgb


def _gen_red_cedar(w=256, h=256):
    n = _fbm(w, h, 4, 3, seed=22)
    rgb = []
    for y in range(h):
        plank = (y // 24) % 7
        seam = -0.10 if (y % 24) == 0 else 0.0
        tone = 0.92 + 0.03 * ((plank * 3) % 5)
        for x in range(w):
            g = n[y * w + x]
            grain = 0.06 * math.sin(x * 0.04 + g * 8.0)
            r = (0.58 + grain) * tone + seam
            gr = (0.34 + grain * 0.7) * tone + seam
            b = (0.18 + grain * 0.4) * tone + seam
            rgb.append((r, gr, b))
    return rgb


def _gen_standing_seam(w=256, h=256):
    n = _fbm(w, h, 8, 2, seed=33)
    rgb = []
    for y in range(h):
        for x in range(w):
            rib = 0.07 if (x % 32) in (0, 1) else (-0.03 if (x % 32) == 2 else 0.0)
            v = 0.15 + 0.025 * n[y * w + x] + rib
            rgb.append((v * 0.98, v * 1.01, v * 1.06))
    return rgb


def _gen_stacked_slate(w=256, h=256):
    n = _fbm(w, h, 8, 3, seed=44)
    rgb = []
    for y in range(h):
        row = y // 16
        seam_y = (y % 16) == 0
        for x in range(w):
            off = (row * 37) % 64
            seam_x = ((x + off) % 64) == 0
            stone_var = (((row * 7 + (x + off) // 64) * 19) % 11) / 11.0
            v = 0.19 + 0.12 * stone_var + 0.05 * n[y * w + x]
            if seam_y or seam_x:
                v *= 0.55
            rgb.append((v * 0.96, v * 0.99, v * 1.04))
    return rgb


def _gen_white_oak(w=256, h=256):
    n = _fbm(w, h, 4, 3, seed=55)
    rgb = []
    for y in range(h):
        plank = y // 20
        seam_y = (y % 20) == 0
        tone = 0.92 + 0.04 * ((plank * 5) % 4)
        for x in range(w):
            seam_x = ((x + plank * 73) % 128) == 0
            grain = 0.04 * math.sin(y * 0.3 + n[y * w + x] * 9.0)
            r = (0.72 + grain) * tone
            g = (0.58 + grain * 0.85) * tone
            b = (0.41 + grain * 0.7) * tone
            if seam_y or seam_x:
                r *= 0.72
                g *= 0.72
                b *= 0.72
            rgb.append((r, g, b))
    return rgb


def _gen_lawn(w=256, h=256):
    n = _fbm(w, h, 8, 4, seed=66)
    rgb = []
    for y in range(h):
        stripe = 0.025 if ((x_s := (y // 32) % 2) == 0) else -0.02
        for x in range(w):
            v = n[y * w + x]
            r = 0.16 + 0.09 * v + stripe * 0.5
            g = 0.34 + 0.14 * v + stripe
            b = 0.13 + 0.06 * v + stripe * 0.4
            rgb.append((r, g, b))
    return rgb


def _gen_concrete(w=256, h=256, tone=0.64):
    n = _fbm(w, h, 6, 3, seed=77)
    rgb = []
    for y in range(h):
        joint_y = (y % 128) == 0
        for x in range(w):
            joint_x = (x % 128) == 0
            v = tone + 0.07 * (n[y * w + x] - 0.5)
            if joint_y or joint_x:
                v *= 0.82
            rgb.append((v * 1.01, v * 1.00, v * 0.97))
    return rgb


def _gen_flagstone(w=256, h=256):
    n = _fbm(w, h, 8, 3, seed=88)
    rgb = []
    for y in range(h):
        row = y // 32
        sy = (y % 32) < 2
        for x in range(w):
            sx = ((x + row * 21) % 48) < 2
            sv = (((row * 5 + (x + row * 21) // 48) * 13) % 9) / 9.0
            v = 0.44 + 0.14 * sv + 0.05 * n[y * w + x]
            if sy or sx:
                v = 0.24
            rgb.append((v * 1.02, v * 1.00, v * 0.96))
    return rgb


def _gen_solar_cells(w=256, h=256):
    rgb = []
    for y in range(h):
        gy = (y % 32) == 0
        for x in range(w):
            gx = (x % 32) == 0
            bus = (x % 16) == 8
            if gx or gy:
                rgb.append((0.68, 0.72, 0.78))
            elif bus:
                rgb.append((0.18, 0.26, 0.42))
            else:
                rgb.append((0.04, 0.08, 0.19))
    return rgb


def init_materials():
    return {
        # Architectural exterior
        "charred_cedar": make_tex_mat("charred_cedar", _gen_charred_batten(), 256, 256, roughness=0.78),
        "red_cedar": make_tex_mat("red_cedar", _gen_red_cedar(), 256, 256, roughness=0.68),
        "standing_seam": make_tex_mat("standing_seam", _gen_standing_seam(), 256, 256, metallic=0.62, roughness=0.38),
        "stacked_slate": make_tex_mat("stacked_slate", _gen_stacked_slate(), 256, 256, roughness=0.84),
        "solar_panel": make_tex_mat("solar_panel", _gen_solar_cells(), 256, 256, metallic=0.35, roughness=0.16),
        "black_steel": make_mat("black_steel", (0.09, 0.10, 0.11), metallic=0.78, roughness=0.34),
        "glass": make_mat("glass", (0.22, 0.34, 0.42), metallic=0.18, roughness=0.06, alpha=0.45),
        "glass_ext": make_mat("glass_ext", (0.14, 0.22, 0.28), metallic=0.25, roughness=0.06, emissive=(0.95, 0.78, 0.48), emissive_strength=0.18),
        "glass_glow": make_mat("glass_glow", (0.98, 0.86, 0.62), roughness=0.15, emissive=(1.0, 0.84, 0.56), emissive_strength=0.65),
        # Site & Landscape
        "lawn": make_tex_mat("lawn", _gen_lawn(), 256, 256, roughness=0.92),
        "driveway": make_tex_mat("driveway", _gen_concrete(tone=0.58), 256, 256, roughness=0.82),
        "flagstone": make_tex_mat("flagstone", _gen_flagstone(), 256, 256, roughness=0.85),
        "mulch": make_mat("mulch", (0.18, 0.12, 0.08), roughness=0.95),
        "soil": make_mat("soil", (0.15, 0.11, 0.08), roughness=0.96),
        "earth_plinth": make_mat("earth_plinth", (0.14, 0.13, 0.11), roughness=0.94),
        # Interior finishes
        "white_oak": make_tex_mat("white_oak", _gen_white_oak(), 256, 256, roughness=0.52),
        "epoxy_garage": make_tex_mat("epoxy_garage", _gen_concrete(tone=0.46), 256, 256, roughness=0.45),
        "tile_bath": make_tex_mat("tile_bath", _gen_concrete(tone=0.78), 256, 256, roughness=0.36),
        "wall_plaster": make_mat("wall_plaster", (0.91, 0.89, 0.85), roughness=0.82),
        "wall_warm_sage": make_mat("wall_warm_sage", (0.68, 0.73, 0.67), roughness=0.80),
        "wall_garage": make_mat("wall_garage", (0.82, 0.81, 0.79), roughness=0.84),
        "quartz": make_mat("quartz", (0.94, 0.93, 0.90), roughness=0.22),
        "walnut": make_mat("walnut", (0.28, 0.18, 0.11), roughness=0.48),
        "fabric_oatmeal": make_mat("fabric_oatmeal", (0.80, 0.77, 0.71), roughness=0.90),
        "fabric_pine": make_mat("fabric_pine", (0.20, 0.34, 0.26), roughness=0.88),
        "fabric_navy": make_mat("fabric_navy", (0.16, 0.23, 0.34), roughness=0.88),
        "fabric_terracotta": make_mat("fabric_terracotta", (0.64, 0.31, 0.22), roughness=0.88),
        "rug_cream": make_mat("rug_cream", (0.86, 0.83, 0.77), roughness=0.95),
        "linen_white": make_mat("linen_white", (0.95, 0.94, 0.92), roughness=0.88),
        "ceramic_white": make_mat("ceramic_white", (0.96, 0.96, 0.95), roughness=0.18),
        "stainless": make_mat("stainless", (0.76, 0.78, 0.80), metallic=0.88, roughness=0.26),
        "brass": make_mat("brass", (0.80, 0.62, 0.31), metallic=0.86, roughness=0.28),
        "copper": make_mat("copper", (0.78, 0.44, 0.25), metallic=0.88, roughness=0.28),
        # Equipment & Tech
        "panel_gray": make_mat("panel_gray", (0.34, 0.36, 0.39), metallic=0.55, roughness=0.42),
        "battery_white": make_mat("battery_white", (0.92, 0.93, 0.94), metallic=0.12, roughness=0.28),
        "rack_black": make_mat("rack_black", (0.08, 0.09, 0.10), metallic=0.65, roughness=0.38),
        "unifi_white": make_mat("unifi_white", (0.94, 0.95, 0.96), roughness=0.24),
        "unifi_blue_led": make_mat("unifi_blue_led", (0.18, 0.62, 1.0), emissive=(0.18, 0.62, 1.0), emissive_strength=3.5),
        "status_green_led": make_mat("status_green_led", (0.20, 0.92, 0.46), emissive=(0.20, 0.92, 0.46), emissive_strength=3.0),
        "valve_red": make_mat("valve_red", (0.84, 0.14, 0.12), metallic=0.35, roughness=0.35),
        "water_tank_blue": make_mat("water_tank_blue", (0.16, 0.38, 0.56), metallic=0.40, roughness=0.36),
        "hvac_charcoal": make_mat("hvac_charcoal", (0.26, 0.28, 0.31), metallic=0.52, roughness=0.44),
        "screen_dark": make_mat("screen_dark", (0.04, 0.05, 0.07), roughness=0.14, emissive=(0.06, 0.14, 0.20), emissive_strength=0.45),
        # Framing
        "lumber": make_mat("lumber", (0.79, 0.64, 0.44), roughness=0.78),
        "steel_beam": make_mat("steel_beam", (0.38, 0.22, 0.18), metallic=0.65, roughness=0.48),
        # Foliage & Seasonal
        "bark_dark": make_mat("bark_dark", (0.24, 0.17, 0.12), roughness=0.94),
        "bark_birch": make_mat("bark_birch", (0.88, 0.86, 0.82), roughness=0.82),
        "foliage_pine": make_mat("foliage_pine", (0.11, 0.26, 0.15), roughness=0.86),
        "foliage_oak": make_mat("foliage_oak", (0.18, 0.38, 0.16), roughness=0.85),
        "foliage_maple": make_mat("foliage_maple", (0.54, 0.14, 0.12), roughness=0.82),
        "foliage_birch": make_mat("foliage_birch", (0.30, 0.50, 0.20), roughness=0.84),
        "foliage_dogwood": make_mat("foliage_dogwood", (0.86, 0.72, 0.78), roughness=0.80),
        "warm_bulb": make_mat("warm_bulb", (1.0, 0.88, 0.62), emissive=(1.0, 0.85, 0.52), emissive_strength=4.2),
        "ember_glow": make_mat("ember_glow", (1.0, 0.42, 0.10), emissive=(1.0, 0.38, 0.08), emissive_strength=4.5),
        "holiday_red": make_mat("holiday_red", (0.84, 0.10, 0.12), roughness=0.30),
        "holiday_gold": make_mat("holiday_gold", (0.94, 0.76, 0.24), metallic=0.75, roughness=0.25, emissive=(0.95, 0.75, 0.25), emissive_strength=1.4),
        "pumpkin_orange": make_mat("pumpkin_orange", (0.90, 0.42, 0.08), roughness=0.58),
        "pumpkin_glow": make_mat("pumpkin_glow", (1.0, 0.62, 0.12), emissive=(1.0, 0.58, 0.10), emissive_strength=4.0),
        "ghost_cyan": make_mat("ghost_cyan", (0.76, 0.96, 1.0), emissive=(0.55, 0.92, 1.0), emissive_strength=3.2, alpha=0.84),
        "rudolph_red": make_mat("rudolph_red", (1.0, 0.10, 0.10), emissive=(1.0, 0.10, 0.10), emissive_strength=6.0),
        "reindeer_brown": make_mat("reindeer_brown", (0.42, 0.27, 0.15), roughness=0.78),
        "snow_white": make_mat("snow_white", (0.96, 0.97, 0.99), roughness=0.65),
    }


# ── Geometry Helpers ─────────────────────────────────────────────────────────
def new_collection(name):
    col = bpy.data.collections.new(name)
    bpy.context.scene.collection.children.link(col)
    return col


def apply_box_uv(mesh, scale=0.5):
    bm = bmesh.new()
    bm.from_mesh(mesh)
    uv_layer = bm.loops.layers.uv.verify()
    for f in bm.faces:
        n = f.normal
        ax, ay, az = abs(n.x), abs(n.y), abs(n.z)
        for loop in f.loops:
            co = loop.vert.co
            if az >= ax and az >= ay:
                loop[uv_layer].uv = (co.x * scale, co.y * scale)
            elif ax >= ay:
                loop[uv_layer].uv = (co.y * scale, co.z * scale)
            else:
                loop[uv_layer].uv = (co.x * scale, co.z * scale)
    bm.to_mesh(mesh)
    bm.free()


def add_box(col, name, center, size, mat, rot_z=0.0, rot_x=0.0, rot_y=0.0, uv_scale=0.5):
    bm = bmesh.new()
    bmesh.ops.create_cube(bm, size=1.0)
    bmesh.ops.scale(bm, vec=Vector(size), verts=bm.verts)
    rot = Matrix.Rotation(rot_z, 4, "Z") @ Matrix.Rotation(rot_y, 4, "Y") @ Matrix.Rotation(rot_x, 4, "X")
    bmesh.ops.transform(bm, matrix=Matrix.Translation(Vector(center)) @ rot, verts=bm.verts)
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    apply_box_uv(mesh, uv_scale)
    mesh.materials.append(mat)
    obj = bpy.data.objects.new(name, mesh)
    col.objects.link(obj)
    return obj


def add_cyl(col, name, center, radius, height, mat, segs=18, rot_x=0.0, rot_y=0.0, rot_z=0.0):
    bm = bmesh.new()
    bmesh.ops.create_cone(bm, cap_ends=True, cap_tris=False, segments=segs, radius1=radius, radius2=radius, depth=height)
    rot = Matrix.Rotation(rot_z, 4, "Z") @ Matrix.Rotation(rot_y, 4, "Y") @ Matrix.Rotation(rot_x, 4, "X")
    bmesh.ops.transform(bm, matrix=Matrix.Translation(Vector(center)) @ rot, verts=bm.verts)
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    mesh.materials.append(mat)
    obj = bpy.data.objects.new(name, mesh)
    col.objects.link(obj)
    return obj


def add_cone(col, name, center, r1, r2, height, mat, segs=16, rot_x=0.0, rot_y=0.0, rot_z=0.0):
    bm = bmesh.new()
    bmesh.ops.create_cone(bm, cap_ends=True, cap_tris=False, segments=segs, radius1=r1, radius2=r2, depth=height)
    rot = Matrix.Rotation(rot_z, 4, "Z") @ Matrix.Rotation(rot_y, 4, "Y") @ Matrix.Rotation(rot_x, 4, "X")
    bmesh.ops.transform(bm, matrix=Matrix.Translation(Vector(center)) @ rot, verts=bm.verts)
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    mesh.materials.append(mat)
    obj = bpy.data.objects.new(name, mesh)
    col.objects.link(obj)
    return obj


def add_sphere(col, name, center, rx, ry, rz, mat, subdiv=2, smooth=False):
    bm = bmesh.new()
    bmesh.ops.create_icosphere(bm, subdivisions=subdiv, radius=1.0)
    bmesh.ops.scale(bm, vec=Vector((rx, ry, rz)), verts=bm.verts)
    bmesh.ops.translate(bm, vec=Vector(center), verts=bm.verts)
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    if smooth:
        for p in mesh.polygons:
            p.use_smooth = True
    mesh.materials.append(mat)
    obj = bpy.data.objects.new(name, mesh)
    col.objects.link(obj)
    return obj


def add_trapezoid_wall(col, name, p0, p1, z0_a, z1_a, z0_b, z1_b, thick, mat, uv_scale=0.45):
    """Watertight vertical wall prism whose top/bottom edges slope between p0 and p1."""
    v0 = Vector((p0[0], p0[1], 0.0))
    v1 = Vector((p1[0], p1[1], 0.0))
    d = v1 - v0
    if d.length < 0.01:
        return
    n = Vector((-d.y, d.x, 0.0)).normalized() * (thick * 0.5)
    bm = bmesh.new()
    pts_f = [
        bm.verts.new((p0[0] + n.x, p0[1] + n.y, z0_a)),
        bm.verts.new((p1[0] + n.x, p1[1] + n.y, z0_b)),
        bm.verts.new((p1[0] + n.x, p1[1] + n.y, z1_b)),
        bm.verts.new((p0[0] + n.x, p0[1] + n.y, z1_a)),
    ]
    pts_b = [
        bm.verts.new((p0[0] - n.x, p0[1] - n.y, z0_a)),
        bm.verts.new((p1[0] - n.x, p1[1] - n.y, z0_b)),
        bm.verts.new((p1[0] - n.x, p1[1] - n.y, z1_b)),
        bm.verts.new((p0[0] - n.x, p0[1] - n.y, z1_a)),
    ]
    bm.faces.new(pts_f)
    bm.faces.new(list(reversed(pts_b)))
    for i in range(4):
        j = (i + 1) % 4
        bm.faces.new((pts_f[i], pts_b[i], pts_b[j], pts_f[j]))
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    apply_box_uv(mesh, uv_scale)
    mesh.materials.append(mat)
    obj = bpy.data.objects.new(name, mesh)
    col.objects.link(obj)
    return obj


def add_sloped_roof_prism(col, name, x0, x1, y0, y1, z_sw, z_se, z_nw, z_ne, thick, mat, uv_scale=0.35):
    """Creates a clean watertight sloped roof slab from 4 corner bottom elevations."""
    bm = bmesh.new()
    v_b = [
        bm.verts.new((x0, y0, z_sw)),
        bm.verts.new((x1, y0, z_se)),
        bm.verts.new((x1, y1, z_ne)),
        bm.verts.new((x0, y1, z_nw)),
    ]
    v_t = [
        bm.verts.new((x0, y0, z_sw + thick)),
        bm.verts.new((x1, y0, z_se + thick)),
        bm.verts.new((x1, y1, z_ne + thick)),
        bm.verts.new((x0, y1, z_nw + thick)),
    ]
    bm.faces.new((v_b[3], v_b[2], v_b[1], v_b[0]))
    bm.faces.new((v_t[0], v_t[1], v_t[2], v_t[3]))
    for i in range(4):
        j = (i + 1) % 4
        bm.faces.new((v_b[i], v_b[j], v_t[j], v_t[i]))
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    apply_box_uv(mesh, uv_scale)
    mesh.materials.append(mat)
    obj = bpy.data.objects.new(name, mesh)
    col.objects.link(obj)
    return obj


def add_wall_with_openings(col, name, p0, p1, z0, h, thick, mat, openings=None, trim_mat=None, glass_mat=None):
    """Build a wall segment along p0->p1 with rectangular door/window openings."""
    openings = sorted(openings or [], key=lambda o: o["t0"])
    v0 = Vector((p0[0], p0[1], 0.0))
    v1 = Vector((p1[0], p1[1], 0.0))
    dv = v1 - v0
    length = dv.length
    if length < 0.01:
        return
    u = dv / length
    ang = math.atan2(u.y, u.x)

    def place_seg(s0, s1, zb, zt, m, suffix):
        seg_l = s1 - s0
        seg_h = zt - zb
        if seg_l < 0.01 or seg_h < 0.01:
            return
        mid = v0 + u * ((s0 + s1) * 0.5)
        add_box(col, f"{name}_{suffix}", (mid.x, mid.y, (zb + zt) * 0.5), (seg_l, thick, seg_h), m, rot_z=ang)

    cur = 0.0
    for idx, op in enumerate(openings):
        t0 = max(0.0, min(length, op["t0"]))
        t1 = max(t0, min(length, op["t1"]))
        oz0 = max(z0, op.get("z0", z0))
        oz1 = min(z0 + h, op.get("z1", z0 + 2.15))
        if t0 > cur + 0.01:
            place_seg(cur, t0, z0, z0 + h, mat, f"p{idx}")
        if oz0 > z0 + 0.01:
            place_seg(t0, t1, z0, oz0, mat, f"sill{idx}")
        if oz1 < z0 + h - 0.01:
            place_seg(t0, t1, oz1, z0 + h, mat, f"hdr{idx}")
        # Glass & black aluminum mullion frame for windows/sliders
        if op.get("kind") in ("window", "slider", "door_glass") and glass_mat is not None:
            mid = v0 + u * ((t0 + t1) * 0.5)
            w_op = t1 - t0
            h_op = oz1 - oz0
            add_box(col, f"{name}_gl{idx}", (mid.x, mid.y, (oz0 + oz1) * 0.5), (w_op - 0.08, 0.03, h_op - 0.08), glass_mat, rot_z=ang)
            if trim_mat is not None:
                # Top, bottom, left, right frame bars
                add_box(col, f"{name}_ft{idx}", (mid.x, mid.y, oz1 - 0.03), (w_op, thick + 0.03, 0.06), trim_mat, rot_z=ang)
                add_box(col, f"{name}_fb{idx}", (mid.x, mid.y, oz0 + 0.03), (w_op, thick + 0.03, 0.06), trim_mat, rot_z=ang)
                pL = v0 + u * (t0 + 0.03)
                pR = v0 + u * (t1 - 0.03)
                add_box(col, f"{name}_fl{idx}", (pL.x, pL.y, (oz0 + oz1) * 0.5), (0.06, thick + 0.03, h_op), trim_mat, rot_z=ang)
                add_box(col, f"{name}_fr{idx}", (pR.x, pR.y, (oz0 + oz1) * 0.5), (0.06, thick + 0.03, h_op), trim_mat, rot_z=ang)
                if w_op > 1.8:
                    add_box(col, f"{name}_fm{idx}", (mid.x, mid.y, (oz0 + oz1) * 0.5), (0.04, thick + 0.02, h_op), trim_mat, rot_z=ang)
        cur = t1
    if cur < length - 0.01:
        place_seg(cur, length, z0, z0 + h, mat, "end")


def export_collection_glb(col, out_path):
    bpy.ops.object.select_all(action="DESELECT")
    objs = list(col.objects)
    if not objs:
        return
    for o in objs:
        o.select_set(True)
    bpy.context.view_layer.objects.active = objs[0]
    os.makedirs(os.path.dirname(out_path), exist_ok=True)
    bpy.ops.export_scene.gltf(
        filepath=out_path,
        export_format="GLB",
        use_selection=True,
        export_apply=True,
        export_yup=True,
        export_materials="EXPORT",
    )


def export_centered_asset_glb(col, out_path):
    """Center collection geometry around origin (0,0,0) and export GLB; returns (size, shift)."""
    objs = list(col.objects)
    if not objs:
        return [0.5, 0.5, 0.5], [0.0, 0.0, 0.0]
    bmin = Vector((1e9, 1e9, 1e9))
    bmax = Vector((-1e9, -1e9, -1e9))
    for o in objs:
        for corner in o.bound_box:
            wc = o.matrix_world @ Vector(corner)
            bmin.x = min(bmin.x, wc.x)
            bmin.y = min(bmin.y, wc.y)
            bmin.z = min(bmin.z, wc.z)
            bmax.x = max(bmax.x, wc.x)
            bmax.y = max(bmax.y, wc.y)
            bmax.z = max(bmax.z, wc.z)
    center = (bmin + bmax) * 0.5
    size = [round(max(0.05, bmax.x - bmin.x), 4), round(max(0.05, bmax.y - bmin.y), 4), round(max(0.05, bmax.z - bmin.z), 4)]
    for o in objs:
        o.location -= center
    bpy.context.view_layer.update()
    export_collection_glb(col, out_path)
    # Remove temporary asset collection objects from master scene so they don't duplicate
    for o in objs:
        bpy.data.objects.remove(o, do_unlink=True)
    bpy.data.collections.remove(col)
    return size, [round(center.x, 4), round(center.y, 4), round(center.z, 4)]


# ── Site Grade Function (gentle Pacific Northwest ridge) ─────────────────────
def site_grade_z(x, y):
    # Flat building pad around [0..21] x [-1..11] at z=-0.16, gently sloping away on outer lot
    dx = max(0.0, -x - 1.5, x - (HOUSE_W + 2.0))
    dy = max(0.0, -y - 2.0, y - (HOUSE_D + 5.0))
    dist = math.hypot(dx, dy)
    slope = -0.025 * dist + 0.14 * math.sin(x * 0.09) * math.cos(y * 0.09) * min(1.0, dist / 6.0)
    return round(-0.16 + slope, 4)


# ── 1. Site & Landscape Terrain ──────────────────────────────────────────────
def build_site_terrain(col, mats):
    # Contoured lawn mesh (-10..32 x -14..24)
    nx, ny = 36, 32
    x0, x1 = -10.0, 32.0
    y0, y1 = -14.0, 24.0
    bm = bmesh.new()
    verts = []
    for j in range(ny + 1):
        row = []
        y = y0 + (y1 - y0) * (j / ny)
        for i in range(nx + 1):
            x = x0 + (x1 - x0) * (i / nx)
            z = site_grade_z(x, y)
            row.append(bm.verts.new((x, y, z)))
        verts.append(row)
    for j in range(ny):
        for i in range(nx):
            bm.faces.new((verts[j][i], verts[j][i + 1], verts[j + 1][i + 1], verts[j + 1][i]))
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    mesh = bpy.data.meshes.new("site_lawn")
    bm.to_mesh(mesh)
    bm.free()
    apply_box_uv(mesh, 0.25)
    mesh.materials.append(mats["lawn"])
    obj = bpy.data.objects.new("site_lawn", mesh)
    col.objects.link(obj)

    # Dark earth plinth border around lot perimeter
    add_box(col, "lot_plinth", (11.0, 5.0, -1.05), (42.0, 38.0, 1.4), mats["earth_plinth"])

    # Concrete foundation stem wall & footing plinth
    add_box(col, "foundation_slab", (HOUSE_W * 0.5, HOUSE_D * 0.5, -0.18), (HOUSE_W + 0.18, HOUSE_D + 0.18, 0.34), mats["stacked_slate"], uv_scale=0.6)

    # Brushed concrete driveway (South approach into 2-car garage)
    add_box(col, "driveway_main", (3.5, -6.8, -0.14), (7.2, 13.6, 0.10), mats["driveway"], uv_scale=0.25)
    add_box(col, "driveway_apron", (8.2, -9.8, -0.14), (4.6, 4.4, 0.10), mats["driveway"], uv_scale=0.25)

    # Architectural stepping-stone front walkway
    for k in range(7):
        wy = -1.2 - k * 1.35
        add_box(col, f"entry_step_{k}", (12.1, wy, -0.11), (2.2, 0.92, 0.08), mats["flagstone"], uv_scale=0.45)

    # Front foundation cedar mulch beds
    add_box(col, "mulch_front_e", (17.4, -1.1, -0.12), (7.2, 1.8, 0.08), mats["mulch"])
    add_box(col, "mulch_front_c", (8.8, -1.1, -0.12), (3.4, 1.8, 0.08), mats["mulch"])

    # Rear Western Red Cedar Timber Deck + Black Steel Pergola (x=11.4..21.8, y=10.2..16.2)
    add_box(col, "rear_cedar_deck", (16.6, 13.2, -0.06), (10.4, 6.0, 0.14), mats["red_cedar"], uv_scale=0.45)
    add_box(col, "deck_step", (16.6, 16.45, -0.14), (4.2, 0.55, 0.10), mats["red_cedar"], uv_scale=0.45)
    # Pergola 4 corner steel posts + perimeter beams + cedar shade louvers
    for px in (11.8, 21.4):
        for py in (10.6, 15.8):
            add_box(col, f"pergola_post_{px:.0f}_{py:.0f}", (px, py, 1.48), (0.14, 0.14, 2.95), mats["black_steel"])
    add_box(col, "pergola_beam_n", (16.6, 15.8, 2.96), (9.8, 0.16, 0.20), mats["black_steel"])
    add_box(col, "pergola_beam_s", (16.6, 10.6, 2.96), (9.8, 0.16, 0.20), mats["black_steel"])
    for i in range(13):
        lx = 12.0 + i * 0.76
        add_box(col, f"pergola_louver_{i}", (lx, 13.2, 3.04), (0.07, 5.4, 0.14), mats["red_cedar"])

    # Flagstone Firepit Courtyard (x=4.0..10.4, y=12.0..18.4)
    add_box(col, "firepit_patio", (7.2, 15.2, -0.11), (6.4, 6.4, 0.10), mats["flagstone"], uv_scale=0.4)
    add_cyl(col, "firepit_ring", (7.2, 15.2, 0.18), 0.72, 0.44, mats["stacked_slate"], segs=24)
    add_cyl(col, "firepit_embers", (7.2, 15.2, 0.34), 0.52, 0.10, mats["ember_glow"], segs=20)
    # 4 cedar Adirondack lounge chairs around firepit
    for idx, (cx, cy, ang) in enumerate([
        (7.2, 13.4, 0.0), (7.2, 17.0, math.pi), (5.4, 15.2, -math.pi / 2), (9.0, 15.2, math.pi / 2),
    ]):
        add_box(col, f"adir_seat_{idx}", (cx, cy, 0.32), (0.68, 0.72, 0.08), mats["red_cedar"], rot_z=ang)
        add_box(col, f"adir_back_{idx}", (cx - 0.26 * math.sin(ang), cy - 0.26 * math.cos(ang), 0.68), (0.64, 0.08, 0.72), mats["red_cedar"], rot_z=ang, rot_x=-0.22)
        add_box(col, f"adir_legL_{idx}", (cx, cy, 0.16), (0.68, 0.66, 0.24), mats["black_steel"], rot_z=ang)

    # 3 Raised Cedar Vegetable Garden Beds (East yard x=23.2..27.4, y=3.6..10.4)
    for bi, by in enumerate([4.6, 7.0, 9.4]):
        add_box(col, f"garden_frame_{bi}", (25.2, by, 0.24), (3.2, 1.35, 0.56), mats["red_cedar"])
        add_box(col, f"garden_soil_{bi}", (25.2, by, 0.44), (3.0, 1.15, 0.20), mats["soil"])
        for gi in range(5):
            add_sphere(col, f"garden_veg_{bi}_{gi}", (24.0 + gi * 0.6, by + (0.18 if gi % 2 else -0.18), 0.62), 0.22, 0.22, 0.18, mats["foliage_oak"], subdiv=1)

    # Foundation evergreen shrubs along front & side beds
    for si, (sx, sy, sr) in enumerate([
        (14.8, -1.0, 0.48), (16.4, -1.1, 0.55), (18.2, -1.0, 0.50), (20.0, -1.1, 0.58),
        (8.0, -1.0, 0.46), (9.6, -1.1, 0.52), (-1.0, 3.0, 0.54), (-1.0, 6.2, 0.50),
    ]):
        add_sphere(col, f"shrub_{si}", (sx, sy, 0.28), sr, sr * 0.92, sr * 0.72, mats["foliage_pine"], subdiv=2)


# ── 2. Structural Framing Peel-Back Layer ────────────────────────────────────
def build_structural_framing(col, mats):
    # Steel W10 primary ridge/floor girders & pipe columns
    add_box(col, "beam_main_y4", (10.5, 4.2, 3.02), (20.6, 0.18, 0.24), mats["steel_beam"])
    add_box(col, "beam_main_x13", (13.8, 5.1, 3.02), (0.18, 9.8, 0.24), mats["steel_beam"])
    add_box(col, "beam_gr_ridge", (17.4, 5.1, 6.75), (0.20, 10.0, 0.28), mats["steel_beam"])
    for ci, (cx, cy, ch) in enumerate([
        (7.0, 4.2, 2.95), (10.4, 4.2, 2.95), (13.8, 0.2, 5.8), (13.8, 4.2, 5.8), (13.8, 10.0, 5.8), (20.8, 4.2, 5.8),
    ]):
        add_cyl(col, f"steel_col_{ci}", (cx, cy, ch * 0.5), 0.06, ch, mats["steel_beam"], segs=12)

    # Perimeter floor joists @ 0.60m spacing for upper floor deck (x=0..15.6)
    for j in range(26):
        jx = 0.2 + j * 0.60
        add_box(col, f"joist_upper_{j}", (jx, 5.1, 3.04), (0.05, 9.9, 0.24), mats["lumber"])

    # Perimeter rim boards & exterior wall studs (sampled cleanly for X-ray readability)
    add_box(col, "rim_s", (HOUSE_W * 0.5, 0.08, 3.04), (HOUSE_W, 0.06, 0.26), mats["lumber"])
    add_box(col, "rim_n", (HOUSE_W * 0.5, HOUSE_D - 0.08, 3.04), (HOUSE_W, 0.06, 0.26), mats["lumber"])
    for i in range(18):
        sx = 0.2 + i * 1.2
        add_box(col, f"stud_s_{i}", (sx, 0.08, 1.48), (0.05, 0.14, 2.90), mats["lumber"])
        add_box(col, f"stud_n_{i}", (sx, HOUSE_D - 0.08, 1.48), (0.05, 0.14, 2.90), mats["lumber"])
    for j in range(9):
        sy = 0.2 + j * 1.2
        add_box(col, f"stud_w_{j}", (0.08, sy, 1.48), (0.14, 0.05, 2.90), mats["lumber"])
        add_box(col, f"stud_e_{j}", (HOUSE_W - 0.08, sy, 2.95), (0.14, 0.05, 5.85), mats["lumber"])

    # Upper roof rafters (sloped)
    for i in range(15):
        rx = 0.3 + i * 1.12
        add_box(col, f"rafter_main_{i}", (rx, 5.1, 6.72), (0.06, 10.6, 0.22), mats["lumber"], rot_x=0.13)
    for j in range(9):
        ry = 0.5 + j * 1.15
        add_box(col, f"rafter_gr_{j}", (17.4, ry, 6.88), (7.6, 0.06, 0.22), mats["lumber"], rot_y=-0.22)


# ── 3. Room Shell Builder (Ground & Upper Floors) ────────────────────────────
def build_room_shell(col, prefix, x0, x1, y0, y1, z0, h, floor_mat, wall_mat, mats,
                     skip_walls=None, openings_by_wall=None):
    skip = set(skip_walls or [])
    ops = openings_by_wall or {}
    cx, cy = (x0 + x1) * 0.5, (y0 + y1) * 0.5
    rw, rd = x1 - x0, y1 - y0
    # Floor slab (top surface flush at z0)
    add_box(col, f"{prefix}_floor", (cx, cy, z0 - 0.04), (rw, rd, 0.08), floor_mat, uv_scale=0.5)

    if "south" not in skip:
        t = WALL_EXT if abs(y0) < 0.05 else WALL_INT
        add_wall_with_openings(col, f"{prefix}_ws", (x0, y0), (x1, y0), z0, h, t, wall_mat, ops.get("south"), mats["black_steel"], mats["glass"])
    if "north" not in skip:
        t = WALL_EXT if abs(y1 - HOUSE_D) < 0.05 else WALL_INT
        add_wall_with_openings(col, f"{prefix}_wn", (x0, y1), (x1, y1), z0, h, t, wall_mat, ops.get("north"), mats["black_steel"], mats["glass"])
    if "west" not in skip:
        t = WALL_EXT if abs(x0) < 0.05 else WALL_INT
        add_wall_with_openings(col, f"{prefix}_ww", (x0, y0), (x0, y1), z0, h, t, wall_mat, ops.get("west"), mats["black_steel"], mats["glass"])
    if "east" not in skip:
        t = WALL_EXT if abs(x1 - HOUSE_W) < 0.05 else WALL_INT
        add_wall_with_openings(col, f"{prefix}_we", (x1, y0), (x1, y1), z0, h, t, wall_mat, ops.get("east"), mats["black_steel"], mats["glass"])


def build_all_rooms(mats, rooms_dir):
    room_specs = [
        # Ground Floor (z = 0.0)
        ("rm_garage", "2-Car EV Garage", "fl_ground", 0.0, 7.0, 0.0, 7.2, GROUND_Z, GROUND_H, "epoxy_garage", "wall_garage",
         [], {
             "south": [{"t0": 0.9, "t1": 6.1, "z0": 0.0, "z1": 2.35, "kind": "door"}],
             "east": [{"t0": 4.8, "t1": 5.8, "z0": 0.0, "z1": 2.15, "kind": "door"}],
             "west": [{"t0": 2.2, "t1": 4.0, "z0": 1.2, "z1": 2.3, "kind": "window"}],
         }),
        ("rm_office", "Studio Office", "fl_ground", 0.0, 4.4, 7.2, 10.2, GROUND_Z, GROUND_H, "white_oak", "wall_warm_sage",
         ["south"], {
             "north": [{"t0": 0.9, "t1": 3.5, "z0": 0.75, "z1": 2.45, "kind": "window"}],
             "west": [{"t0": 0.8, "t1": 2.2, "z0": 0.75, "z1": 2.45, "kind": "window"}],
         }),
        ("rm_powder", "Powder Room", "fl_ground", 4.4, 7.0, 7.2, 10.2, GROUND_Z, GROUND_H, "tile_bath", "wall_plaster",
         ["south", "west"], {
             "north": [{"t0": 0.9, "t1": 1.7, "z0": 1.45, "z1": 2.35, "kind": "window"}],
             "east": [{"t0": 0.4, "t1": 1.3, "z0": 0.0, "z1": 2.15, "kind": "door"}],
         }),
        ("rm_mech", "Mechanical & Network Room", "fl_ground", 7.0, 10.4, 0.0, 4.2, GROUND_Z, GROUND_H, "epoxy_garage", "wall_garage",
         ["west"], {
             "north": [{"t0": 1.2, "t1": 2.1, "z0": 0.0, "z1": 2.15, "kind": "door"}],
         }),
        ("rm_mudroom", "Mudroom & Laundry", "fl_ground", 7.0, 10.4, 4.2, 7.2, GROUND_Z, GROUND_H, "tile_bath", "wall_plaster",
         ["west", "south"], {
             "east": [{"t0": 0.6, "t1": 2.2, "z0": 0.0, "z1": 2.30, "kind": "door"}],
         }),
        ("rm_foyer", "Foyer & Stairwell", "fl_ground", 10.4, 13.8, 0.0, 4.2, GROUND_Z, GROUND_H, "white_oak", "wall_plaster",
         ["west", "east", "north"], {
             "south": [{"t0": 0.9, "t1": 2.5, "z0": 0.0, "z1": 2.45, "kind": "door_glass"}],
         }),
        ("rm_kitchen", "Chef's Kitchen", "fl_ground", 10.4, 16.2, 4.2, 10.2, GROUND_Z, GROUND_H, "white_oak", "wall_plaster",
         ["west", "east", "south"], {
             "north": [{"t0": 1.4, "t1": 4.4, "z0": 1.05, "z1": 2.40, "kind": "window"}],
         }),
        ("rm_great_room", "Double-Height Great Room", "fl_ground", 13.8, 21.0, 0.0, 6.2, GROUND_Z, GREAT_H, "white_oak", "wall_plaster",
         ["west", "north"], {
             "south": [
                 {"t0": 0.8, "t1": 3.4, "z0": 0.45, "z1": 2.55, "kind": "window"},
                 {"t0": 4.0, "t1": 6.4, "z0": 0.45, "z1": 2.55, "kind": "window"},
                 {"t0": 1.0, "t1": 6.2, "z0": 3.45, "z1": 5.35, "kind": "window"},
             ],
             "east": [
                 {"t0": 0.4, "t1": 1.8, "z0": 0.45, "z1": 2.55, "kind": "window"},
                 {"t0": 4.4, "t1": 5.8, "z0": 0.45, "z1": 2.55, "kind": "window"},
             ],
         }),
        ("rm_dining", "Dining Room", "fl_ground", 16.2, 21.0, 6.2, 10.2, GROUND_Z, GROUND_H, "white_oak", "wall_plaster",
         ["west", "south"], {
             "north": [{"t0": 0.6, "t1": 4.2, "z0": 0.0, "z1": 2.45, "kind": "slider"}],
             "east": [{"t0": 0.8, "t1": 3.2, "z0": 0.65, "z1": 2.45, "kind": "window"}],
         }),
        # Upper Floor (z = 3.15)
        ("rm_primary_bed", "Primary Suite", "fl_upper", 0.0, 6.6, 0.0, 5.8, UPPER_Z, UPPER_H, "white_oak", "wall_warm_sage",
         [], {
             "south": [{"t0": 1.2, "t1": 5.4, "z0": UPPER_Z + 0.55, "z1": UPPER_Z + 2.35, "kind": "window"}],
             "west": [{"t0": 1.4, "t1": 4.2, "z0": UPPER_Z + 0.55, "z1": UPPER_Z + 2.35, "kind": "window"}],
             "north": [{"t0": 4.8, "t1": 5.8, "z0": UPPER_Z, "z1": UPPER_Z + 2.15, "kind": "door"}],
             "east": [{"t0": 1.2, "t1": 2.2, "z0": UPPER_Z, "z1": UPPER_Z + 2.15, "kind": "door"}],
         }),
        ("rm_primary_bath", "Primary Spa Bath", "fl_upper", 0.0, 4.8, 5.8, 10.2, UPPER_Z, UPPER_H, "tile_bath", "wall_plaster",
         ["south"], {
             "north": [{"t0": 1.0, "t1": 3.6, "z0": UPPER_Z + 1.10, "z1": UPPER_Z + 2.30, "kind": "window"}],
             "west": [{"t0": 1.2, "t1": 2.8, "z0": UPPER_Z + 1.10, "z1": UPPER_Z + 2.30, "kind": "window"}],
         }),
        ("rm_loft", "Gallery Loft & Overlook", "fl_upper", 6.6, 13.8, 0.0, 4.4, UPPER_Z, UPPER_H, "white_oak", "wall_plaster",
         ["west", "east"], {
             "south": [{"t0": 1.6, "t1": 5.6, "z0": UPPER_Z + 0.65, "z1": UPPER_Z + 2.35, "kind": "window"}],
             "north": [{"t0": 1.0, "t1": 2.0, "z0": UPPER_Z, "z1": UPPER_Z + 2.15, "kind": "door"},
                       {"t0": 4.6, "t1": 5.6, "z0": UPPER_Z, "z1": UPPER_Z + 2.15, "kind": "door"}],
         }),
        ("rm_kids_bed", "Kids' Bedroom", "fl_upper", 4.8, 10.4, 5.8, 10.2, UPPER_Z, UPPER_H, "white_oak", "wall_plaster",
         ["west"], {
             "north": [{"t0": 1.4, "t1": 4.2, "z0": UPPER_Z + 0.65, "z1": UPPER_Z + 2.35, "kind": "window"}],
             "south": [{"t0": 2.2, "t1": 3.2, "z0": UPPER_Z, "z1": UPPER_Z + 2.15, "kind": "door"}],
         }),
        ("rm_guest_bed", "Guest Suite", "fl_upper", 10.4, 15.6, 4.4, 10.2, UPPER_Z, UPPER_H, "white_oak", "wall_plaster",
         ["west", "south"], {
             "north": [{"t0": 1.2, "t1": 4.0, "z0": UPPER_Z + 0.65, "z1": UPPER_Z + 2.35, "kind": "window"}],
         }),
    ]

    rooms_out = []
    for rid, rname, fid, x0, x1, y0, y1, z0, h, fmat, wmat, skip, ops in room_specs:
        col = new_collection(rid)
        build_room_shell(col, rid, x0, x1, y0, y1, z0, h, mats[fmat], mats[wmat], mats, skip, ops)
        # Architectural built-in room details
        if rid == "rm_foyer":
            # Floating white-oak open-riser staircase ascending West->East along North wall
            for step in range(14):
                sx = 10.7 + step * 0.21
                sz = 0.20 + step * 0.22
                add_box(col, f"stair_tread_{step}", (sx, 3.45, sz), (0.28, 1.05, 0.06), mats["white_oak"])
            add_box(col, "stair_stringer", (12.1, 3.45, 1.65), (3.4, 0.14, 0.18), mats["black_steel"], rot_y=-0.78)
        elif rid == "rm_loft":
            # Glass & black-steel overlook balustrade at x=13.75 looking into Great Room
            add_box(col, "loft_rail_top", (13.75, 2.2, UPPER_Z + 1.06), (0.06, 4.2, 0.05), mats["black_steel"])
            add_box(col, "loft_rail_glass", (13.75, 2.2, UPPER_Z + 0.54), (0.02, 4.1, 0.96), mats["glass"])
        elif rid == "rm_great_room":
            # Floor-to-ceiling stacked-slate fireplace chase on East wall + woven wool rug
            add_box(col, "gr_fp_chase", (20.52, 3.1, 2.95), (0.68, 2.10, 5.85), mats["stacked_slate"], uv_scale=0.6)
            add_box(col, "gr_fp_hearth", (20.25, 3.1, 0.22), (0.72, 2.35, 0.44), mats["stacked_slate"], uv_scale=0.6)
            add_box(col, "gr_fp_firebox", (20.16, 3.1, 0.85), (0.14, 1.25, 0.55), mats["ember_glow"])
            add_box(col, "gr_fp_mantel", (20.12, 3.1, 1.38), (0.28, 2.20, 0.12), mats["walnut"])
            add_box(col, "gr_wool_rug", (17.55, 3.10, 0.015), (3.6, 3.2, 0.025), mats["rug_cream"])
        elif rid == "rm_garage":
            # Insulated modern dark-bronze flush-panel garage door with top clerestory glass strip
            add_box(col, "gar_door_panel", (3.5, 0.06, 1.18), (5.16, 0.06, 2.32), mats["charred_cedar"], uv_scale=0.5)
            for gi in range(5):
                add_box(col, f"gar_door_gl_{gi}", (1.55 + gi * 0.98, 0.05, 2.02), (0.72, 0.08, 0.34), mats["glass"])

        glb_path = os.path.join(rooms_dir, f"{rid}.glb")
        export_collection_glb(col, glb_path)
        rooms_out.append({
            "id": rid,
            "name": rname,
            "floor_id": fid,
            "layer": "architectural",
            "glb_path": glb_path,
            "bounds_min": [round(x0, 3), round(y0, 3), round(z0, 3)],
            "bounds_max": [round(x1, 3), round(y1, 3), round(z0 + h, 3)],
        })
    return rooms_out


# ── 4. Exterior Architectural Shell, Roofs & Solar PV Array ──────────────────
def build_exterior_shell(col, mats):
    # True architectural facade cladding WITH matching cutouts for every door, window, garage & slider!
    # 1) South Facade — Ground Floor (Garage door cutout + Entry cedar glass door + Great Room window wall)
    add_wall_with_openings(
        col, "ext_s_gar", (0.0, -0.14), (7.0, -0.14), 0.0, 3.05, 0.08, mats["charred_cedar"],
        openings=[{"t0": 0.9, "t1": 6.1, "z0": 0.0, "z1": 2.35, "kind": "door"}],
        trim_mat=mats["black_steel"], glass_mat=mats["glass_ext"],
    )
    add_wall_with_openings(
        col, "ext_s_entry", (7.0, -0.14), (13.8, -0.14), 0.0, 3.05, 0.08, mats["red_cedar"],
        openings=[{"t0": 4.3, "t1": 5.9, "z0": 0.0, "z1": 2.45, "kind": "door_glass"}],
        trim_mat=mats["black_steel"], glass_mat=mats["glass_ext"],
    )
    add_wall_with_openings(
        col, "ext_s_gr_lower", (13.8, -0.14), (21.0, -0.14), 0.0, 3.05, 0.09, mats["stacked_slate"],
        openings=[
            {"t0": 0.8, "t1": 3.4, "z0": 0.45, "z1": 2.55, "kind": "window"},
            {"t0": 4.0, "t1": 6.4, "z0": 0.45, "z1": 2.55, "kind": "window"},
        ],
        trim_mat=mats["black_steel"], glass_mat=mats["glass_ext"],
    )
    # South Facade — Upper Floor (Primary Suite & Loft windows in Western Red Cedar + Great Room upper clerestory)
    add_wall_with_openings(
        col, "ext_s_upper_cedar", (0.0, -0.14), (13.8, -0.14), 3.05, 2.95, 0.08, mats["red_cedar"],
        openings=[
            {"t0": 1.2, "t1": 5.4, "z0": UPPER_Z + 0.55, "z1": UPPER_Z + 2.35, "kind": "window"},
            {"t0": 8.2, "t1": 12.2, "z0": UPPER_Z + 0.65, "z1": UPPER_Z + 2.35, "kind": "window"},
        ],
        trim_mat=mats["black_steel"], glass_mat=mats["glass_ext"],
    )
    add_wall_with_openings(
        col, "ext_s_gr_upper", (13.8, -0.14), (21.0, -0.14), 3.05, 3.15, 0.08, mats["charred_cedar"],
        openings=[{"t0": 1.0, "t1": 6.2, "z0": 3.45, "z1": 5.35, "kind": "window"}],
        trim_mat=mats["black_steel"], glass_mat=mats["glass_ext"],
    )

    # 2) North Facade (Rear Deck View) — Ground & Upper with full slider & window cutouts
    add_wall_with_openings(
        col, "ext_n_lower", (0.0, HOUSE_D + 0.14), (21.0, HOUSE_D + 0.14), 0.0, 3.05, 0.08, mats["charred_cedar"],
        openings=[
            {"t0": 0.9, "t1": 3.5, "z0": 0.75, "z1": 2.45, "kind": "window"},
            {"t0": 5.3, "t1": 6.1, "z0": 1.45, "z1": 2.35, "kind": "window"},
            {"t0": 11.8, "t1": 14.8, "z0": 1.05, "z1": 2.40, "kind": "window"},
            {"t0": 16.8, "t1": 20.4, "z0": 0.0, "z1": 2.45, "kind": "slider"},
        ],
        trim_mat=mats["black_steel"], glass_mat=mats["glass_ext"],
    )
    add_wall_with_openings(
        col, "ext_n_upper", (0.0, HOUSE_D + 0.14), (15.6, HOUSE_D + 0.14), 3.05, 2.95, 0.08, mats["charred_cedar"],
        openings=[
            {"t0": 1.0, "t1": 3.6, "z0": UPPER_Z + 1.10, "z1": UPPER_Z + 2.30, "kind": "window"},
            {"t0": 6.2, "t1": 9.0, "z0": UPPER_Z + 0.65, "z1": UPPER_Z + 2.35, "kind": "window"},
            {"t0": 11.6, "t1": 14.4, "z0": UPPER_Z + 0.65, "z1": UPPER_Z + 2.35, "kind": "window"},
        ],
        trim_mat=mats["black_steel"], glass_mat=mats["glass_ext"],
    )
    # Rear North wall above Dining Room (matching Great Room pavilion height)
    add_wall_with_openings(
        col, "ext_n_gr_upper", (15.6, HOUSE_D + 0.14), (21.0, HOUSE_D + 0.14), 3.05, 3.15, 0.08, mats["red_cedar"],
        openings=[{"t0": 0.9, "t1": 4.5, "z0": 3.55, "z1": 5.35, "kind": "window"}],
        trim_mat=mats["black_steel"], glass_mat=mats["glass_ext"],
    )

    # 3) West & East Facades with cutouts
    add_wall_with_openings(
        col, "ext_w_lower", (-0.14, 0.0), (-0.14, HOUSE_D), 0.0, 3.05, 0.08, mats["charred_cedar"],
        openings=[
            {"t0": 2.2, "t1": 4.0, "z0": 1.20, "z1": 2.30, "kind": "window"},
            {"t0": 8.0, "t1": 9.4, "z0": 0.75, "z1": 2.45, "kind": "window"},
        ],
        trim_mat=mats["black_steel"], glass_mat=mats["glass_ext"],
    )
    add_wall_with_openings(
        col, "ext_w_upper", (-0.14, 0.0), (-0.14, HOUSE_D), 3.05, 2.95, 0.08, mats["charred_cedar"],
        openings=[
            {"t0": 1.4, "t1": 4.2, "z0": UPPER_Z + 0.55, "z1": UPPER_Z + 2.35, "kind": "window"},
            {"t0": 7.0, "t1": 8.6, "z0": UPPER_Z + 1.10, "z1": UPPER_Z + 2.30, "kind": "window"},
        ],
        trim_mat=mats["black_steel"], glass_mat=mats["glass_ext"],
    )
    add_wall_with_openings(
        col, "ext_e_pavilion", (HOUSE_W + 0.14, 0.0), (HOUSE_W + 0.14, HOUSE_D), 0.0, 6.20, 0.08, mats["charred_cedar"],
        openings=[
            {"t0": 0.4, "t1": 1.8, "z0": 0.45, "z1": 2.55, "kind": "window"},
            {"t0": 4.4, "t1": 5.8, "z0": 0.45, "z1": 2.55, "kind": "window"},
            {"t0": 7.0, "t1": 9.4, "z0": 0.65, "z1": 2.45, "kind": "window"},
        ],
        trim_mat=mats["black_steel"], glass_mat=mats["glass_ext"],
    )

    # 4) Watertight Sloped Clerestory Infill Walls closing every gap beneath the shed roofs!
    # Main Upper Roof plane: z(y) = 5.95 + (y + 0.75) / 11.70 * 1.50  (at y=0 -> 6.05, at y=10.2 -> 7.35)
    add_trapezoid_wall(col, "clerestory_main_w", (-0.08, 0.0), (-0.08, HOUSE_D), 5.90, 6.08, 5.90, 7.38, 0.22, mats["charred_cedar"])
    add_trapezoid_wall(col, "clerestory_main_e", (15.55, 0.0), (15.55, HOUSE_D), 5.90, 6.08, 5.90, 7.38, 0.22, mats["charred_cedar"])
    add_wall_with_openings(
        col, "clerestory_main_n", (0.0, HOUSE_D + 0.08), (15.6, HOUSE_D + 0.08), 5.95, 1.42, 0.20, mats["red_cedar"],
        openings=[
            {"t0": 1.4, "t1": 5.6, "z0": 6.20, "z1": 7.05, "kind": "window"},
            {"t0": 7.4, "t1": 14.0, "z0": 6.20, "z1": 7.05, "kind": "window"},
        ],
        trim_mat=mats["black_steel"], glass_mat=mats["glass_ext"],
    )
    # Great Room Pavilion Roof plane: z(x) = 6.15 + (x - 13.55) / 8.25 * 1.60  (at x=13.8 -> 6.20, at x=21.0 -> 7.60)
    add_trapezoid_wall(col, "clerestory_gr_s", (13.8, -0.08), (HOUSE_W, -0.08), 5.95, 6.22, 5.95, 7.62, 0.22, mats["charred_cedar"])
    add_trapezoid_wall(col, "clerestory_gr_n", (13.8, HOUSE_D + 0.08), (HOUSE_W, HOUSE_D + 0.08), 5.95, 6.22, 5.95, 7.62, 0.22, mats["red_cedar"])
    add_wall_with_openings(
        col, "clerestory_gr_e", (HOUSE_W + 0.08, 0.0), (HOUSE_W + 0.08, HOUSE_D), 6.00, 1.62, 0.20, mats["charred_cedar"],
        openings=[{"t0": 1.4, "t1": 8.8, "z0": 6.30, "z1": 7.25, "kind": "window"}],
        trim_mat=mats["black_steel"], glass_mat=mats["glass_ext"],
    )

    # Architectural horizontal steel drip-edge fascia accent between ground and upper stories
    add_box(col, "belly_band_s", (7.0, -0.18, 3.04), (14.2, 0.08, 0.08), mats["black_steel"])
    add_box(col, "belly_band_n", (10.5, HOUSE_D + 0.18, 3.04), (21.2, 0.08, 0.08), mats["black_steel"])

    # Architectural Front Entry Timber Canopy (x=9.8..14.4, y=-2.3..0.0)
    add_box(col, "front_canopy_roof", (12.1, -1.15, 2.92), (4.8, 2.35, 0.22), mats["standing_seam"], uv_scale=0.4)
    add_box(col, "front_canopy_soffit", (12.1, -1.15, 2.79), (4.6, 2.15, 0.05), mats["red_cedar"], uv_scale=0.5)
    add_box(col, "front_canopy_col_w", (10.0, -2.15, 1.40), (0.16, 0.16, 2.84), mats["black_steel"])
    add_box(col, "front_canopy_col_e", (14.2, -2.15, 1.40), (0.16, 0.16, 2.84), mats["black_steel"])
    # Warm recessed entry soffit lights
    for lx in (11.1, 12.1, 13.1):
        add_cyl(col, f"entry_downlight_{lx:.1f}", (lx, -1.15, 2.76), 0.07, 0.03, mats["warm_bulb"], segs=12)

    # Asymmetric Modern Standing-Seam Charcoal Metal Roofs
    # 1) Main Upper Wing shed roof (rising South->North: z=5.95 at y=-0.7 -> z=7.45 at y=10.9)
    add_sloped_roof_prism(
        col, "roof_main_upper",
        -0.75, 15.95, -0.75, 10.95,
        5.95, 5.95, 7.45, 7.45,
        0.26, mats["standing_seam"], uv_scale=0.35,
    )
    # 2) Double-Height Great Room / Dining Pavilion contrasting shed roof (rising West->East: z=6.15 -> z=7.75)
    add_sloped_roof_prism(
        col, "roof_great_pavilion",
        13.55, 21.80, -0.75, 10.95,
        6.15, 7.75, 6.15, 7.75,
        0.26, mats["standing_seam"], uv_scale=0.35,
    )
    # Cedar soffits under front overhang
    add_box(col, "soffit_main_front", (7.6, -0.38, 5.92), (16.5, 0.72, 0.05), mats["red_cedar"])

    # 12-Panel Rooftop Solar PV Array mounted cleanly on South-facing upper roof plane (2 rows x 6 panels)
    roof_slope = math.atan2(7.45 - 5.95, 10.95 - (-0.75))  # ~0.127 rad
    for row in range(2):
        py = 2.4 + row * 2.25
        pz = 5.95 + (py - (-0.75)) / 11.70 * 1.50 + 0.34
        for c in range(6):
            px = 2.0 + c * 1.95
            add_box(col, f"solar_pv_{row}_{c}", (px, py, pz), (1.72, 1.98, 0.05), mats["solar_panel"], rot_x=roof_slope, uv_scale=0.8)
            add_box(col, f"solar_frame_{row}_{c}", (px, py, pz - 0.02), (1.76, 2.02, 0.03), mats["black_steel"], rot_x=roof_slope)

    # Warm exterior architectural sconces flanking garage, front door & rear deck
    for idx, (sx, sy, sz) in enumerate([
        (0.55, -0.22, 1.85), (6.45, -0.22, 1.85),
        (10.75, -0.22, 1.85), (13.35, -0.22, 1.85),
        (16.4, HOUSE_D + 0.22, 1.95), (20.6, HOUSE_D + 0.22, 1.95),
    ]):
        add_box(col, f"ext_sconce_body_{idx}", (sx, sy, sz), (0.10, 0.12, 0.28), mats["black_steel"])
        add_box(col, f"ext_sconce_glow_{idx}", (sx, sy, sz), (0.07, 0.13, 0.20), mats["warm_bulb"])


# ── 5. Realistic 4-Season Botanical Trees ────────────────────────────────────
TREE_SPECIES = {
    "douglas_fir": {"scientific": "Pseudotsuga menziesii", "foliage_type": "evergreen", "mat": "foliage_pine"},
    "red_oak": {"scientific": "Quercus rubra", "foliage_type": "deciduous", "mat": "foliage_oak"},
    "japanese_maple": {"scientific": "Acer palmatum", "foliage_type": "deciduous", "mat": "foliage_maple"},
    "paper_birch": {"scientific": "Betula papyrifera", "foliage_type": "deciduous", "mat": "foliage_birch"},
    "dogwood": {"scientific": "Cornus florida", "foliage_type": "deciduous", "mat": "foliage_dogwood"},
}


def build_tree_seasonal_states(sp_id):
    if sp_id == "douglas_fir":
        return {
            "spring": {"foliage_hex": "#2A5E35", "opacity": 1.0, "scale_z": 1.0},
            "summer": {"foliage_hex": "#1B4626", "opacity": 1.0, "scale_z": 1.0},
            "autumn": {"foliage_hex": "#1E4A29", "opacity": 1.0, "scale_z": 1.0},
            "winter": {"foliage_hex": "#264B32", "opacity": 1.0, "scale_z": 1.0, "snow_cap": True},
        }
    palettes = {
        "red_oak":       ("#568B3C", "#2F6828", "#B8421B", "#6B5B4A"),
        "japanese_maple":("#A82D2B", "#7E1F1E", "#D9381E", "#5E4B42"),
        "paper_birch":   ("#68A642", "#478532", "#E6B422", "#8E8A82"),
        "dogwood":       ("#E8B8C8", "#3E7A34", "#9E2B3B", "#6A5B50"),
    }
    sp, su, au, wi = palettes[sp_id]
    return {
        "spring": {"foliage_hex": sp, "opacity": 1.0, "scale_z": 1.0},
        "summer": {"foliage_hex": su, "opacity": 1.0, "scale_z": 1.0},
        "autumn": {"foliage_hex": au, "opacity": 0.96, "scale_z": 1.0},
        "winter": {"foliage_hex": wi, "opacity": 0.14, "scale_z": 0.95},
    }


def build_tree_glb(aid, sp_id, height_m, radius_m, seed, mats, out_path):
    rng = random.Random(seed)
    col = new_collection(f"tmp_{aid}")
    bark = mats["bark_birch"] if sp_id == "paper_birch" else mats["bark_dark"]
    fol = mats[TREE_SPECIES[sp_id]["mat"]]
    is_conifer = TREE_SPECIES[sp_id]["foliage_type"] == "evergreen"

    if is_conifer:
        add_cone(col, "TreeTrunk", (0.0, 0.0, height_m * 0.42), radius_m * 0.16, 0.05, height_m * 0.84, bark, segs=10)
        tiers = 6
        for t in range(tiers):
            frac = t / (tiers - 1)
            tz = height_m * (0.28 + 0.64 * frac)
            tr = radius_m * (1.0 - 0.72 * frac) * rng.uniform(0.92, 1.08)
            th = height_m * (0.28 - 0.08 * frac)
            add_cone(col, f"TreeNeedles_{t}", (0.0, 0.0, tz), tr, tr * 0.12, th, fol, segs=11)
    else:
        trunk_h = height_m * 0.44
        add_cone(col, "TreeTrunk", (0.0, 0.0, trunk_h * 0.5), radius_m * 0.14, radius_m * 0.08, trunk_h, bark, segs=10)
        # Main boughs + multi-cluster organic smooth-shaded canopy
        for b in range(7):
            ang = (b / 7.0) * math.tau + rng.uniform(-0.25, 0.25)
            bx = math.cos(ang) * radius_m * rng.uniform(0.32, 0.48)
            by = math.sin(ang) * radius_m * rng.uniform(0.32, 0.48)
            bz = trunk_h + height_m * rng.uniform(0.14, 0.36)
            add_sphere(col, f"TreeFoliage_{b}", (bx, by, bz), radius_m * 0.52, radius_m * 0.48, height_m * 0.24, fol, subdiv=2, smooth=True)
        add_sphere(col, "TreeFoliage_top", (0.0, 0.0, trunk_h + height_m * 0.38), radius_m * 0.58, radius_m * 0.56, height_m * 0.26, fol, subdiv=2, smooth=True)

    return export_centered_asset_glb(col, out_path)


# ── 6. Equipment, Furniture & Seasonal Actor GLB Minting ─────────────────────
def mint_box_asset(models_dir, aid, parts, mats):
    """Build a multi-part origin-centered GLB from declarative primitive tuples."""
    col = new_collection(f"tmp_{aid}")
    for i, part in enumerate(parts):
        kind = part[0]
        if kind == "box":
            _, c, s, mkey = part[:4]
            rz = part[4] if len(part) > 4 else 0.0
            rx = part[5] if len(part) > 5 else 0.0
            add_box(col, f"{aid}_{i}", c, s, mats[mkey], rot_z=rz, rot_x=rx)
        elif kind == "cyl":
            _, c, r, h, mkey = part[:5]
            rx = part[5] if len(part) > 5 else 0.0
            ry = part[6] if len(part) > 6 else 0.0
            add_cyl(col, f"{aid}_{i}", c, r, h, mats[mkey], segs=16, rot_x=rx, rot_y=ry)
        elif kind == "cone":
            _, c, r1, r2, h, mkey = part[:6]
            add_cone(col, f"{aid}_{i}", c, r1, r2, h, mats[mkey], segs=16)
        elif kind == "sphere":
            _, c, rx, ry, rz, mkey = part[:6]
            sub = part[6] if len(part) > 6 else 2
            sm = part[7] if len(part) > 7 else False
            add_sphere(col, f"{aid}_{i}", c, rx, ry, rz, mats[mkey], subdiv=sub, smooth=sm)
    glb_path = os.path.join(models_dir, f"{aid}.glb")
    sz, _ = export_centered_asset_glb(col, glb_path)
    return glb_path, sz


def build_catalog_seasonal_actors(models_dir, mats):
    cat_dir = os.path.join(models_dir, "catalog")
    os.makedirs(cat_dir, exist_ok=True)

    # 1. Santa's Sleigh & Rudolph Team
    sleigh_parts = [
        ("box", (0.0, -1.6, 0.55), (1.35, 2.2, 0.65), "holiday_red"),
        ("box", (0.0, -2.55, 0.92), (1.35, 0.25, 0.65), "holiday_red"),
        ("box", (-0.64, -1.6, 0.14), (0.08, 2.8, 0.10), "holiday_gold"),
        ("box", (0.64, -1.6, 0.14), (0.08, 2.8, 0.10), "holiday_gold"),
        ("sphere", (0.0, -1.75, 1.05), 0.36, 0.36, 0.42, "holiday_red"),
        ("sphere", (0.0, -1.75, 1.52), 0.22, 0.22, 0.22, "snow_white"),
        ("box", (0.0, -0.95, 0.98), (0.85, 0.72, 0.65), "fabric_pine"),  # Gift sack
    ]
    # 2 pairs of reindeer + Rudolph leading with glowing red nose!
    for ry, is_lead in [(0.4, False), (1.9, True)]:
        for rx in ((-0.45, 0.45) if not is_lead else (0.0,)):
            sleigh_parts.extend([
                ("box", (rx, ry, 0.68), (0.30, 0.78, 0.34), "reindeer_brown"),
                ("box", (rx, ry + 0.38, 1.02), (0.20, 0.28, 0.24), "reindeer_brown"),
                ("cyl", (rx - 0.10, ry - 0.24, 0.30), 0.04, 0.52, "reindeer_brown"),
                ("cyl", (rx + 0.10, ry + 0.24, 0.30), 0.04, 0.52, "reindeer_brown"),
            ])
            if is_lead:
                sleigh_parts.append(("sphere", (rx, ry + 0.56, 1.04), 0.09, 0.09, 0.09, "rudolph_red"))
    mint_box_asset(cat_dir, "santa_sleigh_team", sleigh_parts, mats)

    # 2. Glowing Spectral Halloween Ghost
    ghost_parts = [
        ("cone", (0.0, 0.0, 0.55), 0.46, 0.24, 1.10, "ghost_cyan"),
        ("sphere", (0.0, 0.0, 1.15), 0.30, 0.30, 0.32, "ghost_cyan"),
        ("sphere", (-0.10, 0.25, 1.18), 0.05, 0.05, 0.06, "black_steel"),
        ("sphere", (0.10, 0.25, 1.18), 0.05, 0.05, 0.06, "black_steel"),
    ]
    mint_box_asset(cat_dir, "halloween_ghost", ghost_parts, mats)

    # 3. Luminous Firework Starburst
    fw_parts = [("sphere", (0.0, 0.0, 0.0), 0.35, 0.35, 0.35, "warm_bulb")]
    for k in range(12):
        ang = (k / 12.0) * math.tau
        fw_parts.append(("sphere", (math.cos(ang) * 1.1, math.sin(ang) * 1.1, (0.45 if k % 2 else -0.45)), 0.16, 0.16, 0.16, "holiday_gold" if k % 2 else "rudolph_red"))
    mint_box_asset(cat_dir, "firework_star", fw_parts, mats)


def build_demo_assets(models_dir, mats):
    """Build all equipment, smart-home devices, furniture & seasonal decor for Alder Ridge House."""
    assets = []

    def reg(aid, eq_class, name, room_id, center, yaw_deg, mount_type, parts,
            manufacturer="", model_number="", specs=None, parts_list=None, maintenance=None):
        glb_path, sz = mint_box_asset(models_dir, aid, parts, mats)
        cx, cy, cz = center
        if mount_type == "floor":
            # Ensure floor-mounted assets sit flush on the floor plane (cz passed as floor_z!)
            cz = round(cz + sz[2] * 0.5, 4)
        item = {
            "id": aid,
            "equipment_class": eq_class,
            "asset_category": "seasonal" if eq_class == "seasonal_decor" else ("landscape" if eq_class == "landscape_tree" else None),
            "name": name,
            "room_id": room_id,
            "center": [round(cx, 4), round(cy, 4), round(cz, 4)],
            "size": sz,
            "yaw_deg": yaw_deg,
            "mount_type": mount_type,
            "manufacturer": manufacturer,
            "model_number": model_number,
            "backup_power_protected": bool((specs or {}).get("backup_backed", False)),
            "glb_path": glb_path,
            "specs": specs or {},
        }
        if parts_list:
            item["parts"] = parts_list
        if maintenance:
            item["maintenance"] = maintenance
        assets.append(item)

    # ── GARAGE & ENERGY WALL (rm_garage: x=0..7.0, y=0..7.2, z=0) ────────────
    reg("ast_gar_main_panel", "electrical_panel", "200A Smart Main Electrical Panel", "rm_garage",
        (0.24, 5.4, 1.55), 90.0, "wall", [
            ("box", (0, 0, 0), (0.48, 0.14, 0.96), "panel_gray"),
            ("box", (0, 0.075, 0.12), (0.36, 0.02, 0.54), "rack_black"),
            ("box", (0, 0.085, 0.42), (0.14, 0.01, 0.04), "status_green_led"),
        ],
        manufacturer="SPAN", model_number="SPAN Panel GEN2 (200A)",
        specs={"amperage": 200, "circuits": 32, "backup_capable": True, "sentinel_entity": "sensor.main_panel_load_kw"},
        maintenance=[{"performed_at": "2026-06-15", "maintenance_type": "inspection", "summary": "Annual thermal lug inspection & firmware v2.4 update", "performed_by": "Cascadia Electric"}])

    reg("ast_gar_sub_panel", "electrical_panel", "100A Critical Loads Sub-Panel", "rm_garage",
        (0.24, 4.45, 1.55), 90.0, "wall", [
            ("box", (0, 0, 0), (0.38, 0.13, 0.68), "panel_gray"),
            ("box", (0, 0.07, 0.0), (0.28, 0.02, 0.44), "rack_black"),
        ],
        manufacturer="Square D", model_number="QO 100A 24-Space",
        specs={"amperage": 100, "backup_backed": True})

    reg("ast_gar_battery_1", "battery_storage", "Home Battery Wall #1 (13.5 kWh)", "rm_garage",
        (0.28, 3.25, 1.05), 90.0, "wall", [
            ("box", (0, 0, 0), (0.76, 0.18, 1.15), "battery_white"),
            ("box", (0.39, 0.0, 0.0), (0.02, 0.14, 0.92), "status_green_led"),
        ],
        manufacturer="Tesla Energy", model_number="Powerwall 3 (13.5 kWh)",
        specs={"capacity_kwh": 13.5, "continuous_kw": 11.5, "is_backup_source": True, "soc_pct": 94})

    reg("ast_gar_battery_2", "battery_storage", "Home Battery Wall #2 (13.5 kWh)", "rm_garage",
        (0.28, 2.25, 1.05), 90.0, "wall", [
            ("box", (0, 0, 0), (0.76, 0.18, 1.15), "battery_white"),
            ("box", (0.39, 0.0, 0.0), (0.02, 0.14, 0.92), "status_green_led"),
        ],
        manufacturer="Tesla Energy", model_number="Powerwall 3 Expansion (13.5 kWh)",
        specs={"capacity_kwh": 13.5, "is_backup_source": True, "soc_pct": 94})

    reg("ast_gar_ev_charger", "ev_charger", "Level 2 EV Wall Connector (48A)", "rm_garage",
        (6.78, 3.2, 1.32), -90.0, "wall", [
            ("box", (0, 0, 0), (0.18, 0.12, 0.36), "battery_white"),
            ("box", (0, 0.065, 0.08), (0.03, 0.01, 0.16), "status_green_led"),
            ("cyl", (0, 0.07, -0.24), 0.12, 0.06, "black_steel", math.pi / 2),
        ],
        manufacturer="Tesla", model_number="Wall Connector Gen 3 (48A)",
        specs={"max_amps": 48, "voltage": 240, "circuit": "Breakers 15/17"})

    reg("ast_gar_fiber_ont", "network_gateway", "10G Fiber ONT Terminal", "rm_garage",
        (0.22, 6.35, 1.48), 90.0, "wall", [
            ("box", (0, 0, 0), (0.24, 0.08, 0.22), "unifi_white"),
            ("box", (0, 0.045, 0.04), (0.12, 0.01, 0.02), "status_green_led"),
        ],
        manufacturer="Ziply Fiber", model_number="Nokia XS-010X-Q 10G ONT",
        specs={"wan_speed_gbps": 2.5})

    reg("ast_gar_workbench", "furniture", "Garage Steel & Butcher-Block Workbench", "rm_garage",
        (3.5, 6.55, GROUND_Z), 0.0, "floor", [
            ("box", (0, 0, 0.42), (2.2, 0.72, 0.80), "rack_black"),
            ("box", (0, 0, 0.85), (2.28, 0.78, 0.06), "white_oak"),
        ], manufacturer="Husky", model_number="72\" Heavy-Duty Mobile Workbench")

    # ── MECHANICAL & NETWORK UTILITY ROOM (rm_mech: x=7.0..10.4, y=0..4.2) ───
    reg("ast_mech_rack", "network_rack", "12U UniFi & Sentinel Core Rack", "rm_mech",
        (7.55, 1.25, GROUND_Z), 90.0, "floor", [
            ("box", (0, 0, 0.78), (0.64, 0.62, 1.56), "rack_black"),
            ("box", (0, 0.31, 1.32), (0.52, 0.02, 0.09), "stainless"),  # UDM Pro Max
            ("box", (0, 0.31, 1.18), (0.52, 0.02, 0.09), "stainless"),  # Pro Max 24 PoE
            ("box", (0, 0.31, 1.02), (0.52, 0.02, 0.09), "unifi_blue_led"),
            ("box", (0, 0.31, 0.86), (0.52, 0.02, 0.14), "panel_gray"),  # Sentinel Core + NAS
            ("box", (0, 0.31, 0.32), (0.52, 0.02, 0.24), "rack_black"),  # UPS
        ],
        manufacturer="Ubiquiti / M.F. Miller Supply Co.", model_number="UDM Pro Max + Pro Max 24 PoE + Sentinel Core",
        specs={"rack_units": 12, "ups_runtime_min": 48, "poe_budget_w": 400, "backup_backed": True},
        maintenance=[{"performed_at": "2026-11-10", "maintenance_type": "inspection", "summary": "UPS battery self-test passed (100% health)", "performed_by": "Homeowner"}])

    reg("ast_mech_water_main", "shutoff_valve", "Whole-House Main Water Shutoff", "rm_mech",
        (7.24, 3.05, 1.15), 90.0, "wall", [
            ("cyl", (0, 0, 0), 0.03, 0.75, "copper"),
            ("box", (0, 0.07, 0.0), (0.18, 0.04, 0.04), "valve_red"),
            ("box", (0, 0.04, 0.18), (0.14, 0.10, 0.12), "water_tank_blue"),  # Smart Flow Valve
        ],
        manufacturer="Moen", model_number="Flo Smart Water Monitor & Shutoff (1\")",
        specs={"pipe_diameter_in": 1.0, "auto_shutoff": True, "pressure_psi": 58, "is_main_shutoff": True})

    reg("ast_mech_water_filter", "water_treatment", "3-Stage Carbon & Sediment Filtration", "rm_mech",
        (8.15, 3.72, 1.18), 180.0, "wall", [
            ("box", (0, 0, 0.28), (0.68, 0.18, 0.10), "panel_gray"),
            ("cyl", (-0.22, 0, -0.08), 0.085, 0.54, "water_tank_blue"),
            ("cyl", (0.0, 0, -0.08), 0.085, 0.54, "water_tank_blue"),
            ("cyl", (0.22, 0, -0.08), 0.085, 0.54, "stainless"),
        ],
        manufacturer="SpringWell", model_number="CF1 Whole-House Carbon + UV",
        parts_list=[{"part_role": "filter", "part_name": "5-Micron Sediment Pre-Filter", "part_number": "SW-SED-5M", "replacement_interval_days": 180}],
        maintenance=[{"performed_at": "2026-09-01", "maintenance_type": "replacement", "summary": "Replaced 5-micron sediment cartridge", "performed_by": "Homeowner"}])

    reg("ast_mech_water_heater", "water_heater", "80-Gal Heat Pump Water Heater", "rm_mech",
        (9.65, 3.35, GROUND_Z), 180.0, "floor", [
            ("cyl", (0, 0, 0.88), 0.34, 1.76, "water_tank_blue"),
            ("cyl", (0, 0, 1.78), 0.35, 0.18, "hvac_charcoal"),
            ("box", (0, 0.34, 1.42), (0.18, 0.04, 0.12), "screen_dark"),
        ],
        manufacturer="Rheem", model_number="ProTerra Hybrid 80-Gal (XE80T10HS45U0)",
        specs={"capacity_gal": 80, "uef": 4.07, "setpoint_f": 125, "backup_backed": True},
        parts_list=[{"part_role": "filter", "part_name": "Washable Intake Air Filter", "part_number": "SP20884", "replacement_interval_days": 180}])

    reg("ast_mech_hvac", "hvac_air_handler", "Variable-Speed Heat Pump Air Handler", "rm_mech",
        (9.60, 1.15, GROUND_Z), -90.0, "floor", [
            ("box", (0, 0, 0.86), (0.64, 0.62, 1.72), "hvac_charcoal"),
            ("box", (0, 0, 1.92), (0.56, 0.54, 0.42), "stainless"),
            ("box", (0, 0.32, 0.45), (0.54, 0.04, 0.16), "panel_gray"),
        ],
        manufacturer="Mitsubishi Electric", model_number="SVZ-KP36NA Hyper-Heat Air Handler",
        specs={"tonnage": 3.0, "filter_size": "20x25x4 MERV-13", "backup_backed": True},
        parts_list=[{"part_role": "filter", "part_name": "20x25x4 MERV-13 Pleated Filter", "part_number": "APR-413", "replacement_interval_days": 180}],
        maintenance=[{"performed_at": "2026-10-20", "maintenance_type": "replacement", "summary": "Replaced MERV-13 media filter & checked condensate pump", "performed_by": "Summit HVAC"}])

    # ── MUDROOM & LAUNDRY (rm_mudroom: x=7.0..10.4, y=4.2..7.2) ──────────────
    reg("ast_mud_washer_dryer", "appliance", "Heat-Pump Stacked Washer & Dryer Tower", "rm_mudroom",
        (7.55, 6.55, GROUND_Z), 90.0, "floor", [
            ("box", (0, 0, 0.94), (0.72, 0.78, 1.88), "hvac_charcoal"),
            ("cyl", (0, 0.39, 0.52), 0.24, 0.04, "glass", math.pi / 2),
            ("cyl", (0, 0.39, 1.38), 0.24, 0.04, "glass", math.pi / 2),
        ], manufacturer="LG", model_number="WashTower WKHC252HBA")

    reg("ast_mud_bench", "furniture", "Walnut Mudroom Drop-Zone Bench", "rm_mudroom",
        (8.95, 6.80, GROUND_Z), 180.0, "floor", [
            ("box", (0, 0, 0.24), (1.65, 0.48, 0.48), "walnut"),
            ("box", (0, -0.20, 1.25), (1.65, 0.08, 1.55), "walnut"),
            ("box", (0, -0.04, 1.95), (1.65, 0.34, 0.28), "walnut"),
        ], manufacturer="Alder Ridge Millwork", model_number="Built-in Entry Cubby")

    # ── GROUND FLOOR OFFICE & POWDER (rm_office, rm_powder) ──────────────────
    reg("ast_ofc_desk", "furniture", "Walnut Standing Desk & Dual Studio Displays", "rm_office",
        (2.15, 9.45, GROUND_Z), 180.0, "floor", [
            ("box", (0, 0, 0.74), (1.85, 0.80, 0.05), "walnut"),
            ("box", (-0.78, 0, 0.36), (0.08, 0.62, 0.72), "black_steel"),
            ("box", (0.78, 0, 0.36), (0.08, 0.62, 0.72), "black_steel"),
            ("box", (-0.36, -0.18, 1.08), (0.64, 0.04, 0.38), "screen_dark"),
            ("box", (0.36, -0.18, 1.08), (0.64, 0.04, 0.38), "screen_dark"),
            ("box", (0.74, -0.10, 0.92), (0.18, 0.34, 0.32), "rack_black"),  # SFF Workstation
        ], manufacturer="UPLIFT / Apple", model_number="Walnut V2 + Dual Studio Display")

    reg("ast_ofc_chair", "furniture", "Ergonomic Task Chair", "rm_office",
        (2.15, 8.45, GROUND_Z), 0.0, "floor", [
            ("cyl", (0, 0, 0.24), 0.04, 0.42, "black_steel"),
            ("box", (0, 0, 0.46), (0.54, 0.52, 0.08), "rack_black"),
            ("box", (0, -0.24, 0.82), (0.50, 0.06, 0.64), "rack_black"),
        ], manufacturer="Herman Miller", model_number="Aeron Remastered")

    reg("ast_ofc_bookshelf", "furniture", "Walnut Studio Bookshelf", "rm_office",
        (0.45, 8.2, GROUND_Z), 90.0, "floor", [
            ("box", (0, 0, 1.05), (1.30, 0.36, 2.10), "walnut"),
        ], manufacturer="Alder Ridge Millwork", model_number="Open Shelving Unit")

    reg("ast_pwd_vanity", "plumbing_fixture", "Powder Room Floating Walnut Vanity", "rm_powder",
        (5.70, 9.75, 0.84), 180.0, "wall", [
            ("box", (0, 0, 0), (1.05, 0.48, 0.44), "walnut"),
            ("box", (0, 0, 0.24), (1.08, 0.50, 0.05), "quartz"),
            ("cyl", (0, 0.04, 0.33), 0.20, 0.14, "ceramic_white"),
            ("box", (0, -0.22, 0.88), (0.82, 0.04, 0.92), "glass_glow"),
        ], manufacturer="Kohler", model_number="Vox Vessel + Floating Walnut Vanity")

    reg("ast_pwd_toilet", "plumbing_fixture", "Powder Room Wall-Hung Toilet", "rm_powder",
        (4.82, 8.20, GROUND_Z), 90.0, "floor", [
            ("box", (0, -0.18, 0.46), (0.38, 0.22, 0.72), "ceramic_white"),
            ("cyl", (0, 0.12, 0.26), 0.20, 0.38, "ceramic_white"),
        ], manufacturer="TOTO", model_number="Neorest Smart Bidet Toilet")

    # ── FOYER & CHEF'S KITCHEN (rm_foyer, rm_kitchen) ────────────────────────
    reg("ast_foy_console", "furniture", "Entry Console Table & Lamp", "rm_foyer",
        (11.1, 1.55, GROUND_Z), 90.0, "floor", [
            ("box", (0, 0, 0.76), (1.25, 0.38, 0.06), "walnut"),
            ("box", (-0.54, 0, 0.38), (0.05, 0.34, 0.76), "black_steel"),
            ("box", (0.54, 0, 0.38), (0.05, 0.34, 0.76), "black_steel"),
            ("cyl", (0.35, 0, 0.96), 0.12, 0.32, "warm_bulb"),
        ], manufacturer="Design Within Reach", model_number="Walnut Entry Console")

    reg("ast_kit_island", "furniture", "Waterfall Quartz Kitchen Island & Barstools", "rm_kitchen",
        (13.35, 6.70, GROUND_Z), 0.0, "floor", [
            ("box", (0, 0, 0.44), (3.10, 1.12, 0.88), "walnut"),
            ("box", (0, 0, 0.91), (3.20, 1.20, 0.06), "quartz"),
            ("box", (-1.57, 0, 0.46), (0.06, 1.20, 0.92), "quartz"),
            ("box", (1.57, 0, 0.46), (0.06, 1.20, 0.92), "quartz"),
            # 4 barstools tucked along South side
            ("cyl", (-1.05, -0.78, 0.34), 0.18, 0.66, "walnut"),
            ("cyl", (-0.35, -0.78, 0.34), 0.18, 0.66, "walnut"),
            ("cyl", (0.35, -0.78, 0.34), 0.18, 0.66, "walnut"),
            ("cyl", (1.05, -0.78, 0.34), 0.18, 0.66, "walnut"),
        ], manufacturer="Alder Ridge Millwork", model_number="10ft Waterfall Quartz Island")

    reg("ast_kit_pendants", "lighting", "3 Brass Kitchen Island Pendants", "rm_kitchen",
        (13.35, 6.70, 2.38), 0.0, "ceiling", [
            ("cyl", (-0.95, 0, 0.30), 0.015, 0.62, "brass"),
            ("cyl", (0.0, 0, 0.30), 0.015, 0.62, "brass"),
            ("cyl", (0.95, 0, 0.30), 0.015, 0.62, "brass"),
            ("sphere", (-0.95, 0, -0.04), 0.14, 0.14, 0.14, "warm_bulb"),
            ("sphere", (0.0, 0, -0.04), 0.14, 0.14, 0.14, "warm_bulb"),
            ("sphere", (0.95, 0, -0.04), 0.14, 0.14, 0.14, "warm_bulb"),
        ], manufacturer="Philips Hue / Cedar & Moss", model_number="Smart Dimming Brass Pendants",
        specs={"sentinel_entity": "light.kitchen_island_pendants"})

    reg("ast_kit_range", "appliance", "36\" Induction Range & Stainless Hood", "rm_kitchen",
        (13.35, 9.70, GROUND_Z), 180.0, "floor", [
            ("box", (0, 0, 0.46), (0.94, 0.72, 0.92), "stainless"),
            ("box", (0, 0, 0.93), (0.90, 0.64, 0.03), "rack_black"),
            ("box", (0, -0.08, 2.15), (0.98, 0.56, 0.95), "stainless"),
        ], manufacturer="Bosch", model_number="800 Series 36\" Induction Range",
        specs={"voltage": 240, "amps": 50})

    reg("ast_kit_fridge", "appliance", "Counter-Depth French-Door Refrigerator", "rm_kitchen",
        (11.15, 9.65, GROUND_Z), 180.0, "floor", [
            ("box", (0, 0, 0.92), (0.94, 0.78, 1.84), "stainless"),
            ("box", (-0.05, 0.40, 1.25), (0.02, 0.04, 0.62), "black_steel"),
            ("box", (0.05, 0.40, 1.25), (0.02, 0.04, 0.62), "black_steel"),
        ], manufacturer="Bosch", model_number="800 Series Counter-Depth B36CL80SNS",
        specs={"backup_backed": True})

    reg("ast_kit_sink", "plumbing_fixture", "Kitchen Undermount Sink & Dishwasher", "rm_kitchen",
        (15.25, 9.75, GROUND_Z), 180.0, "floor", [
            ("box", (0, 0, 0.44), (1.80, 0.66, 0.88), "walnut"),
            ("box", (0, 0, 0.90), (1.84, 0.68, 0.05), "quartz"),
            ("box", (-0.25, 0, 0.93), (0.76, 0.46, 0.04), "stainless"),
            ("cyl", (-0.25, -0.22, 1.12), 0.02, 0.34, "brass"),
        ], manufacturer="Kohler / Bosch", model_number="Strive 32\" + 800 Dishwasher")

    # ── DOUBLE-HEIGHT GREAT ROOM & DINING (rm_great_room, rm_dining) ─────────
    reg("ast_gr_tv", "media", "75\" 4K OLED Gallery TV", "rm_great_room",
        (20.12, 3.10, 2.08), -90.0, "wall", [
            ("box", (0, 0, 0), (1.68, 0.05, 0.96), "screen_dark"),
            ("box", (0, -0.02, 0), (1.72, 0.02, 1.00), "black_steel"),
        ], manufacturer="LG", model_number="OLED77G4 Gallery Series")

    reg("ast_gr_sectional", "furniture", "Oatmeal L-Sectional Sofa", "rm_great_room",
        (16.25, 2.85, GROUND_Z), 90.0, "floor", [
            ("box", (0, 0, 0.24), (3.15, 0.96, 0.46), "fabric_oatmeal"),
            ("box", (0, -0.40, 0.56), (3.15, 0.20, 0.52), "fabric_oatmeal"),
            ("box", (-1.05, 0.88, 0.24), (1.02, 0.96, 0.46), "fabric_oatmeal"),  # Chaise
        ], manufacturer="Article", model_number="Sven Oatmeal Modular Sectional")

    reg("ast_gr_coffee_table", "furniture", "Sculpted Walnut Coffee Table", "rm_great_room",
        (18.25, 3.10, GROUND_Z), 0.0, "floor", [
            ("box", (0, 0, 0.36), (0.85, 1.42, 0.06), "walnut"),
            ("cyl", (0, -0.45, 0.18), 0.14, 0.34, "walnut"),
            ("cyl", (0, 0.45, 0.18), 0.14, 0.34, "walnut"),
        ], manufacturer="Alder Ridge Millwork", model_number="Solid Walnut Slab Table")

    reg("ast_gr_floor_lamp", "lighting", "Arched Brass Floor Lamp", "rm_great_room",
        (15.25, 1.15, GROUND_Z), 45.0, "floor", [
            ("cyl", (0, 0, 0.03), 0.20, 0.06, "stacked_slate"),
            ("cyl", (0, 0, 0.95), 0.02, 1.84, "brass"),
            ("sphere", (0, 0.18, 1.88), 0.16, 0.16, 0.16, "warm_bulb"),
        ], manufacturer="Philips Hue", model_number="Smart Warm Floor Lamp",
        specs={"sentinel_entity": "light.great_room_lamp"})

    reg("ast_gr_unifi_ap", "wifi_ap", "UniFi U7 Pro Ceiling AP (Main Floor)", "rm_great_room",
        (16.80, 3.10, 5.72), 0.0, "ceiling", [
            ("cyl", (0, 0, 0), 0.11, 0.045, "unifi_white"),
            ("cyl", (0, 0, -0.022), 0.055, 0.012, "unifi_blue_led"),
        ], manufacturer="Ubiquiti", model_number="UniFi U7 Pro (Wi-Fi 7)",
        specs={"tx_power_dbm": 23, "bands": ["2.4GHz", "5GHz", "6GHz"], "wifi_ap": True})

    reg("ast_gr_xmas_tree", "seasonal_decor", "6.5ft Illuminated Holiday Fraser Fir", "rm_great_room",
        (19.65, 1.05, GROUND_Z), 0.0, "floor", [
            ("cyl", (0, 0, 0.16), 0.08, 0.32, "bark_dark"),
            ("cone", (0, 0, 0.68), 0.68, 0.22, 0.85, "foliage_pine"),
            ("cone", (0, 0, 1.25), 0.52, 0.16, 0.78, "foliage_pine"),
            ("cone", (0, 0, 1.72), 0.34, 0.04, 0.62, "foliage_pine"),
            ("sphere", (0, 0, 2.08), 0.10, 0.10, 0.10, "holiday_gold"),
            ("box", (-0.36, 0.24, 0.14), (0.28, 0.28, 0.24), "holiday_red"),
            ("box", (0.34, 0.28, 0.12), (0.24, 0.32, 0.20), "holiday_gold"),
        ], manufacturer="Seasonal Decor", model_number="Winter Holiday Tree",
        specs={"season": "winter_holiday", "seasonal_filter": "winter_holiday"})

    reg("ast_din_table", "furniture", "Live-Edge Walnut 8-Seat Dining Table", "rm_dining",
        (18.55, 8.20, GROUND_Z), 0.0, "floor", [
            ("box", (0, 0, 0.75), (2.45, 1.08, 0.07), "walnut"),
            ("box", (-0.95, 0, 0.37), (0.08, 0.82, 0.74), "black_steel"),
            ("box", (0.95, 0, 0.37), (0.08, 0.82, 0.74), "black_steel"),
            # 6 chairs
            ("box", (-0.75, -0.70, 0.44), (0.46, 0.46, 0.46), "fabric_pine"),
            ("box", (0.0, -0.70, 0.44), (0.46, 0.46, 0.46), "fabric_pine"),
            ("box", (0.75, -0.70, 0.44), (0.46, 0.46, 0.46), "fabric_pine"),
            ("box", (-0.75, 0.70, 0.44), (0.46, 0.46, 0.46), "fabric_pine"),
            ("box", (0.0, 0.70, 0.44), (0.46, 0.46, 0.46), "fabric_pine"),
            ("box", (0.75, 0.70, 0.44), (0.46, 0.46, 0.46), "fabric_pine"),
        ], manufacturer="Alder Ridge Millwork", model_number="8ft Black Walnut Dining Table")

    reg("ast_din_chandelier", "lighting", "Linear Brass Dining Chandelier", "rm_dining",
        (18.55, 8.20, 2.30), 0.0, "ceiling", [
            ("box", (0, 0, 0), (1.65, 0.06, 0.05), "brass"),
            ("cyl", (-0.55, 0, 0.32), 0.015, 0.64, "brass"),
            ("cyl", (0.55, 0, 0.32), 0.015, 0.64, "brass"),
            ("sphere", (-0.65, 0, -0.06), 0.09, 0.09, 0.09, "warm_bulb"),
            ("sphere", (0.0, 0, -0.06), 0.09, 0.09, 0.09, "warm_bulb"),
            ("sphere", (0.65, 0, -0.06), 0.09, 0.09, 0.09, "warm_bulb"),
        ], manufacturer="Philips Hue", model_number="Linear Brass LED Pendant",
        specs={"sentinel_entity": "light.dining_chandelier"})

    # ── UPPER FLOOR: PRIMARY SUITE, SPA BATH, LOFT, KIDS & GUEST ─────────────
    reg("ast_pbed_bed", "furniture", "Primary King Platform Bed & Nightstands", "rm_primary_bed",
        (3.20, 2.25, UPPER_Z), 0.0, "floor", [
            ("box", (0, 0, 0.22), (2.05, 2.18, 0.28), "walnut"),
            ("box", (0, 0.04, 0.48), (1.94, 2.04, 0.28), "linen_white"),
            ("box", (0, -1.04, 0.66), (2.25, 0.10, 1.12), "walnut"),
            ("box", (-1.45, -0.78, 0.28), (0.54, 0.46, 0.56), "walnut"),
            ("box", (1.45, -0.78, 0.28), (0.54, 0.46, 0.56), "walnut"),
            ("sphere", (-1.45, -0.78, 0.72), 0.13, 0.13, 0.13, "warm_bulb"),
            ("sphere", (1.45, -0.78, 0.72), 0.13, 0.13, 0.13, "warm_bulb"),
        ], manufacturer="Thuma / Article", model_number="Walnut King Bed Suite")

    reg("ast_pbed_thermostat", "thermostat", "Ecobee Smart Thermostat Premium", "rm_primary_bed",
        (6.42, 3.60, UPPER_Z + 1.45), -90.0, "wall", [
            ("box", (0, 0, 0), (0.11, 0.03, 0.11), "rack_black"),
            ("box", (0, 0.018, 0), (0.085, 0.006, 0.085), "screen_dark"),
        ], manufacturer="Ecobee", model_number="Smart Thermostat Premium (HomeKit HAP-IP)",
        specs={"sentinel_entity": "climate.main_heat_pump", "temp_f": 69.5, "humidity_pct": 44})

    reg("ast_pbath_tub", "plumbing_fixture", "Freestanding Soaking Tub", "rm_primary_bath",
        (1.45, 8.95, UPPER_Z), 0.0, "floor", [
            ("box", (0, 0, 0.30), (1.72, 0.84, 0.60), "ceramic_white"),
            ("cyl", (0.72, -0.46, 0.46), 0.025, 0.90, "brass"),
        ], manufacturer="Signature Hardware", model_number="67\" Acrylic Freestanding Tub")

    reg("ast_pbath_vanity", "plumbing_fixture", "Double Walnut Spa Vanity", "rm_primary_bath",
        (4.32, 7.90, UPPER_Z), -90.0, "floor", [
            ("box", (0, 0, 0.42), (1.95, 0.54, 0.84), "walnut"),
            ("box", (0, 0, 0.86), (1.98, 0.56, 0.05), "quartz"),
            ("box", (-0.52, -0.24, 1.48), (0.68, 0.04, 0.88), "glass_glow"),
            ("box", (0.52, -0.24, 1.48), (0.68, 0.04, 0.88), "glass_glow"),
        ], manufacturer="Kohler", model_number="72\" Double Spa Vanity")

    reg("ast_loft_unifi_ap", "wifi_ap", "UniFi U7 Pro Ceiling AP (Upper Loft)", "rm_loft",
        (10.20, 2.20, UPPER_Z + UPPER_H - 0.08), 0.0, "ceiling", [
            ("cyl", (0, 0, 0), 0.11, 0.045, "unifi_white"),
            ("cyl", (0, 0, -0.022), 0.055, 0.012, "unifi_blue_led"),
        ], manufacturer="Ubiquiti", model_number="UniFi U7 Pro (Wi-Fi 7)",
        specs={"tx_power_dbm": 23, "bands": ["2.4GHz", "5GHz", "6GHz"], "wifi_ap": True})

    reg("ast_loft_reading_nook", "furniture", "Loft Reading Chair & Walnut Bookcase", "rm_loft",
        (8.10, 0.85, UPPER_Z), 0.0, "floor", [
            ("box", (0, 0, 0.36), (0.86, 0.84, 0.42), "fabric_terracotta"),
            ("box", (0, -0.34, 0.68), (0.86, 0.18, 0.54), "fabric_terracotta"),
            ("box", (1.25, -0.18, 0.95), (1.20, 0.34, 1.90), "walnut"),
        ], manufacturer="Article", model_number="Terracotta Lounge Nook")

    reg("ast_kids_bed", "furniture", "Kids' Twin Bed, Nightstand & Star Lamp", "rm_kids_bed",
        (6.45, 8.65, UPPER_Z), 0.0, "floor", [
            ("box", (0, 0, 0.20), (1.12, 2.02, 0.24), "white_oak"),
            ("box", (0, 0.02, 0.42), (1.02, 1.92, 0.22), "fabric_navy"),
            ("box", (0, 0.98, 0.56), (1.16, 0.08, 0.92), "white_oak"),
            ("box", (-0.95, 0.72, 0.26), (0.48, 0.44, 0.52), "white_oak"),
            ("sphere", (-0.95, 0.72, 0.66), 0.12, 0.12, 0.12, "warm_bulb"),
        ], manufacturer="Crate & Kids", model_number="White Oak Twin Suite")

    reg("ast_kids_desk", "furniture", "Kids' Study Desk & Lamp", "rm_kids_bed",
        (9.30, 9.55, UPPER_Z), 180.0, "floor", [
            ("box", (0, 0, 0.70), (1.25, 0.60, 0.05), "white_oak"),
            ("box", (-0.54, 0, 0.35), (0.06, 0.52, 0.70), "white_oak"),
            ("box", (0.54, 0, 0.35), (0.06, 0.52, 0.70), "white_oak"),
            ("sphere", (0.38, -0.12, 0.92), 0.10, 0.10, 0.12, "warm_bulb"),
        ], manufacturer="Crate & Kids", model_number="Mid-Century Study Desk")

    reg("ast_guest_bed", "furniture", "Guest Queen Bed & Nightstands", "rm_guest_bed",
        (13.10, 8.40, UPPER_Z), 180.0, "floor", [
            ("box", (0, 0, 0.22), (1.66, 2.10, 0.28), "walnut"),
            ("box", (0, 0.04, 0.46), (1.56, 2.00, 0.26), "linen_white"),
            ("box", (0, 1.02, 0.62), (1.76, 0.10, 1.05), "walnut"),
            ("box", (-1.18, 0.76, 0.26), (0.48, 0.44, 0.52), "walnut"),
            ("box", (1.18, 0.76, 0.26), (0.48, 0.44, 0.52), "walnut"),
            ("sphere", (-1.18, 0.76, 0.66), 0.11, 0.11, 0.11, "warm_bulb"),
            ("sphere", (1.18, 0.76, 0.66), 0.11, 0.11, 0.11, "warm_bulb"),
        ], manufacturer="Article", model_number="Walnut Queen Suite")

    # ── EXTERIOR UTILITIES, CAMERAS, WEATHER STATION & DECK FURNITURE ────────
    reg("ast_ext_meter", "utility_meter", "200A Smart Bi-Directional Net Meter", "rm_site_terrain",
        (-0.26, 5.40, 1.42), -90.0, "exterior_pad", [
            ("box", (0, 0, 0), (0.28, 0.16, 0.38), "panel_gray"),
            ("cyl", (0, 0.11, 0.04), 0.09, 0.08, "glass", math.pi / 2),
        ], manufacturer="Landis+Gyr", model_number="FOCUS AX-SD Net Solar Meter",
        specs={"service_amps": 200, "solar_net_metering": True})

    reg("ast_ext_condenser", "hvac_condenser", "Hyper-Heat Inverter Heat Pump Condenser", "rm_site_terrain",
        (-0.88, 2.60, 0.42), -90.0, "exterior_pad", [
            ("box", (0, 0, -0.44), (1.25, 0.65, 0.10), "driveway"),
            ("box", (0, 0, 0.02), (1.06, 0.44, 0.94), "hvac_charcoal"),
            ("cyl", (-0.18, 0.23, 0.05), 0.30, 0.04, "rack_black", math.pi / 2),
        ], manufacturer="Mitsubishi Electric", model_number="SUZ-KA36NAHZ Hyper-Heat",
        specs={"seer2": 20.4, "min_ambient_f": -13, "backup_backed": True})

    reg("ast_ext_weather_station", "weather_station", "Sentinel PoE Outdoor Weather Station", "rm_site_terrain",
        (24.20, 14.20, 1.10), 0.0, "exterior_pad", [
            ("cyl", (0, 0, 0.0), 0.035, 2.30, "black_steel"),
            ("cyl", (0, 0, 1.18), 0.11, 0.24, "unifi_white"),  # Radiation shield
            ("box", (0.22, 0, 1.32), (0.48, 0.04, 0.04), "black_steel"),
            ("cyl", (0.44, 0, 1.38), 0.06, 0.14, "unifi_white"),  # Ultrasonic anemometer
            ("cyl", (-0.20, 0, 1.24), 0.08, 0.16, "stainless"),  # Rain gauge
        ], manufacturer="M.F. Miller Supply Co.", model_number="Sentinel PoE Weather Station (802.3af)",
        specs={"poe_standard": "802.3af", "sensors": ["temp", "humidity", "barometer", "wind", "rain", "uv"]})

    # 4 UniFi Protect PoE Cameras
    for cid, cname, cpos, cyaw, cmodel in [
        ("ast_cam_doorbell", "UniFi Protect G4 Doorbell Pro PoE", (10.95, -0.22, 1.38), 180.0, "UVC-G4-Doorbell-Pro-PoE"),
        ("ast_cam_driveway", "UniFi Protect AI Pro (Driveway)", (3.50, -0.24, 2.68), 180.0, "UVC-AI-Pro"),
        ("ast_cam_deck", "UniFi Protect G5 Pro (Rear Deck)", (18.40, HOUSE_D + 0.24, 2.75), 0.0, "UVC-G5-Pro"),
        ("ast_cam_yard", "UniFi Protect G5 Bullet (East Garden)", (HOUSE_W + 0.24, 6.20, 2.75), 90.0, "UVC-G5-Bullet"),
    ]:
        reg(cid, "security_camera", cname, "rm_site_terrain", cpos, cyaw, "exterior_pad", [
            ("box", (0, -0.04, 0), (0.09, 0.06, 0.09), "unifi_white"),
            ("cyl", (0, 0.05, 0), 0.042, 0.14, "unifi_white", math.pi / 2),
            ("cyl", (0, 0.125, 0), 0.032, 0.015, "rack_black", math.pi / 2),
        ], manufacturer="Ubiquiti", model_number=cmodel, specs={"poe": True, "sentinel_nvr": True})

    # Rear Deck Outdoor Lounge Sectional & Table
    reg("ast_deck_lounge", "furniture", "Cedar Pergola Deck Lounge Set", "rm_site_terrain",
        (16.60, 13.40, 0.36), 180.0, "exterior_pad", [
            ("box", (0, 0.85, 0.02), (2.80, 0.88, 0.42), "fabric_pine"),
            ("box", (0, 1.24, 0.34), (2.80, 0.16, 0.44), "red_cedar"),
            ("box", (-1.05, -0.10, 0.02), (0.86, 1.15, 0.42), "fabric_pine"),
            ("box", (0.25, -0.15, -0.02), (1.35, 0.75, 0.34), "red_cedar"),
        ], manufacturer="Outer", model_number="Teak & Pine Outdoor Sectional")

    # ── 4-SEASON EXTERIOR DECOR (Winter Holiday, Autumn Halloween, Summer Bistro) ─
    # Winter roofline string lights hugging exact South upper fascia eave & front canopy fascia
    roof_lights = [("sphere", (-8.0 + i * 0.78, 0.0, 0.0), 0.070, 0.070, 0.070, "warm_bulb") for i in range(22)]
    reg("ast_dec_winter_eaves", "seasonal_decor", "Winter Roofline Warm-White String Lights", "rm_site_terrain",
        (7.60, -0.78, 5.96), 0.0, "exterior_pad", roof_lights,
        manufacturer="Seasonal Decor", model_number="Warm-White LED Eave Lights",
        specs={"season": "winter_holiday", "seasonal_filter": "winter_holiday"})

    canopy_lights = [("sphere", (-2.2 + i * 0.63, 0.0, 0.0), 0.065, 0.065, 0.065, "warm_bulb") for i in range(8)]
    reg("ast_dec_winter_canopy_lights", "seasonal_decor", "Front Entry Canopy Holiday String Lights", "rm_site_terrain",
        (12.10, -2.36, 2.86), 0.0, "exterior_pad", canopy_lights,
        manufacturer="Seasonal Decor", model_number="Warm-White LED Entry Lights",
        specs={"season": "winter_holiday", "seasonal_filter": "winter_holiday"})

    reg("ast_dec_winter_wreath", "seasonal_decor", "Illuminated Pine Entry Wreath & Urns", "rm_site_terrain",
        (12.10, -0.26, 2.05), 180.0, "exterior_pad", [
            ("cyl", (0, 0, 0), 0.46, 0.12, "foliage_pine", math.pi / 2),
            ("cyl", (0, 0.04, 0), 0.22, 0.13, "charred_cedar", math.pi / 2),
            ("box", (0, 0.07, -0.36), (0.26, 0.09, 0.20), "holiday_red"),
            ("sphere", (-0.30, 0.07, 0.22), 0.06, 0.06, 0.06, "warm_bulb"),
            ("sphere", (0.30, 0.07, 0.22), 0.06, 0.06, 0.06, "warm_bulb"),
            ("sphere", (0.0, 0.07, 0.36), 0.06, 0.06, 0.06, "warm_bulb"),
        ], manufacturer="Seasonal Decor", model_number="Lit Cedar Holiday Wreath",
        specs={"season": "winter_holiday", "seasonal_filter": "winter_holiday"})

    reg("ast_dec_winter_reindeer", "seasonal_decor", "Glowing Front Lawn Holiday Reindeer Duo", "rm_site_terrain",
        (16.60, -3.40, 0.56), -25.0, "exterior_pad", [
            ("box", (-0.65, 0, 0.24), (0.32, 0.84, 0.34), "holiday_gold"),
            ("box", (-0.65, 0.40, 0.62), (0.22, 0.30, 0.26), "holiday_gold"),
            ("cyl", (-0.65, -0.24, -0.14), 0.04, 0.60, "holiday_gold"),
            ("cyl", (-0.65, 0.24, -0.14), 0.04, 0.60, "holiday_gold"),
            ("box", (0.55, 0.35, 0.14), (0.26, 0.68, 0.28), "warm_bulb"),
            ("box", (0.55, 0.66, 0.46), (0.18, 0.24, 0.20), "warm_bulb"),
        ], manufacturer="Seasonal Decor", model_number="Illuminated Wireframe Reindeer",
        specs={"season": "winter_holiday", "seasonal_filter": "winter_holiday"})

    reg("ast_dec_autumn_pumpkins", "seasonal_decor", "Entry Step Heirloom Pumpkins & Jack-o'-Lanterns", "rm_site_terrain",
        (10.65, -1.65, 0.22), 0.0, "exterior_pad", [
            ("sphere", (0.0, 0.0, 0.08), 0.32, 0.32, 0.25, "pumpkin_orange", 2, True),
            ("sphere", (0.48, -0.20, 0.04), 0.24, 0.24, 0.19, "pumpkin_glow", 2, True),
            ("sphere", (-0.36, 0.16, 0.02), 0.22, 0.22, 0.18, "pumpkin_orange", 2, True),
            ("sphere", (2.85, 0.0, 0.08), 0.30, 0.30, 0.24, "pumpkin_glow", 2, True),
            ("sphere", (2.50, -0.24, 0.02), 0.22, 0.22, 0.17, "pumpkin_orange", 2, True),
        ], manufacturer="Seasonal Decor", model_number="Autumn Harvest Entry Cluster",
        specs={"season": "autumn_halloween", "seasonal_filter": "autumn_halloween"})

    bistro_parts = []
    for bi in range(10):
        bx = -4.2 + bi * 0.92
        bistro_parts.append(("sphere", (bx, -1.2 if bi % 2 else 1.2, 0.0), 0.07, 0.07, 0.07, "warm_bulb"))
    reg("ast_dec_summer_bistro", "seasonal_decor", "Rear Pergola Warm Bistro String Lights", "rm_site_terrain",
        (16.60, 13.20, 2.86), 0.0, "exterior_pad", bistro_parts,
        manufacturer="Seasonal Decor", model_number="Commercial Edison Bistro Strands",
        specs={"season": "summer", "seasonal_filter": "all"})

    return assets


# ── 7. 3D System Routes (Electrical, Plumbing, HVAC, Networking) ─────────────
def build_routes():
    return [
        # Electrical + Solar/Battery Backup Graph
        {"from_asset_id": "ast_ext_meter", "to_asset_id": "ast_gar_main_panel", "domain": "electrical", "edge_type": "powers",
         "label": "200A Utility Net-Meter Feed", "waypoints": [[-0.26, 5.40, 1.42], [0.24, 5.40, 1.42]]},
        {"from_asset_id": "ast_gar_battery_1", "to_asset_id": "ast_gar_main_panel", "domain": "electrical", "edge_type": "powers",
         "label": "Powerwall 3 #1 -> Smart Panel", "waypoints": [[0.28, 3.25, 1.55], [0.24, 5.40, 1.55]]},
        {"from_asset_id": "ast_gar_battery_2", "to_asset_id": "ast_gar_battery_1", "domain": "electrical", "edge_type": "powers",
         "label": "Battery Expansion Link (27 kWh)", "waypoints": [[0.28, 2.25, 1.25], [0.28, 3.25, 1.25]]},
        {"from_asset_id": "ast_gar_main_panel", "to_asset_id": "ast_gar_sub_panel", "domain": "electrical", "edge_type": "powers",
         "label": "100A Critical Loads Feeder", "waypoints": [[0.24, 5.40, 1.60], [0.24, 4.45, 1.60]]},
        {"from_asset_id": "ast_gar_main_panel", "to_asset_id": "ast_gar_ev_charger", "domain": "electrical", "edge_type": "powers",
         "label": "60A EV Charger Circuit", "waypoints": [[0.24, 5.40, 2.55], [6.78, 5.40, 2.55], [6.78, 3.20, 2.55], [6.78, 3.20, 1.32]]},
        {"from_asset_id": "ast_gar_sub_panel", "to_asset_id": "ast_mech_rack", "domain": "electrical", "edge_type": "powers",
         "label": "20A Dedicated Rack Circuit", "waypoints": [[0.24, 4.45, 2.62], [7.55, 4.45, 2.62], [7.55, 1.25, 2.62], [7.55, 1.25, 1.40]]},
        {"from_asset_id": "ast_gar_sub_panel", "to_asset_id": "ast_mech_hvac", "domain": "electrical", "edge_type": "powers",
         "label": "30A Air Handler (Battery Backed)", "waypoints": [[0.24, 4.45, 2.58], [9.60, 4.45, 2.58], [9.60, 1.15, 2.58], [9.60, 1.15, 1.50]]},
        {"from_asset_id": "ast_gar_sub_panel", "to_asset_id": "ast_mech_water_heater", "domain": "electrical", "edge_type": "powers",
         "label": "30A Heat Pump Water Heater", "waypoints": [[0.24, 4.45, 2.54], [9.65, 4.45, 2.54], [9.65, 3.35, 2.54], [9.65, 3.35, 1.65]]},
        {"from_asset_id": "ast_gar_main_panel", "to_asset_id": "ast_ext_condenser", "domain": "electrical", "edge_type": "powers",
         "label": "40A Hyper-Heat Condenser", "waypoints": [[0.24, 5.40, 2.50], [0.24, 2.60, 2.50], [-0.88, 2.60, 0.60]]},
        {"from_asset_id": "ast_gar_main_panel", "to_asset_id": "ast_kit_range", "domain": "electrical", "edge_type": "powers",
         "label": "50A Induction Range Circuit", "waypoints": [[0.24, 5.40, 2.66], [13.35, 5.40, 2.66], [13.35, 9.70, 2.66], [13.35, 9.70, 0.55]]},
        {"from_asset_id": "ast_gar_sub_panel", "to_asset_id": "ast_kit_fridge", "domain": "electrical", "edge_type": "powers",
         "label": "20A Fridge (Battery Backed)", "waypoints": [[0.24, 4.45, 2.70], [11.15, 4.45, 2.70], [11.15, 9.65, 2.70], [11.15, 9.65, 1.10]]},
        {"from_asset_id": "ast_gar_sub_panel", "to_asset_id": "ast_kit_pendants", "domain": "electrical", "edge_type": "powers",
         "label": "15A Kitchen Smart Lighting", "waypoints": [[0.24, 4.45, 2.74], [13.35, 4.45, 2.74], [13.35, 6.70, 2.74]]},
        {"from_asset_id": "ast_gar_sub_panel", "to_asset_id": "ast_din_chandelier", "domain": "electrical", "edge_type": "powers",
         "label": "15A Dining Smart Lighting", "waypoints": [[0.24, 4.45, 2.78], [18.55, 4.45, 2.78], [18.55, 8.20, 2.78], [18.55, 8.20, 2.50]]},
        # Plumbing Tree (Main Shutoff -> Filter -> Water Heater -> Fixtures)
        {"from_asset_id": "ast_mech_water_main", "to_asset_id": "ast_mech_water_filter", "domain": "plumbing", "edge_type": "supplies",
         "label": "1\" ProPress Copper -> Carbon Filter", "waypoints": [[7.24, 3.05, 1.15], [7.24, 3.72, 1.15], [8.15, 3.72, 1.15]]},
        {"from_asset_id": "ast_mech_water_filter", "to_asset_id": "ast_mech_water_heater", "domain": "plumbing", "edge_type": "supplies",
         "label": "Filtered Cold -> 80-Gal HPWH", "waypoints": [[8.15, 3.72, 1.45], [9.65, 3.72, 1.45], [9.65, 3.35, 1.75]]},
        {"from_asset_id": "ast_mech_water_heater", "to_asset_id": "ast_kit_sink", "domain": "plumbing", "edge_type": "supplies",
         "label": "PEX-A Hot/Cold -> Kitchen Sink", "waypoints": [[9.65, 3.35, 2.35], [9.65, 9.75, 2.35], [15.25, 9.75, 2.35], [15.25, 9.75, 0.55]]},
        {"from_asset_id": "ast_mech_water_heater", "to_asset_id": "ast_pwd_vanity", "domain": "plumbing", "edge_type": "supplies",
         "label": "PEX-A -> Powder Room Vanity", "waypoints": [[9.65, 3.35, 2.30], [5.70, 3.35, 2.30], [5.70, 9.75, 2.30], [5.70, 9.75, 0.72]]},
        {"from_asset_id": "ast_mech_water_filter", "to_asset_id": "ast_pwd_toilet", "domain": "plumbing", "edge_type": "supplies",
         "label": "Cold Supply -> Powder Bidet", "waypoints": [[8.15, 3.72, 2.25], [4.82, 3.72, 2.25], [4.82, 8.20, 2.25], [4.82, 8.20, 0.35]]},
        {"from_asset_id": "ast_mech_water_heater", "to_asset_id": "ast_mud_washer_dryer", "domain": "plumbing", "edge_type": "supplies",
         "label": "Hot/Cold -> Laundry Tower", "waypoints": [[9.65, 3.35, 2.20], [7.55, 3.35, 2.20], [7.55, 6.55, 2.20], [7.55, 6.55, 1.05]]},
        {"from_asset_id": "ast_mech_water_heater", "to_asset_id": "ast_pbath_vanity", "domain": "plumbing", "edge_type": "supplies",
         "label": "Riser -> Primary Spa Vanity", "waypoints": [[9.65, 3.35, 2.40], [4.32, 3.35, 2.40], [4.32, 7.90, 2.40], [4.32, 7.90, UPPER_Z + 0.45]]},
        {"from_asset_id": "ast_mech_water_heater", "to_asset_id": "ast_pbath_tub", "domain": "plumbing", "edge_type": "supplies",
         "label": "Riser -> Primary Soaking Tub", "waypoints": [[9.65, 3.35, 2.45], [1.45, 3.35, 2.45], [1.45, 8.95, 2.45], [1.45, 8.95, UPPER_Z + 0.30]]},
        # HVAC Refrigerant & Control
        {"from_asset_id": "ast_ext_condenser", "to_asset_id": "ast_mech_hvac", "domain": "hvac", "edge_type": "refrigerant",
         "label": "Insulated Lineset -> Air Handler", "waypoints": [[-0.88, 2.60, 0.50], [0.25, 2.60, 2.55], [9.60, 2.60, 2.55], [9.60, 1.15, 1.50]]},
        {"from_asset_id": "ast_pbed_thermostat", "to_asset_id": "ast_mech_hvac", "domain": "hvac", "edge_type": "controls",
         "label": "24V Smart Thermostat Control", "waypoints": [[6.42, 3.60, UPPER_Z + 1.45], [6.42, 3.60, 2.75], [9.60, 1.15, 2.75], [9.60, 1.15, 1.55]]},
        # Networking & Security PoE Topology
        {"from_asset_id": "ast_gar_fiber_ont", "to_asset_id": "ast_mech_rack", "domain": "networking", "edge_type": "uplink",
         "label": "10G Cat6A WAN -> 12U Rack", "waypoints": [[0.22, 6.35, 1.48], [0.22, 6.35, 2.64], [7.55, 6.35, 2.64], [7.55, 1.25, 2.64], [7.55, 1.25, 1.35]]},
        {"from_asset_id": "ast_mech_rack", "to_asset_id": "ast_gr_unifi_ap", "domain": "networking", "edge_type": "poe_uplink",
         "label": "2.5G PoE+ -> Great Room U7 Pro", "waypoints": [[7.55, 1.25, 1.35], [7.55, 3.10, 2.82], [16.80, 3.10, 2.82], [16.80, 3.10, 5.72]]},
        {"from_asset_id": "ast_mech_rack", "to_asset_id": "ast_loft_unifi_ap", "domain": "networking", "edge_type": "poe_uplink",
         "label": "2.5G PoE+ -> Upper Loft U7 Pro", "waypoints": [[7.55, 1.25, 1.35], [7.55, 2.20, UPPER_Z + UPPER_H - 0.10], [10.20, 2.20, UPPER_Z + UPPER_H - 0.08]]},
        {"from_asset_id": "ast_mech_rack", "to_asset_id": "ast_ofc_desk", "domain": "networking", "edge_type": "uplink",
         "label": "10G Cat6A -> Studio Office Workstation", "waypoints": [[7.55, 1.25, 1.35], [7.55, 9.45, 2.60], [2.15, 9.45, 2.60], [2.15, 9.45, 0.85]]},
        {"from_asset_id": "ast_mech_rack", "to_asset_id": "ast_cam_doorbell", "domain": "networking", "edge_type": "poe_uplink",
         "label": "PoE -> Front Doorbell G4 Pro", "waypoints": [[7.55, 1.25, 1.35], [7.55, 0.20, 2.65], [10.95, 0.20, 2.65], [10.95, -0.22, 1.38]]},
        {"from_asset_id": "ast_mech_rack", "to_asset_id": "ast_cam_driveway", "domain": "networking", "edge_type": "poe_uplink",
         "label": "PoE -> Driveway AI Pro Cam", "waypoints": [[7.55, 1.25, 1.35], [3.50, 0.20, 2.68], [3.50, -0.24, 2.68]]},
        {"from_asset_id": "ast_mech_rack", "to_asset_id": "ast_cam_deck", "domain": "networking", "edge_type": "poe_uplink",
         "label": "PoE -> Rear Deck G5 Pro Cam", "waypoints": [[7.55, 1.25, 1.35], [7.55, 10.0, 2.75], [18.40, 10.0, 2.75], [18.40, HOUSE_D + 0.24, 2.75]]},
        {"from_asset_id": "ast_mech_rack", "to_asset_id": "ast_cam_yard", "domain": "networking", "edge_type": "poe_uplink",
         "label": "PoE -> East Garden G5 Bullet", "waypoints": [[7.55, 1.25, 1.35], [20.8, 1.25, 2.75], [20.8, 6.20, 2.75], [HOUSE_W + 0.24, 6.20, 2.75]]},
        {"from_asset_id": "ast_mech_rack", "to_asset_id": "ast_ext_weather_station", "domain": "networking", "edge_type": "poe_uplink",
         "label": "Direct-Burial Cat6 PoE -> Weather Station", "waypoints": [[7.55, 1.25, 1.35], [20.8, 10.0, 0.25], [24.20, 14.20, -0.20], [24.20, 14.20, 1.10]]},
    ]


# ── 8. Declarative .stwin v1.2.0 Seasonal Events & Santa Tracker ─────────────
def build_events_json():
    return {
        "schema_version": "1.2.0",
        "house_name": "Alder Ridge House (Demo)",
        "events": [
            {
                "event_id": "evt_santa_roof_landing",
                "title": "Santa's Roof Landing",
                "subtitle": "Sleigh & Rudolph swoop over the Douglas Firs, touch down on the Alder Ridge standing-seam roof, deliver gifts, and blast off!",
                "season": "winter_holiday",
                "category": "santa_tracker",
                "duration_s": 18.0,
                "loopable": True,
                "night_recommended": True,
                "snowfall": True,
                "camera_preset": {"target_bldg_z_up": [11.5, 4.5, 5.5], "yaw_deg": -28.0, "pitch_deg": 24.0, "dist_m": 28.0},
                "clip_export": {
                    "recommended_fps": 30,
                    "recommended_resolution": [1920, 1080],
                    "aspect": "16:9",
                    "title_card": "Santa Visited Alder Ridge!",
                    "subtitle_card": "Caught on Sentinel 3D Radar — Roof Touchdown",
                },
                "actors": [{
                    "actor_id": "santa_sleigh_primary",
                    "label": "Santa's Sleigh & Rudolph",
                    "catalog_id": "santa_sleigh_team",
                    "glb_relative_path": "models/catalog/santa_sleigh_team.glb",
                    "scale": 1.0,
                    "trail_color_hex": "#FFD76A",
                    "rudolph_nose_hex": "#FF1E1E",
                    "emissive_pulse": True,
                    "keyframes": [
                        {"t_s": 0.0,  "pos_bldg_z_up": [38.0, 22.0, 22.0], "yaw_deg": 215.0, "pitch_deg": -10.0, "roll_deg": -14.0, "action": "approach"},
                        {"t_s": 3.5,  "pos_bldg_z_up": [24.0, -10.0, 14.0], "yaw_deg": 255.0, "pitch_deg": -8.0,  "roll_deg": -20.0, "action": "bank"},
                        {"t_s": 6.5,  "pos_bldg_z_up": [4.0,  -6.0,  10.0], "yaw_deg": 35.0,  "pitch_deg": -5.0,  "roll_deg": -12.0, "action": "final_approach"},
                        {"t_s": 8.5,  "pos_bldg_z_up": [9.5,   4.8,   7.55], "yaw_deg": 90.0, "pitch_deg": 2.0,   "roll_deg": 0.0,   "action": "touchdown"},
                        {"t_s": 12.0, "pos_bldg_z_up": [11.8,  5.0,   7.58], "yaw_deg": 90.0, "pitch_deg": 0.0,   "roll_deg": 0.0,   "action": "deliver_gifts"},
                        {"t_s": 14.0, "pos_bldg_z_up": [22.0,  1.0,  11.8], "yaw_deg": 110.0, "pitch_deg": 20.0, "roll_deg": 8.0,   "action": "takeoff"},
                        {"t_s": 18.0, "pos_bldg_z_up": [42.0, -20.0, 26.0], "yaw_deg": 130.0, "pitch_deg": 26.0, "roll_deg": 12.0,  "action": "depart"},
                    ],
                }],
                "effects": [
                    {"kind": "stardust_trail", "actor_id": "santa_sleigh_primary", "t_start_s": 0.0, "t_end_s": 18.0, "color_hex": "#FFE28A"},
                    {"kind": "rudolph_nose_beacon", "actor_id": "santa_sleigh_primary", "t_start_s": 0.0, "t_end_s": 18.0, "color_hex": "#FF1E1E"},
                    {"kind": "roof_sparkle", "pos_bldg_z_up": [10.8, 5.0, 7.8], "t_start_s": 8.2, "t_end_s": 12.8, "color_hex": "#FFF2B2"},
                    {"kind": "tree_gifts_reveal", "pos_bldg_z_up": [19.65, 1.05, 1.0], "t_start_s": 9.8, "t_end_s": 18.0, "color_hex": "#4ADE80"},
                ],
            },
            {
                "event_id": "evt_santa_yard_landing",
                "title": "Santa's Front Courtyard Visit",
                "subtitle": "Sleigh glides down past the front pines and pauses on the snowy front lawn!",
                "season": "winter_holiday",
                "category": "santa_tracker",
                "duration_s": 16.0,
                "loopable": True,
                "night_recommended": True,
                "snowfall": True,
                "camera_preset": {"target_bldg_z_up": [14.0, -5.0, 1.8], "yaw_deg": -24.0, "pitch_deg": 20.0, "dist_m": 22.0},
                "actors": [{
                    "actor_id": "santa_sleigh_yard",
                    "label": "Santa's Sleigh & Rudolph",
                    "catalog_id": "santa_sleigh_team",
                    "glb_relative_path": "models/catalog/santa_sleigh_team.glb",
                    "scale": 1.0,
                    "trail_color_hex": "#FFD76A",
                    "rudolph_nose_hex": "#FF1E1E",
                    "emissive_pulse": True,
                    "keyframes": [
                        {"t_s": 0.0,  "pos_bldg_z_up": [32.0, -14.0, 14.0], "yaw_deg": 260.0, "pitch_deg": -10.0, "roll_deg": -14.0, "action": "approach"},
                        {"t_s": 6.5,  "pos_bldg_z_up": [15.0, -6.8,  0.85], "yaw_deg": 270.0, "pitch_deg": 0.0,   "roll_deg": 0.0,   "action": "touchdown"},
                        {"t_s": 11.5, "pos_bldg_z_up": [13.5, -6.8,  0.85], "yaw_deg": 270.0, "pitch_deg": 0.0,   "roll_deg": 0.0,   "action": "wave"},
                        {"t_s": 16.0, "pos_bldg_z_up": [-10.0, -14.0, 18.0], "yaw_deg": 245.0, "pitch_deg": 24.0, "roll_deg": 12.0, "action": "depart"},
                    ],
                }],
                "effects": [
                    {"kind": "stardust_trail", "actor_id": "santa_sleigh_yard", "t_start_s": 0.0, "t_end_s": 16.0, "color_hex": "#FFE28A"},
                    {"kind": "rudolph_nose_beacon", "actor_id": "santa_sleigh_yard", "t_start_s": 0.0, "t_end_s": 16.0, "color_hex": "#FF1E1E"},
                ],
            },
            {
                "event_id": "evt_halloween_haunt",
                "title": "Halloween Courtyard Haunt",
                "subtitle": "A friendly glowing ghost drifts out from the cedar pergola and circles the firepit & jack-o'-lanterns.",
                "season": "autumn_halloween",
                "category": "seasonal_celebration",
                "duration_s": 14.0,
                "loopable": True,
                "night_recommended": True,
                "snowfall": False,
                "camera_preset": {"target_bldg_z_up": [11.5, 8.0, 2.5], "yaw_deg": 152.0, "pitch_deg": 26.0, "dist_m": 24.0},
                "actors": [{
                    "actor_id": "courtyard_ghost",
                    "label": "Friendly Courtyard Ghost",
                    "catalog_id": "halloween_ghost",
                    "glb_relative_path": "models/catalog/halloween_ghost.glb",
                    "scale": 1.1,
                    "trail_color_hex": "#7BF2FF",
                    "emissive_pulse": True,
                    "keyframes": [
                        {"t_s": 0.0,  "pos_bldg_z_up": [16.6, 13.5, 2.2], "yaw_deg": 180.0, "pitch_deg": 0.0, "roll_deg": 0.0, "action": "drift"},
                        {"t_s": 4.5,  "pos_bldg_z_up": [7.2,  15.2, 2.8], "yaw_deg": 260.0, "pitch_deg": 0.0, "roll_deg": 5.0, "action": "orbit"},
                        {"t_s": 9.5,  "pos_bldg_z_up": [11.0, -3.5, 3.2], "yaw_deg": 20.0,  "pitch_deg": 0.0, "roll_deg": -5.0, "action": "swoop"},
                        {"t_s": 14.0, "pos_bldg_z_up": [16.6, 13.5, 2.2], "yaw_deg": 180.0, "pitch_deg": 0.0, "roll_deg": 0.0, "action": "return"},
                    ],
                }],
                "effects": [
                    {"kind": "ecto_mist", "actor_id": "courtyard_ghost", "t_start_s": 0.0, "t_end_s": 14.0, "color_hex": "#7BF2FF"},
                ],
            },
            {
                "event_id": "evt_summer_fireworks",
                "title": "Summer Ridge Fireworks",
                "subtitle": "Golden starbursts bloom over the backyard pines while the cedar deck bistro lights glow below.",
                "season": "summer",
                "category": "seasonal_celebration",
                "duration_s": 12.0,
                "loopable": True,
                "night_recommended": True,
                "snowfall": False,
                "camera_preset": {"target_bldg_z_up": [14.0, 12.0, 6.5], "yaw_deg": -35.0, "pitch_deg": 18.0, "dist_m": 30.0},
                "actors": [{
                    "actor_id": "firework_primary",
                    "label": "Ridge Starburst",
                    "catalog_id": "firework_star",
                    "glb_relative_path": "models/catalog/firework_star.glb",
                    "scale": 1.3,
                    "trail_color_hex": "#FFD166",
                    "emissive_pulse": True,
                    "keyframes": [
                        {"t_s": 0.0,  "pos_bldg_z_up": [16.0, 20.0, 3.0],  "yaw_deg": 0.0, "pitch_deg": 0.0, "roll_deg": 0.0, "action": "launch"},
                        {"t_s": 3.0,  "pos_bldg_z_up": [16.0, 20.0, 16.5], "yaw_deg": 45.0, "pitch_deg": 0.0, "roll_deg": 0.0, "action": "burst"},
                        {"t_s": 7.0,  "pos_bldg_z_up": [8.0,  21.0, 18.0], "yaw_deg": 90.0, "pitch_deg": 0.0, "roll_deg": 0.0, "action": "burst"},
                        {"t_s": 12.0, "pos_bldg_z_up": [16.0, 20.0, 15.0], "yaw_deg": 180.0, "pitch_deg": 0.0, "roll_deg": 0.0, "action": "fade"},
                    ],
                }],
                "effects": [
                    {"kind": "firework_sparks", "actor_id": "firework_primary", "t_start_s": 2.5, "t_end_s": 12.0, "color_hex": "#FFD166"},
                ],
            },
        ],
    }


def main():
    args = parse_args()
    out_dir = os.path.abspath(args.out_dir)
    rooms_dir = os.path.join(out_dir, "rooms")
    models_dir = os.path.join(out_dir, "models")
    os.makedirs(rooms_dir, exist_ok=True)
    os.makedirs(models_dir, exist_ok=True)

    clear_scene()
    mats = init_materials()

    # 1. Site & Terrain
    col_site = new_collection("rm_site_terrain")
    build_site_terrain(col_site, mats)
    site_glb = os.path.join(rooms_dir, "rm_site_terrain.glb")
    export_collection_glb(col_site, site_glb)

    # 2. Structural Framing
    col_frame = new_collection("rm_framing_skeleton")
    build_structural_framing(col_frame, mats)
    frame_glb = os.path.join(rooms_dir, "rm_framing_skeleton.glb")
    export_collection_glb(col_frame, frame_glb)

    # 3. Ground & Upper Rooms
    room_entries = build_all_rooms(mats, rooms_dir)

    # 4. Exterior Architectural Shell & Solar Roofs
    col_ext = new_collection("rm_exterior_shell")
    build_exterior_shell(col_ext, mats)
    ext_glb = os.path.join(rooms_dir, "rm_exterior_shell.glb")
    export_collection_glb(col_ext, ext_glb)

    # 5. Equipment, Smart Home, Furniture & 4-Season Decor
    assets = build_demo_assets(models_dir, mats)

    # 6. Seasonal Event Actor Catalog Prefabs
    build_catalog_seasonal_actors(models_dir, mats)

    # 7. 14 Individual Clickable 4-Season Botanical Trees
    site_trees = [
        ("ast_tree_df_nw",     "Tall Douglas Fir (NW Corner)",     "douglas_fir",    -5.8,  15.5, 11.2, 2.9),
        ("ast_tree_df_n1",     "Douglas Fir (North Ridge West)",   "douglas_fir",    -1.2,  20.2, 10.6, 2.7),
        ("ast_tree_df_n2",     "Douglas Fir (North Ridge Mid)",    "douglas_fir",    11.5,  21.4, 11.8, 3.0),
        ("ast_tree_df_ne",     "Douglas Fir (NE Ridge)",           "douglas_fir",    26.5,  19.8, 12.2, 3.1),
        ("ast_tree_df_e1",     "Douglas Fir (East Perimeter)",     "douglas_fir",    29.2,   8.5, 10.2, 2.6),
        ("ast_tree_df_sw",     "Douglas Fir (SW Driveway Edge)",   "douglas_fir",    -6.4,  -6.5,  9.8, 2.5),
        ("ast_tree_oak_se",    "Mature Red Oak (SE Front Lawn)",   "red_oak",        25.8,  -5.8,  9.4, 3.4),
        ("ast_tree_oak_w",     "Red Oak (West Property Line)",     "red_oak",        -6.2,   4.8,  8.8, 3.1),
        ("ast_tree_oak_ne",    "Red Oak (Backyard Overlook)",      "red_oak",        26.2,  21.4,  9.6, 3.3),
        ("ast_tree_maple_ent", "Japanese Maple (Front Entry)",     "japanese_maple", 15.8,  -5.6,  3.8, 1.6),
        ("ast_tree_maple_pat", "Japanese Maple (Firepit Patio)",   "japanese_maple",  1.6,  16.2,  4.2, 1.7),
        ("ast_tree_birch_1",   "Paper Birch Clump (East Garden)",  "paper_birch",    27.4,  13.2,  7.6, 2.3),
        ("ast_tree_birch_2",   "Paper Birch (Front West Lawn)",    "paper_birch",    -4.8, -11.2,  7.2, 2.2),
        ("ast_tree_dogwood",   "Flowering Dogwood (Walkway)",      "dogwood",         9.2,  -6.4,  4.1, 1.6),
    ]
    for idx, (tid, tname, sp_id, tx, ty, th, tr) in enumerate(site_trees):
        t_glb = os.path.join(models_dir, f"{tid}.glb")
        t_size, t_shift = build_tree_glb(tid, sp_id, th, tr, 900 + idx, mats, t_glb)
        gz = site_grade_z(tx, ty)
        prof = TREE_SPECIES[sp_id]
        assets.append({
            "id": tid,
            "equipment_class": "landscape_tree",
            "name": tname,
            "room_id": "rm_site_terrain",
            "center": [round(tx + t_shift[0], 4), round(ty + t_shift[1], 4), round(gz + t_shift[2], 4)],
            "size": t_size,
            "yaw_deg": 0.0,
            "mount_type": "exterior_pad",
            "manufacturer": "Alder Ridge Landscape",
            "model_number": prof["scientific"],
            "glb_path": t_glb,
            "specs": {
                "species_id": sp_id,
                "species": prof["scientific"],
                "foliage_type": prof["foliage_type"],
                "removable": True,
                "rig_target": "seasonal_foliage",
                "trunk_mesh": "TreeTrunk",
                "foliage_mesh_prefix": "TreeNeedles" if prof["foliage_type"] == "evergreen" else "TreeFoliage",
                "seasonal_states": build_tree_seasonal_states(sp_id),
            },
        })

    # Save master editable Blender file
    blend_path = os.path.join(out_dir, "alder_ridge_master.blend")
    bpy.ops.wm.save_as_mainfile(filepath=blend_path)

    # Assemble declarative rigging plan for `sentinel-twin apply-plan`
    floors = [
        {"id": "fl_site", "name": "Site", "elevation_z": -0.6, "layer": "property",
         "description": "Contoured ridge lot, concrete driveway, cedar pergola deck, flagstone firepit courtyard, 3 raised garden beds, PoE weather station, 14 4-season trees"},
        {"id": "fl_framing", "name": "Frame", "elevation_z": 0.0, "layer": "architectural",
         "description": "Peel-back structural skeleton: W10 steel ridge & floor girders, steel pipe columns, engineered floor joists, wall studs & sloped rafters"},
        {"id": "fl_ground", "name": "1st Floor", "elevation_z": GROUND_Z, "layer": "architectural",
         "description": "Main Living Level: 2-Car EV Garage & Battery Wall, Mechanical & 12U Network Core, Mudroom, Foyer & Floating Stairs, Chef's Kitchen, Double-Height Great Room, Dining, Office, Powder"},
        {"id": "fl_upper", "name": "2nd Floor", "elevation_z": UPPER_Z, "layer": "architectural",
         "description": "Upper Living Level: Primary Suite & Spa Bath, Glass-Railed Overlook Loft, Kids' Bedroom, Guest Suite"},
        {"id": "fl_exterior", "name": "Exterior", "elevation_z": 0.0, "layer": "property",
         "description": "Charred cedar & Western Red Cedar cladding, stacked slate plinth, standing-seam charcoal metal shed roofs, 12-panel rooftop solar PV array & 4-season decor"},
    ]

    rooms = [
        {"id": "rm_site_terrain", "name": "Lot & Yard", "floor_id": "fl_site", "layer": "property",
         "glb_path": site_glb, "bounds_min": [-11.0, -15.0, -2.0], "bounds_max": [33.0, 25.0, 16.0]},
        {"id": "rm_framing_skeleton", "name": "Structural Framing", "floor_id": "fl_framing", "layer": "architectural",
         "glb_path": frame_glb, "bounds_min": [-0.5, -0.5, -0.2], "bounds_max": [21.5, 10.7, 8.2]},
        *room_entries,
        {"id": "rm_exterior_shell", "name": "Exterior Shell & Solar Roof", "floor_id": "fl_exterior", "layer": "property",
         "glb_path": ext_glb, "bounds_min": [-1.2, -3.0, -0.3], "bounds_max": [22.2, 11.4, 8.5]},
    ]

    routes = build_routes()
    plan = {"floors": floors, "rooms": rooms, "assets": assets, "routes": routes}
    plan_path = os.path.join(out_dir, "alder_ridge_plan.json")
    with open(plan_path, "w") as f:
        json.dump(plan, f, indent=2)

    events_path = os.path.join(out_dir, "events.json")
    with open(events_path, "w") as f:
        json.dump(build_events_json(), f, indent=2)

    print(json.dumps({
        "ok": True,
        "blend": blend_path,
        "plan": plan_path,
        "events": events_path,
        "floors": len(floors),
        "rooms": len(rooms),
        "assets": len(assets),
        "routes": len(routes),
    }, indent=2))


if __name__ == "__main__":
    main()
