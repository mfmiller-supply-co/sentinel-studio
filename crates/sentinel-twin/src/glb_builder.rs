use std::f32::consts::PI;

use serde_json::{json, Value};

use crate::taxonomy::{lookup_equipment, GeometryArchetype};

/// Metadata embedded directly in the glTF 2.0 root node `extras` so Three.js / R3F
/// raycasting immediately resolves any clicked 3D equipment model to its Sentinel Service Page.
#[derive(Debug, Clone)]
pub struct EquipmentGlbMetadata {
    pub physical_asset_id: String,
    pub spatial_element_id: String,
    pub equipment_class: String,
    pub domain: String,
    pub name: String,
    pub service_route: String,
    pub verification_tier: String,
}

#[derive(Debug, Clone)]
struct MeshPart {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    indices: Vec<u32>,
    base_color: [f32; 4],
    metallic: f32,
    roughness: f32,
}

impl MeshPart {
    fn new(base_color: [f32; 4], metallic: f32, roughness: f32) -> Self {
        Self {
            positions: Vec::new(),
            normals: Vec::new(),
            indices: Vec::new(),
            base_color,
            metallic,
            roughness,
        }
    }

    /// Adds an axis-aligned box in glTF local coordinates (`+X right`, `+Y up`, `+Z front`).
    fn add_box(&mut self, center: [f32; 3], size: [f32; 3]) {
        let hx = size[0] * 0.5;
        let hy = size[1] * 0.5;
        let hz = size[2] * 0.5;
        let [cx, cy, cz] = center;

        let faces: [([[f32; 3]; 4], [f32; 3]); 6] = [
            // +Z front
            (
                [
                    [cx - hx, cy - hy, cz + hz],
                    [cx + hx, cy - hy, cz + hz],
                    [cx + hx, cy + hy, cz + hz],
                    [cx - hx, cy + hy, cz + hz],
                ],
                [0.0, 0.0, 1.0],
            ),
            // -Z back
            (
                [
                    [cx + hx, cy - hy, cz - hz],
                    [cx - hx, cy - hy, cz - hz],
                    [cx - hx, cy + hy, cz - hz],
                    [cx + hx, cy + hy, cz - hz],
                ],
                [0.0, 0.0, -1.0],
            ),
            // +X right
            (
                [
                    [cx + hx, cy - hy, cz + hz],
                    [cx + hx, cy - hy, cz - hz],
                    [cx + hx, cy + hy, cz - hz],
                    [cx + hx, cy + hy, cz + hz],
                ],
                [1.0, 0.0, 0.0],
            ),
            // -X left
            (
                [
                    [cx - hx, cy - hy, cz - hz],
                    [cx - hx, cy - hy, cz + hz],
                    [cx - hx, cy + hy, cz + hz],
                    [cx - hx, cy + hy, cz - hz],
                ],
                [-1.0, 0.0, 0.0],
            ),
            // +Y top
            (
                [
                    [cx - hx, cy + hy, cz + hz],
                    [cx + hx, cy + hy, cz + hz],
                    [cx + hx, cy + hy, cz - hz],
                    [cx - hx, cy + hy, cz - hz],
                ],
                [0.0, 1.0, 0.0],
            ),
            // -Y bottom
            (
                [
                    [cx - hx, cy - hy, cz - hz],
                    [cx + hx, cy - hy, cz - hz],
                    [cx + hx, cy - hy, cz + hz],
                    [cx - hx, cy - hy, cz + hz],
                ],
                [0.0, -1.0, 0.0],
            ),
        ];

        for (verts, n) in faces {
            let base = self.positions.len() as u32;
            for v in verts {
                self.positions.push(v);
                self.normals.push(n);
            }
            self.indices
                .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }

    /// Adds a vertical smooth cylinder along `+Y` (centered at `center`, radius `r`, height `h`).
    fn add_cylinder_y(&mut self, center: [f32; 3], radius: f32, height: f32, segments: usize) {
        let [cx, cy, cz] = center;
        let hy = height * 0.5;

        // Side wall
        let side_base = self.positions.len() as u32;
        for i in 0..=segments {
            let theta = 2.0 * PI * (i as f32) / (segments as f32);
            let nx = theta.cos();
            let nz = theta.sin();
            self.positions.push([cx + radius * nx, cy - hy, cz + radius * nz]);
            self.normals.push([nx, 0.0, nz]);
            self.positions.push([cx + radius * nx, cy + hy, cz + radius * nz]);
            self.normals.push([nx, 0.0, nz]);
        }
        for i in 0..segments {
            let a = side_base + (i as u32) * 2;
            let b = a + 1;
            let c = a + 2;
            let d = a + 3;
            self.indices.extend_from_slice(&[a, c, d, a, d, b]);
        }

        // Top cap (+Y)
        let top_center = self.positions.len() as u32;
        self.positions.push([cx, cy + hy, cz]);
        self.normals.push([0.0, 1.0, 0.0]);
        for i in 0..=segments {
            let theta = 2.0 * PI * (i as f32) / (segments as f32);
            self.positions
                .push([cx + radius * theta.cos(), cy + hy, cz + radius * theta.sin()]);
            self.normals.push([0.0, 1.0, 0.0]);
        }
        for i in 0..segments {
            let v1 = top_center + 1 + i as u32;
            let v2 = v1 + 1;
            self.indices.extend_from_slice(&[top_center, v2, v1]);
        }

        // Bottom cap (-Y)
        let bot_center = self.positions.len() as u32;
        self.positions.push([cx, cy - hy, cz]);
        self.normals.push([0.0, -1.0, 0.0]);
        for i in 0..=segments {
            let theta = 2.0 * PI * (i as f32) / (segments as f32);
            self.positions
                .push([cx + radius * theta.cos(), cy - hy, cz + radius * theta.sin()]);
            self.normals.push([0.0, -1.0, 0.0]);
        }
        for i in 0..segments {
            let v1 = bot_center + 1 + i as u32;
            let v2 = v1 + 1;
            self.indices.extend_from_slice(&[bot_center, v1, v2]);
        }
    }

    /// Adds a translucent 3D camera FOV pyramid extending along `+Z`.
    fn add_fov_frustum(&mut self, origin: [f32; 3], range: f32, half_w: f32, half_h: f32) {
        let [ox, oy, oz] = origin;
        let corners = [
            [ox - half_w, oy + half_h, oz + range],
            [ox + half_w, oy + half_h, oz + range],
            [ox + half_w, oy - half_h, oz + range],
            [ox - half_w, oy - half_h, oz + range],
        ];
        for i in 0..4 {
            let p0 = [ox, oy, oz];
            let p1 = corners[i];
            let p2 = corners[(i + 1) % 4];
            let n = face_normal(p0, p1, p2);
            let base = self.positions.len() as u32;
            self.positions.extend_from_slice(&[p0, p1, p2]);
            self.normals.extend_from_slice(&[n, n, n]);
            self.indices.extend_from_slice(&[base, base + 1, base + 2]);
        }
    }
}

fn face_normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-6);
    [n[0] / len, n[1] / len, n[2] / len]
}

/// Generates a multi-part, engineering-grade clickable `.glb` model in local glTF Y-up space
/// centered at `[0, 0, 0]` sized precisely to `size_bldg_wdh` (`[width_x, depth_y, height_z]` in meters).
pub fn generate_procedural_equipment_glb(
    size_bldg_wdh: [f32; 3],
    meta: &EquipmentGlbMetadata,
) -> Vec<u8> {
    let spec = lookup_equipment(&meta.equipment_class);
    let primary = spec.map(|s| s.primary_rgba).unwrap_or([0.4, 0.4, 0.42, 1.0]);
    let accent = spec
        .map(|s| s.accent_rgba)
        .unwrap_or([0.996, 0.502, 0.098, 1.0]);
    let archetype = spec
        .map(|s| s.geometry_archetype)
        .unwrap_or(GeometryArchetype::ApplianceBox);

    // Map canonical Building Z-up size [W_x, D_y, H_z] -> glTF Y-up [W_x, H_y, D_z]
    let w = size_bldg_wdh[0].max(0.05);
    let d = size_bldg_wdh[1].max(0.04);
    let h = size_bldg_wdh[2].max(0.05);

    let mut body = MeshPart::new(primary, 0.55, 0.42);
    let mut dark = MeshPart::new([0.13, 0.14, 0.14, 1.0], 0.35, 0.55);
    let mut metal = MeshPart::new([0.74, 0.60, 0.32, 1.0], 0.85, 0.25); // Copper/brass piping
    let mut hi = MeshPart::new(accent, 0.25, 0.35);
    let mut glass_fov: Option<MeshPart> = None;

    match archetype {
        GeometryArchetype::ElectricalPanel => {
            // Main steel enclosure
            body.add_box([0.0, 0.0, 0.0], [w, h, d * 0.85]);
            // Hinged front door lip
            body.add_box([0.0, 0.0, d * 0.46], [w * 0.92, h * 0.94, d * 0.10]);
            // Recessed breaker rail panel indicator
            dark.add_box([0.0, 0.0, d * 0.52], [w * 0.52, h * 0.68, d * 0.04]);
            // High-voltage / rating accent header plate & latch
            hi.add_box([0.0, h * 0.38, d * 0.53], [w * 0.58, h * 0.08, d * 0.04]);
            hi.add_box([w * 0.38, 0.0, d * 0.54], [w * 0.06, h * 0.10, d * 0.05]);
            // Top conduit stubs
            metal.add_cylinder_y([-w * 0.22, h * 0.55, 0.0], (w * 0.06).min(0.025), h * 0.12, 12);
            metal.add_cylinder_y([w * 0.22, h * 0.55, 0.0], (w * 0.05).min(0.020), h * 0.12, 12);
        }
        GeometryArchetype::CylindricalTank => {
            let r = (w.min(d)) * 0.48;
            // Main pressure/water tank
            body.add_cylinder_y([0.0, -h * 0.04, 0.0], r, h * 0.84, 24);
            // Bottom base pan ring
            dark.add_cylinder_y([0.0, -h * 0.47, 0.0], r * 1.05, h * 0.05, 24);
            // Top central flue / heat-pump shroud
            dark.add_cylinder_y([0.0, h * 0.42, 0.0], r * 0.38, h * 0.10, 18);
            // Hot & cold copper/PEX top risers
            metal.add_cylinder_y([-r * 0.45, h * 0.44, 0.0], (r * 0.08).clamp(0.012, 0.025), h * 0.14, 12);
            metal.add_cylinder_y([r * 0.45, h * 0.44, 0.0], (r * 0.08).clamp(0.012, 0.025), h * 0.14, 12);
            // Front control & thermostat bezel + accent display bar
            dark.add_box([0.0, -h * 0.10, r * 0.96], [r * 0.65, h * 0.16, r * 0.14]);
            hi.add_box([0.0, h * 0.22, r * 0.96], [r * 0.72, h * 0.06, r * 0.10]);
        }
        GeometryArchetype::ShutoffValve => {
            // Horizontal brass pipe body
            metal.add_box([0.0, 0.0, 0.0], [w, h * 0.32, d * 0.55]);
            // Valve stem + nut
            metal.add_cylinder_y([0.0, h * 0.24, 0.0], (d * 0.22).max(0.015), h * 0.32, 14);
            // High-visibility ball-valve handle lever
            hi.add_box([w * 0.22, h * 0.42, 0.0], [w * 0.62, h * 0.16, d * 0.28]);
        }
        GeometryArchetype::NetworkRack => {
            // Outer steel 19" frame enclosure
            dark.add_box([0.0, 0.0, 0.0], [w, h, d]);
            // Stacked rackmount 1U/2U switches & patch panels
            let units = ((h / 0.14).round() as usize).clamp(1, 6);
            for u in 0..units {
                let frac = (u as f32 + 0.5) / (units as f32) - 0.5;
                let y = frac * (h * 0.84);
                let unit_h = (h * 0.72) / (units as f32);
                body.add_box([0.0, y, d * 0.04], [w * 0.88, unit_h * 0.82, d * 0.94]);
                // Glowing port/status bar
                hi.add_box([0.0, y, d * 0.52], [w * 0.74, unit_h * 0.20, 0.015]);
            }
        }
        GeometryArchetype::HvacCabinet => {
            // Main insulated sheet-metal air handler / condenser cabinet
            body.add_box([0.0, -h * 0.06, 0.0], [w, h * 0.82, d]);
            // Top supply plenum / fan grille shroud
            dark.add_box([0.0, h * 0.42, 0.0], [w * 0.78, h * 0.16, d * 0.78]);
            // Filter access door & accent handle
            dark.add_box([0.0, -h * 0.30, d * 0.51], [w * 0.82, h * 0.14, 0.025]);
            hi.add_box([0.0, h * 0.16, d * 0.51], [w * 0.76, h * 0.07, 0.025]);
            // Side refrigerant copper stubs
            metal.add_cylinder_y([w * 0.53, 0.0, 0.0], 0.018, h * 0.45, 10);
        }
        GeometryArchetype::CameraWithFov => {
            // Wall mount base + cylindrical camera body + dark lens
            dark.add_box([0.0, 0.0, -d * 0.44], [w * 0.75, h * 0.75, d * 0.14]);
            body.add_box([0.0, 0.0, 0.0], [w * 0.82, h * 0.78, d * 0.75]);
            dark.add_box([0.0, 0.0, d * 0.40], [w * 0.55, h * 0.55, d * 0.10]);
            hi.add_box([0.0, h * 0.34, d * 0.42], [w * 0.32, h * 0.08, 0.012]);

            // Subtle translucent FOV frustum cone extending 1.6m forward
            let mut fov = MeshPart::new([accent[0], accent[1], accent[2], 0.16], 0.0, 0.9);
            fov.add_fov_frustum([0.0, 0.0, d * 0.45], 1.6, 0.78, 0.48);
            glass_fov = Some(fov);
        }
        GeometryArchetype::SumpPump => {
            let r = (w.min(d)) * 0.48;
            // Basin lid
            dark.add_cylinder_y([0.0, -h * 0.32, 0.0], r, h * 0.25, 20);
            // Discharge standpipe & check valve
            body.add_cylinder_y([-r * 0.28, h * 0.12, 0.0], r * 0.13, h * 0.80, 14);
            hi.add_cylinder_y([-r * 0.28, h * 0.10, 0.0], r * 0.20, h * 0.18, 14);
            // Alarm / controller box
            body.add_box([r * 0.35, h * 0.18, 0.0], [r * 0.45, h * 0.34, r * 0.35]);
        }
        GeometryArchetype::WallDevice | GeometryArchetype::ApplianceBox => {
            body.add_box([0.0, 0.0, 0.0], [w, h, d]);
            dark.add_box([0.0, h * 0.18, d * 0.51], [w * 0.72, h * 0.22, 0.015]);
            hi.add_box([0.0, -h * 0.22, d * 0.51], [w * 0.48, h * 0.06, 0.015]);
        }
        GeometryArchetype::SepticUnit => {
            // Concrete tank vault + 2 service access risers + green/yellow inspection lids
            body.add_box([0.0, -h * 0.12, 0.0], [w, h * 0.72, d]);
            dark.add_cylinder_y([-w * 0.26, h * 0.34, 0.0], (d * 0.22).min(0.36), h * 0.26, 20);
            dark.add_cylinder_y([w * 0.26, h * 0.34, 0.0], (d * 0.22).min(0.36), h * 0.26, 20);
            hi.add_cylinder_y([-w * 0.26, h * 0.48, 0.0], (d * 0.24).min(0.39), h * 0.05, 20);
            hi.add_cylinder_y([w * 0.26, h * 0.48, 0.0], (d * 0.24).min(0.39), h * 0.05, 20);
        }
        GeometryArchetype::LeachField => {
            // Gravel absorption bed + 4 parallel perforated distribution laterals
            body.add_box([0.0, -h * 0.12, 0.0], [w, h * 0.55, d]);
            for i in 0..4 {
                let frac = (i as f32 + 0.5) / 4.0 - 0.5;
                hi.add_box([0.0, h * 0.26, frac * d * 0.78], [w * 0.92, h * 0.24, 0.14]);
            }
            dark.add_box([-w * 0.46, h * 0.26, 0.0], [0.22, h * 0.28, d * 0.84]);
        }
        GeometryArchetype::WaterWell => {
            // 6" steel casing + sanitary well cap + frost-proof pitless adapter + conduit stub
            let r = (w.min(d) * 0.28).clamp(0.08, 0.18);
            body.add_cylinder_y([0.0, 0.0, 0.0], r, h * 0.86, 20);
            hi.add_cylinder_y([0.0, h * 0.45, 0.0], r * 1.18, h * 0.10, 20);
            dark.add_cylinder_y([0.0, -h * 0.44, 0.0], r * 2.2, h * 0.10, 20);
            metal.add_cylinder_y([r * 1.25, h * 0.12, 0.0], 0.025, h * 0.52, 12);
        }
    }

    let mut parts: Vec<MeshPart> = [body, dark, metal, hi]
        .into_iter()
        .filter(|p| !p.indices.is_empty())
        .collect();
    if let Some(fov) = glass_fov {
        parts.push(fov);
    }

    let extras = json!({
        "physical_asset_id": meta.physical_asset_id,
        "sentinel_element_id": meta.spatial_element_id,
        "equipment_class": meta.equipment_class,
        "domain": meta.domain,
        "name": meta.name,
        "service_route": meta.service_route,
        "verification_tier": meta.verification_tier,
        "clickable": true,
    });

    pack_parts_to_glb(&parts, &meta.name, extras)
}

/// Generates a clean architectural room shell `.glb` (floor + 3 cutaway-friendly walls + baseboard trim)
/// for calibration or when visualizing a room from canonical bounding dimensions (`W_x, D_y, H_z` in meters).
pub fn generate_room_shell_glb(room_id: &str, width_x: f32, depth_y: f32, height_z: f32) -> Vec<u8> {
    let t = 0.12_f32; // wall thickness
    // Floor in glTF Y-up sits at Y = 0; Building +X -> glTF +X, Building +Y -> glTF -Z, Building +Z -> glTF +Y
    let mut floor = MeshPart::new([0.17, 0.17, 0.16, 1.0], 0.05, 0.90);
    let mut walls = MeshPart::new([0.24, 0.23, 0.21, 1.0], 0.04, 0.88);
    let mut trim = MeshPart::new([0.32, 0.29, 0.27, 1.0], 0.10, 0.75);

    // Floor slab: X in [0, width_x], Z in [-depth_y, 0], Y in [-0.08, 0]
    floor.add_box([width_x * 0.5, -0.04, -depth_y * 0.5], [width_x + t * 2.0, 0.08, depth_y + t * 2.0]);

    // North wall (Building Y = depth_y -> glTF Z = -depth_y)
    walls.add_box([width_x * 0.5, height_z * 0.5, -depth_y - t * 0.5], [width_x + t * 2.0, height_z, t]);
    // West wall (Building X = 0 -> glTF X = 0)
    walls.add_box([-t * 0.5, height_z * 0.5, -depth_y * 0.5], [t, height_z, depth_y]);
    // East wall (Building X = width_x -> glTF X = width_x)
    walls.add_box([width_x + t * 0.5, height_z * 0.5, -depth_y * 0.5], [t, height_z, depth_y]);
    // South wall split with open 0.92m doorway bridge on left side
    let door_w = 0.92_f32.min(width_x * 0.35);
    let left_seg = 0.55_f32;
    let right_start = left_seg + door_w;
    walls.add_box([left_seg * 0.5, height_z * 0.5, t * 0.5], [left_seg, height_z, t]);
    if right_start < width_x {
        let rw = width_x - right_start;
        walls.add_box([right_start + rw * 0.5, height_z * 0.5, t * 0.5], [rw, height_z, t]);
    }
    // Door header above 2.08m
    let header_h = (height_z - 2.08).max(0.25);
    walls.add_box([left_seg + door_w * 0.5, height_z - header_h * 0.5, t * 0.5], [door_w, header_h, t]);

    // Crisp baseboard trim along North/West/East walls
    trim.add_box([width_x * 0.5, 0.05, -depth_y + 0.01], [width_x, 0.10, 0.02]);
    trim.add_box([0.01, 0.05, -depth_y * 0.5], [0.02, 0.10, depth_y]);
    trim.add_box([width_x - 0.01, 0.05, -depth_y * 0.5], [0.02, 0.10, depth_y]);

    let extras = json!({
        "sentinel_element_id": room_id,
        "layer": "architectural",
        "clickable": false,
    });
    pack_parts_to_glb(&[floor, walls, trim], room_id, extras)
}

/// Generates an architectural Site / Lot Context `.glb` (lawn grade, gravel/concrete driveway pad,
/// street strip, parcel perimeter curb, and subtle neighbor footprints in glTF Y-up space).
/// All input XY coordinates are in Building Z-up meters `(x, y)` centered near the house.
pub fn generate_site_lot_glb(
    site_name: &str,
    center_xy: [f32; 2],
    lot_width_m: f32,
    lot_depth_m: f32,
    grade_z: f32,
    neighbor_boxes: &[([f32; 2], [f32; 2], f32)],
) -> Vec<u8> {
    let cx = center_xy[0];
    let cz = -center_xy[1]; // glTF Z = -bldg_Y
    let lw = lot_width_m.clamp(16.0, 80.0);
    let ld = lot_depth_m.clamp(18.0, 90.0);

    // 1. Lush matte lawn grade slab
    let mut lawn = MeshPart::new([0.23, 0.34, 0.21, 1.0], 0.0, 0.94);
    lawn.add_box([cx, grade_z - 0.14, cz], [lw, 0.24, ld]);

    // 2. Concrete driveway pad running from front (+Z in glTF = -Y south) toward house
    let mut driveway = MeshPart::new([0.55, 0.54, 0.51, 1.0], 0.02, 0.88);
    let drive_w = (lw * 0.20).clamp(3.6, 5.8);
    let drive_d = (ld * 0.34).clamp(6.0, 14.0);
    driveway.add_box(
        [cx - lw * 0.18, grade_z + 0.015, cz + ld * 0.5 - drive_d * 0.5],
        [drive_w, 0.05, drive_d],
    );

    // 3. Street asphalt ribbon along front lot line + curb
    let mut road = MeshPart::new([0.16, 0.17, 0.18, 1.0], 0.05, 0.92);
    road.add_box([cx, grade_z - 0.03, cz + ld * 0.5 + 3.4], [lw + 10.0, 0.08, 6.2]);

    let mut curb = MeshPart::new([0.62, 0.61, 0.58, 1.0], 0.0, 0.86);
    curb.add_box([cx, grade_z + 0.03, cz + ld * 0.5 + 0.15], [lw + 8.0, 0.10, 0.28]);

    // 4. Subtle lot boundary markers (thin architectural property line border)
    let mut border = MeshPart::new([0.45, 0.44, 0.40, 1.0], 0.0, 0.88);
    let bt = 0.10;
    border.add_box([cx, grade_z + 0.02, cz - ld * 0.5], [lw, 0.06, bt]);
    border.add_box([cx - lw * 0.5, grade_z + 0.02, cz], [bt, 0.06, ld]);
    border.add_box([cx + lw * 0.5, grade_z + 0.02, cz], [bt, 0.06, ld]);

    let mut parts = vec![lawn, driveway, road, curb, border];

    // 5. Optional muted neighbor context massing blocks (from OpenStreetMap footprints)
    if !neighbor_boxes.is_empty() {
        let mut neighbors = MeshPart::new([0.36, 0.37, 0.39, 1.0], 0.05, 0.90);
        for (nc, ns, nh) in neighbor_boxes {
            neighbors.add_box([nc[0], grade_z + nh * 0.5, -nc[1]], [ns[0], *nh, ns[1]]);
        }
        parts.push(neighbors);
    }

    let extras = json!({
        "name": site_name,
        "layer": "site",
        "clickable": false,
    });
    pack_parts_to_glb(&parts, "fl_site_context", extras)
}

/// Converts a raw Wavefront `.obj` exported by `SentinelCapture` (`mesh/scene_mesh.obj`, ARKit Y-up)
/// into a compact binary glTF 2.0 (`.glb`) room mesh.
pub fn convert_obj_to_glb(obj_text: &str, name: &str) -> Result<Vec<u8>, String> {
    let mut raw_verts: Vec<[f32; 3]> = Vec::new();
    let mut part = MeshPart::new([0.28, 0.27, 0.25, 1.0], 0.05, 0.88);

    for line in obj_text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("v ") {
            let nums: Vec<f32> = rest
                .split_whitespace()
                .filter_map(|s| s.parse::<f32>().ok())
                .collect();
            if nums.len() >= 3 {
                raw_verts.push([nums[0], nums[1], nums[2]]);
            }
        } else if let Some(rest) = trimmed.strip_prefix("f ") {
            let idxs: Vec<usize> = rest
                .split_whitespace()
                .filter_map(|tok| tok.split('/').next()?.parse::<usize>().ok())
                .collect();
            if idxs.len() >= 3 {
                let i0 = idxs[0].saturating_sub(1);
                let i1 = idxs[1].saturating_sub(1);
                let i2 = idxs[2].saturating_sub(1);
                if i0 < raw_verts.len() && i1 < raw_verts.len() && i2 < raw_verts.len() {
                    let a = raw_verts[i0];
                    let b = raw_verts[i1];
                    let c = raw_verts[i2];
                    let n = face_normal(a, b, c);
                    let base = part.positions.len() as u32;
                    part.positions.extend_from_slice(&[a, b, c]);
                    part.normals.extend_from_slice(&[n, n, n]);
                    part.indices.extend_from_slice(&[base, base + 1, base + 2]);
                }
            }
        }
    }

    if part.indices.is_empty() {
        return Err("OBJ contained no valid triangles".to_string());
    }

    let extras = json!({
        "name": name,
        "layer": "architectural",
        "clickable": false,
    });
    Ok(pack_parts_to_glb(&[part], name, extras))
}

/// Tier 2 Scan-Cropped Mesh `.glb` Extractor:
/// Extracts triangles from a captured Wavefront `.obj` (`mesh/scene_mesh.obj`) that fall inside
/// an equipment's canonical Building Z-up 3D oriented bounding box (`center`, `size`, `yaw_deg`),
/// re-centers the cropped mesh into local glTF Y-up space, and embeds clickable Sentinel Service
/// Page metadata (`node.extras`).
///
/// If `t_bldg_from_arkit_row_major` is `Some`, each OBJ vertex is transformed by that 4x4 SE(3)
/// matrix into Building Z-up; otherwise default right-handed conversion `(x, y, z)_arkit -> (x, -z, y)_bldg`
/// is applied.
pub fn crop_obj_to_equipment_glb(
    obj_text: &str,
    t_bldg_from_arkit_row_major: Option<&[f64; 16]>,
    center_bldg: [f64; 3],
    size_bldg: [f64; 3],
    yaw_deg: f64,
    padding_m: f64,
    meta: &EquipmentGlbMetadata,
) -> Result<(Vec<u8>, usize), String> {
    let mut bldg_verts: Vec<[f64; 3]> = Vec::new();
    let mut tris: Vec<[usize; 3]> = Vec::new();

    for line in obj_text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("v ") {
            let nums: Vec<f64> = rest
                .split_whitespace()
                .filter_map(|s| s.parse::<f64>().ok())
                .collect();
            if nums.len() >= 3 {
                let (ax, ay, az) = (nums[0], nums[1], nums[2]);
                let p = if let Some(m) = t_bldg_from_arkit_row_major {
                    [
                        m[0] * ax + m[1] * ay + m[2] * az + m[3],
                        m[4] * ax + m[5] * ay + m[6] * az + m[7],
                        m[8] * ax + m[9] * ay + m[10] * az + m[11],
                    ]
                } else {
                    // ARKit Y-up -> Building Z-up
                    [ax, -az, ay]
                };
                bldg_verts.push(p);
            }
        } else if let Some(rest) = trimmed.strip_prefix("f ") {
            let idxs: Vec<usize> = rest
                .split_whitespace()
                .filter_map(|tok| tok.split('/').next()?.parse::<usize>().ok())
                .collect();
            if idxs.len() >= 3 {
                let i0 = idxs[0].saturating_sub(1);
                let i1 = idxs[1].saturating_sub(1);
                let i2 = idxs[2].saturating_sub(1);
                if i0 < bldg_verts.len() && i1 < bldg_verts.len() && i2 < bldg_verts.len() {
                    tris.push([i0, i1, i2]);
                }
            }
        }
    }

    let hx = size_bldg[0] * 0.5 + padding_m;
    let hy = size_bldg[1] * 0.5 + padding_m;
    let hz = size_bldg[2] * 0.5 + padding_m;
    let rad = (-yaw_deg).to_radians();
    let (sin_y, cos_y) = rad.sin_cos();

    let to_local_bldg = |p: [f64; 3]| -> [f64; 3] {
        let dx = p[0] - center_bldg[0];
        let dy = p[1] - center_bldg[1];
        let dz = p[2] - center_bldg[2];
        [dx * cos_y - dy * sin_y, dx * sin_y + dy * cos_y, dz]
    };

    let spec = lookup_equipment(&meta.equipment_class);
    let color = spec.map(|s| s.primary_rgba).unwrap_or([0.52, 0.50, 0.46, 1.0]);
    let mut part = MeshPart::new(color, 0.25, 0.68);
    let mut kept_tris = 0usize;

    for [i0, i1, i2] in tris {
        let l0 = to_local_bldg(bldg_verts[i0]);
        let l1 = to_local_bldg(bldg_verts[i1]);
        let l2 = to_local_bldg(bldg_verts[i2]);
        let cx = (l0[0] + l1[0] + l2[0]) / 3.0;
        let cy = (l0[1] + l1[1] + l2[1]) / 3.0;
        let cz = (l0[2] + l1[2] + l2[2]) / 3.0;

        if cx.abs() <= hx && cy.abs() <= hy && cz.abs() <= hz {
            // Convert local Building Z-up -> local glTF Y-up: (x, z, -y)
            let a = [l0[0] as f32, l0[2] as f32, -l0[1] as f32];
            let b = [l1[0] as f32, l1[2] as f32, -l1[1] as f32];
            let c = [l2[0] as f32, l2[2] as f32, -l2[1] as f32];
            let n = face_normal(a, b, c);
            let base = part.positions.len() as u32;
            part.positions.extend_from_slice(&[a, b, c]);
            part.normals.extend_from_slice(&[n, n, n]);
            part.indices.extend_from_slice(&[base, base + 1, base + 2]);
            kept_tris += 1;
        }
    }

    if kept_tris == 0 {
        return Err("No scan mesh triangles fell inside the target equipment 3D OBB".into());
    }

    let extras = json!({
        "physical_asset_id": meta.physical_asset_id,
        "sentinel_element_id": meta.spatial_element_id,
        "equipment_class": meta.equipment_class,
        "domain": meta.domain,
        "name": meta.name,
        "service_route": meta.service_route,
        "verification_tier": meta.verification_tier,
        "model_tier": "scan_cropped",
        "clickable": true,
    });
    Ok((pack_parts_to_glb(&[part], &meta.name, extras), kept_tris))
}

fn pack_parts_to_glb(parts: &[MeshPart], node_name: &str, node_extras: Value) -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    let mut buffer_views: Vec<Value> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();
    let mut materials: Vec<Value> = Vec::new();
    let mut primitives: Vec<Value> = Vec::new();

    for (mat_idx, part) in parts.iter().enumerate() {
        if part.indices.is_empty() || part.positions.is_empty() {
            continue;
        }

        // Material
        let is_blend = part.base_color[3] < 0.99;
        let mut mat = json!({
            "pbrMetallicRoughness": {
                "baseColorFactor": part.base_color,
                "metallicFactor": part.metallic,
                "roughnessFactor": part.roughness,
            },
            "doubleSided": is_blend,
        });
        if is_blend {
            mat["alphaMode"] = json!("BLEND");
        }
        materials.push(mat);

        // Compute position bounds
        let mut min_p = [f32::INFINITY; 3];
        let mut max_p = [f32::NEG_INFINITY; 3];
        for p in &part.positions {
            for k in 0..3 {
                min_p[k] = min_p[k].min(p[k]);
                max_p[k] = max_p[k].max(p[k]);
            }
        }

        // 1. Positions bufferView & accessor
        pad4(&mut bin);
        let pos_offset = bin.len();
        for p in &part.positions {
            for c in p {
                bin.extend_from_slice(&c.to_le_bytes());
            }
        }
        let pos_len = bin.len() - pos_offset;
        let pos_bv = buffer_views.len();
        buffer_views.push(json!({
            "buffer": 0,
            "byteOffset": pos_offset,
            "byteLength": pos_len,
            "target": 34962
        }));
        let pos_acc = accessors.len();
        accessors.push(json!({
            "bufferView": pos_bv,
            "componentType": 5126,
            "count": part.positions.len(),
            "type": "VEC3",
            "min": min_p,
            "max": max_p
        }));

        // 2. Normals bufferView & accessor
        pad4(&mut bin);
        let norm_offset = bin.len();
        for n in &part.normals {
            for c in n {
                bin.extend_from_slice(&c.to_le_bytes());
            }
        }
        let norm_len = bin.len() - norm_offset;
        let norm_bv = buffer_views.len();
        buffer_views.push(json!({
            "buffer": 0,
            "byteOffset": norm_offset,
            "byteLength": norm_len,
            "target": 34962
        }));
        let norm_acc = accessors.len();
        accessors.push(json!({
            "bufferView": norm_bv,
            "componentType": 5126,
            "count": part.normals.len(),
            "type": "VEC3"
        }));

        // 3. Indices bufferView & accessor
        pad4(&mut bin);
        let idx_offset = bin.len();
        for idx in &part.indices {
            bin.extend_from_slice(&idx.to_le_bytes());
        }
        let idx_len = bin.len() - idx_offset;
        let idx_bv = buffer_views.len();
        buffer_views.push(json!({
            "buffer": 0,
            "byteOffset": idx_offset,
            "byteLength": idx_len,
            "target": 34963
        }));
        let idx_acc = accessors.len();
        accessors.push(json!({
            "bufferView": idx_bv,
            "componentType": 5125,
            "count": part.indices.len(),
            "type": "SCALAR"
        }));

        primitives.push(json!({
            "attributes": {
                "POSITION": pos_acc,
                "NORMAL": norm_acc
            },
            "indices": idx_acc,
            "material": mat_idx
        }));
    }

    pad4(&mut bin);

    let gltf_json = json!({
        "asset": {
            "version": "2.0",
            "generator": "sentinel-twin-rust"
        },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{
            "name": node_name,
            "mesh": 0,
            "extras": node_extras
        }],
        "meshes": [{
            "name": format!("{node_name}_mesh"),
            "primitives": primitives
        }],
        "materials": materials,
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": buffer_views,
        "accessors": accessors
    });

    let mut json_bytes = serde_json::to_vec(&gltf_json).expect("valid glTF JSON");
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    // GLB header
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    // JSON chunk
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&json_bytes);
    // BIN chunk
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&bin);
    glb
}

fn pad4(buf: &mut Vec<u8>) {
    while buf.len() % 4 != 0 {
        buf.push(0);
    }
}

/// Locates macOS Blender 4.1+ binary and `tools/blender_asset_mint.py` for high-detail PBR GLB minting.
pub fn locate_blender_minter() -> Option<(std::path::PathBuf, std::path::PathBuf)> {
    let blender_candidates = [
        std::env::var("SENTINEL_BLENDER_BIN").ok().map(std::path::PathBuf::from),
        Some(std::path::PathBuf::from("/Applications/Blender.app/Contents/MacOS/Blender")),
        Some(std::path::PathBuf::from("/usr/local/bin/blender")),
    ];
    let blender = blender_candidates
        .into_iter()
        .flatten()
        .find(|p| p.is_file())?;

    let mut script_candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(env_p) = std::env::var("SENTINEL_ASSET_MINT_SCRIPT") {
        script_candidates.push(std::path::PathBuf::from(env_p));
    }
    if let Ok(cwd) = std::env::current_dir() {
        script_candidates.push(cwd.join("tools/blender_asset_mint.py"));
    }
    // Check workspace root relative to binary / compile-time manifest dir
    let manifest_root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map(|p| p.join("tools/blender_asset_mint.py"));
    if let Some(p) = manifest_root {
        script_candidates.push(p);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            script_candidates.push(dir.join("../Resources/tools/blender_asset_mint.py"));
            script_candidates.push(dir.join("tools/blender_asset_mint.py"));
        }
    }
    let script = script_candidates.into_iter().find(|p| p.is_file())?;
    Some((blender, script))
}

#[derive(Debug, Clone)]
pub struct BlenderMintRequest {
    pub equipment_class: String,
    pub name: String,
    pub size_m: [f64; 3],
    pub prompt: Option<String>,
    pub photo_path: Option<std::path::PathBuf>,
    pub gemini_api_key: Option<String>,
    pub color_hex: Option<String>,
}

/// Runs headless Blender 4.1 (`tools/blender_asset_mint.py`) to mint a high-detail PBR `.glb`
/// either from our parametric template library or AI-synthesized Blender Python geometry.
/// Returns `(glb_bytes, mode_label)` where `mode_label` is `"gemini_blender"` or `"blender_template"`.
pub fn mint_blender_asset_glb(
    req: &BlenderMintRequest,
    out_path: &std::path::Path,
) -> Result<(Vec<u8>, String), String> {
    let (blender, script) =
        locate_blender_minter().ok_or_else(|| "Blender 4.1 or blender_asset_mint.py not found".to_string())?;

    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }

    let size_arg = format!(
        "{:.4},{:.4},{:.4}",
        req.size_m[0].max(0.04),
        req.size_m[1].max(0.04),
        req.size_m[2].max(0.04)
    );
    let mut cmd = std::process::Command::new(&blender);
    cmd.args(["--background", "--python"])
        .arg(&script)
        .arg("--")
        .args(["--class", &req.equipment_class, "--name", &req.name, "--size", &size_arg, "--out"])
        .arg(out_path);

    if let Some(ref p) = req.prompt {
        if !p.trim().is_empty() {
            cmd.args(["--prompt", p.trim()]);
        }
    }
    if let Some(ref photo) = req.photo_path {
        if photo.is_file() {
            cmd.arg("--photo").arg(photo);
        }
    }
    if let Some(ref key) = req.gemini_api_key {
        if !key.trim().is_empty() {
            cmd.args(["--gemini-key", key.trim()]);
        }
    }
    if let Some(ref hex) = req.color_hex {
        if !hex.trim().is_empty() {
            cmd.args(["--color-hex", hex.trim()]);
        }
    }

    let output = cmd
        .output()
        .map_err(|e| format!("spawn Blender minter: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("Blender minter failed: {}", stderr.trim()));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mode = if stdout.contains("\"gemini_blender\"") {
        "gemini_blender".to_string()
    } else {
        "blender_template".to_string()
    };
    let bytes = std::fs::read(out_path).map_err(|e| format!("read minted glb: {e}"))?;
    Ok((bytes, mode))
}
