use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use bytemuck::{Pod, Zeroable};
use gpui::RenderImage;
use image::{Frame, RgbaImage};
use nalgebra::{Matrix4, Point3, Vector3, Vector4};
use sentinel_twin::models::TwinSceneResponse;
use sentinel_twin::theme::ThemePalette;
use smallvec::smallvec;
use wgpu::util::DeviceExt;

const SHADOW_MAP_SIZE: u32 = 4096;
const MSAA_SAMPLES: u32 = 4;

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
}

impl Vertex {
    const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &[
            wgpu::VertexAttribute {
                offset: 0,
                shader_location: 0,
                format: wgpu::VertexFormat::Float32x3,
            },
            wgpu::VertexAttribute {
                offset: 12,
                shader_location: 1,
                format: wgpu::VertexFormat::Float32x3,
            },
            wgpu::VertexAttribute {
                offset: 24,
                shader_location: 2,
                format: wgpu::VertexFormat::Float32x2,
            },
        ],
    };
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct FrameUniforms {
    view_proj: [[f32; 4]; 4],
    light_view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    light_dir: [f32; 4],
    bg_color: [f32; 4],
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct ObjectUniforms {
    model: [[f32; 4]; 4],
    base_color: [f32; 4],
    /// `[metallic, roughness, emissive_boost, selection_rim]`
    pbr_params: [f32; 4],
    /// `[override_tint_r, g, b, tint_mix]` (used for outage overlay or floor grid flag)
    tint_override: [f32; 4],
}

struct GpuPrimitive {
    node_name: String,
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
    base_color: [f32; 4],
    metallic: f32,
    roughness: f32,
    emissive: f32,
    is_transparent: bool,
    double_sided: bool,
    local_transform: Matrix4<f32>,
    tex_bind_group: wgpu::BindGroup,
    opaque_obj_bg: wgpu::BindGroup,
    xray_site_bg: wgpu::BindGroup,
    xray_ext_bg: wgpu::BindGroup,
    xray_wall_bg: wgpu::BindGroup,
    world_center: [f32; 3],
    local_min: [f32; 3],
    local_max: [f32; 3],
}

struct LoadedGlb {
    signature: String,
    primitives: Vec<GpuPrimitive>,
}

struct RenderTargets {
    width: u32,
    height: u32,
    msaa_view: wgpu::TextureView,
    resolve_tex: wgpu::Texture,
    resolve_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    readback_buf: wgpu::Buffer,
    padded_bytes_per_row: u32,
}

pub struct PbrCameraParams {
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    /// Optional explicit glTF Y-up orbit pivot `(x, y, z)` when focusing a camera hotspot, room, or asset.
    pub target_world_gltf: Option<[f32; 3]>,
    /// Optional base camera distance in meters when focused on a viewpoint/asset (scaled by `1 / zoom`).
    pub dist_override: Option<f32>,
}

#[derive(Clone, Debug)]
pub struct DynamicEventActorRender {
    pub glb_relative_path: String,
    pub pos_bldg_z_up: [f32; 3],
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub roll_deg: f32,
    pub scale: f32,
    pub trail_points_bldg_z_up: Vec<[f32; 3]>,
    pub trail_color_hex: u32,
}

pub struct PbrRenderOptions<'a> {
    pub width: u32,
    pub height: u32,
    pub camera: PbrCameraParams,
    pub orthographic: bool,
    pub theme: &'a ThemePalette,
    pub selected_asset_id: Option<&'a str>,
    pub show_walls: bool,
    pub show_connections: bool,
    pub hidden_run_domains: &'a HashSet<String>,
    pub show_outage_overlay: bool,
    pub offline_assets: &'a HashSet<String>,
    pub protected_assets: &'a HashSet<String>,
    pub hidden_rooms: &'a HashSet<String>,
    /// Optional per-asset visibility mask (used by the Seasonal Mode filter: All | Winter | Autumn | Off).
    pub hidden_assets: &'a HashSet<String>,
    /// Architectural Dusk / Night lighting mode (deep blue-hour moonlight + 3.2x glowing bulb emissive boost).
    pub night_mode: bool,
    /// When false and non-site house shells are visible, auto-frames the camera tightly on the house
    /// while still rendering the full lot & terrain seamlessly around it ("peel back the onion").
    pub frame_full_site: bool,
    /// Active botanical foliage season (`spring | summer | autumn | winter`) for `seasonal_foliage` trees.
    pub foliage_season: &'a str,
    /// Optional local solar hour (`6.0..=20.0`) driving real astronomical sun elevation & shadow direction.
    pub sun_hour: Option<f32>,
    /// Live animated seasonal event actors (e.g. Santa's Sleigh & Rudolph, ghosts, fireworks) + trails.
    pub dynamic_actors: &'a [DynamicEventActorRender],
}

pub struct MetalPbrRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    shadow_pipeline: wgpu::RenderPipeline,
    bg_pipeline: wgpu::RenderPipeline,
    pbr_opaque_pipeline: wgpu::RenderPipeline,
    pbr_opaque_cull_pipeline: wgpu::RenderPipeline,
    pbr_blend_pipeline: wgpu::RenderPipeline,
    grid_pipeline: wgpu::RenderPipeline,

    object_bgl: wgpu::BindGroupLayout,
    texture_bgl: wgpu::BindGroupLayout,

    frame_uniform_buf: wgpu::Buffer,
    shadow_view: wgpu::TextureView,
    shadow_frame_bind_group: wgpu::BindGroup,
    frame_bind_group: wgpu::BindGroup,

    default_sampler: wgpu::Sampler,
    white_tex_bind_group: wgpu::BindGroup,

    grid_vb: wgpu::Buffer,
    grid_ib: wgpu::Buffer,
    grid_index_count: u32,
    grid_obj_bg: wgpu::BindGroup,

    glb_cache: HashMap<String, LoadedGlb>,
    last_disk_check: Option<Instant>,
    targets: Option<RenderTargets>,
    last_view_proj: Matrix4<f32>,
    last_camera_pos: Vector3<f32>,
}

const PBR_WGSL: &str = r#"
struct FrameUniforms {
    view_proj: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    bg_color: vec4<f32>,
};

struct ObjectUniforms {
    model: mat4x4<f32>,
    base_color: vec4<f32>,
    pbr_params: vec4<f32>,     // x=metallic, y=roughness, z=emissive, w=selection_rim
    tint_override: vec4<f32>,  // rgb=tint, a=mix
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;
@group(0) @binding(1) var shadow_map: texture_depth_2d;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;

@group(1) @binding(0) var<uniform> obj: ObjectUniforms;

@group(2) @binding(0) var base_tex: texture_2d<f32>;
@group(2) @binding(1) var base_sampler: sampler;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) shadow_pos: vec4<f32>,
};

@vertex
fn vs_shadow(in: VsIn) -> @builtin(position) vec4<f32> {
    let world = obj.model * vec4<f32>(in.pos, 1.0);
    return frame.light_view_proj * world;
}

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    let world = obj.model * vec4<f32>(in.pos, 1.0);
    out.clip_pos = frame.view_proj * world;
    out.world_pos = world.xyz;
    let n_mat = mat3x3<f32>(obj.model[0].xyz, obj.model[1].xyz, obj.model[2].xyz);
    let wn = normalize(n_mat * in.normal);
    out.world_normal = wn;
    out.uv = in.uv;
    // Normal-offset shadow lookup eliminates surface shadow-acne striping & grazing-angle shimmer
    let shadow_world = vec4<f32>(world.xyz + wn * 0.032, 1.0);
    out.shadow_pos = frame.light_view_proj * shadow_world;
    return out;
}

fn sample_shadow_pcf(shadow_pos: vec4<f32>, ndotl: f32) -> f32 {
    let proj = shadow_pos.xyz / shadow_pos.w;
    let uv = vec2<f32>(proj.x * 0.5 + 0.5, -proj.y * 0.5 + 0.5);
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || proj.z < 0.0 || proj.z > 1.0) {
        return 1.0;
    }
    let bias = max(0.0008 * (1.0 - ndotl), 0.00018);
    let texel = 1.0 / 4096.0;
    let spread = texel * 2.2;
    let poisson = array<vec2<f32>, 16>(
        vec2<f32>(-0.94201624, -0.39906216),
        vec2<f32>( 0.94558609, -0.76890725),
        vec2<f32>(-0.09418410, -0.92938870),
        vec2<f32>( 0.34495938,  0.29387760),
        vec2<f32>(-0.91588581,  0.45771432),
        vec2<f32>(-0.81544232, -0.87912464),
        vec2<f32>(-0.38277543,  0.27676845),
        vec2<f32>( 0.97484398,  0.75648379),
        vec2<f32>( 0.44323325, -0.97511554),
        vec2<f32>( 0.53742981, -0.47373420),
        vec2<f32>(-0.26496911, -0.41893023),
        vec2<f32>( 0.79197514,  0.19090188),
        vec2<f32>(-0.24188840,  0.99706507),
        vec2<f32>(-0.81409955,  0.91437590),
        vec2<f32>( 0.19984126,  0.78641367),
        vec2<f32>( 0.14383161, -0.14100790),
    );
    var acc: f32 = 0.0;
    for (var i: i32 = 0; i < 16; i++) {
        acc += textureSampleCompare(shadow_map, shadow_sampler, uv + poisson[i] * spread, proj.z - bias);
    }
    return acc / 16.0;
}

fn distribution_ggx(ndoth: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let denom = ndoth * ndoth * (a2 - 1.0) + 1.0;
    return a2 / (3.14159265 * denom * denom + 0.0001);
}

fn geometry_smith(ndotv: f32, ndotl: f32, roughness: f32) -> f32 {
    let r = roughness + 1.0;
    let k = (r * r) / 8.0;
    let gv = ndotv / (ndotv * (1.0 - k) + k + 0.0001);
    let gl = ndotl / (ndotl * (1.0 - k) + k + 0.0001);
    return gv * gl;
}

fn fresnel_schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    return f0 + (1.0 - f0) * pow(clamp(1.0 - cos_theta, 0.0, 1.0), 5.0);
}

fn eval_light(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, radiance: vec3<f32>, albedo: vec3<f32>, metallic: f32, roughness: f32) -> vec3<f32> {
    let h = normalize(v + l);
    let ndotl = max(dot(n, l), 0.0);
    let ndotv = max(dot(n, v), 0.001);
    let ndoth = max(dot(n, h), 0.0);
    let hdotv = max(dot(h, v), 0.0);

    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let d = distribution_ggx(ndoth, roughness);
    let g = geometry_smith(ndotv, ndotl, roughness);
    let f = fresnel_schlick(hdotv, f0);

    let spec = (d * g * f) / (4.0 * ndotv * ndotl + 0.001);
    let kd = (vec3<f32>(1.0) - f) * (1.0 - metallic);
    let diff = kd * albedo / 3.14159265;
    return (diff + spec) * radiance * ndotl;
}

fn aces_tonemap(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let tex = textureSample(base_tex, base_sampler, in.uv);
    // Convert sRGB texture to linear
    let tex_lin = pow(tex.rgb, vec3<f32>(2.2));
    var albedo = tex_lin * obj.base_color.rgb;
    if (obj.tint_override.a > 0.001) {
        albedo = mix(albedo, obj.tint_override.rgb, obj.tint_override.a);
    }
    let alpha = tex.a * obj.base_color.a;

    let metallic = clamp(obj.pbr_params.x, 0.0, 1.0);
    let roughness = clamp(obj.pbr_params.y, 0.08, 1.0);
    let emissive_boost = obj.pbr_params.z;
    let selection_rim = obj.pbr_params.w;

    let n = normalize(in.world_normal);
    let v = normalize(frame.camera_pos.xyz - in.world_pos);
    let l_key = normalize(frame.light_dir.xyz);
    let ndotl = max(dot(n, l_key), 0.0);
    let shadow = sample_shadow_pcf(in.shadow_pos, ndotl);

    // Softened Architectural Sunlight (or Cool Blue-Hour Moonlight when frame.light_dir.w == 1.0!)
    let night = clamp(frame.light_dir.w, 0.0, 1.0);
    let shadow_soft = mix(mix(0.24, 0.36, night), 1.0, shadow);
    let key_rad = mix(vec3<f32>(3.05, 2.92, 2.72), vec3<f32>(0.42, 0.56, 0.96), night);
    let fill_rad = mix(vec3<f32>(0.92, 1.00, 1.18), vec3<f32>(0.15, 0.22, 0.40), night);
    let rim_rad = mix(vec3<f32>(0.68, 0.70, 0.76), vec3<f32>(0.14, 0.19, 0.34), night);
    var color = eval_light(n, v, l_key, key_rad * shadow_soft, albedo, metallic, roughness);
    let l_fill = normalize(vec3<f32>(-0.72, 0.58, 0.45));
    color += eval_light(n, v, l_fill, fill_rad, albedo, metallic, roughness);
    let l_rim = normalize(vec3<f32>(0.25, 0.42, -0.88));
    color += eval_light(n, v, l_rim, rim_rad, albedo, metallic, roughness);

    // Procedural Architectural Studio IBL / Hemisphere Environment Reflection
    let r_vec = reflect(-v, n);
    let sky_t = clamp(r_vec.y * 0.5 + 0.5, 0.0, 1.0);
    let env_day = mix(vec3<f32>(0.13, 0.13, 0.14), vec3<f32>(0.48, 0.52, 0.60), sky_t);
    let env_night = mix(vec3<f32>(0.025, 0.032, 0.055), vec3<f32>(0.09, 0.14, 0.28), sky_t);
    let env_sky = mix(env_day, env_night, night);
    let hemi_t = clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
    let amb_day = mix(vec3<f32>(0.16, 0.15, 0.14), vec3<f32>(0.38, 0.37, 0.36), hemi_t);
    let amb_night = mix(vec3<f32>(0.032, 0.038, 0.062), vec3<f32>(0.075, 0.105, 0.185), hemi_t);
    let ambient_diff = mix(amb_day, amb_night, night) * albedo * (1.0 - metallic);
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let env_fresnel = fresnel_schlick(max(dot(n, v), 0.0), f0);
    let ambient_spec = env_sky * env_fresnel * (1.0 - roughness * 0.68);

    // Dual-floor contact ambient occlusion (grounds furniture & appliances on both Lower y=0m & 1st Floor y=3.09m)
    let level_h = in.world_pos.y - floor(max(in.world_pos.y + 0.08, 0.0) / 3.086) * 3.086;
    let floor_ao = mix(0.76, 1.0, smoothstep(0.0, 0.28, max(level_h, 0.0)));
    color += (ambient_diff + ambient_spec) * floor_ao;

    // Emissive glow (Philips Hue lights, seasonal string lights, holiday bulbs & MEP tubes pop vividly at Dusk/Night!)
    let em_gain = mix(1.0, 3.2, night);
    color += albedo * emissive_boost * em_gain;

    // Crisp Fresnel selection rim on selected equipment
    if (selection_rim > 0.01) {
        let rim = pow(1.0 - max(dot(n, v), 0.0), 2.2);
        color += vec3<f32>(1.0, 0.66, 0.22) * (rim * 1.55 + 0.10) * selection_rim;
    }

    var mapped = aces_tonemap(color);
    // Subtle architectural vibrance boost for wood grains, tile & foliage
    let lum = dot(mapped, vec3<f32>(0.2126, 0.7152, 0.0722));
    mapped = clamp(mix(vec3<f32>(lum), mapped, 1.08), vec3<f32>(0.0), vec3<f32>(1.0));
    let srgb = pow(mapped, vec3<f32>(1.0 / 2.2));
    return vec4<f32>(srgb, alpha);
}

struct BgOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_bg(@builtin(vertex_index) idx: u32) -> BgOut {
    var out: BgOut;
    let x = f32((idx << 1u) & 2u);
    let y = f32(idx & 2u);
    out.uv = vec2<f32>(x, y);
    out.pos = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.9999, 1.0);
    return out;
}

@fragment
fn fs_bg(in: BgOut) -> @location(0) vec4<f32> {
    let night = clamp(frame.light_dir.w, 0.0, 1.0);
    let base = pow(max(frame.bg_color.rgb, vec3<f32>(0.002)), vec3<f32>(1.0 / 2.2));
    let d = length((in.uv - vec2<f32>(0.5, 0.45)) * vec2<f32>(1.35, 1.1));
    let rad = clamp(1.0 - d * 0.68, 0.0, 1.0);
    let vert = clamp(1.0 - in.uv.y, 0.0, 1.0);
    let lift = vec3<f32>(0.055, 0.062, 0.072) * (rad * 0.85 + vert * 0.25);
    let vign = mix(0.84, 1.04, rad);
    let day_col = clamp(base * vign + lift, vec3<f32>(0.0), vec3<f32>(1.0));
    let night_col = mix(vec3<f32>(0.065, 0.105, 0.195), vec3<f32>(0.022, 0.036, 0.078), vert);
    let col = mix(day_col, night_col, night);
    return vec4<f32>(col, 1.0);
}

@fragment
fn fs_grid(in: VsOut) -> @location(0) vec4<f32> {
    let p = in.world_pos.xz;
    let cam_xz = frame.camera_pos.xz;
    let dist = length(p - cam_xz);
    let fade = 1.0 - smoothstep(14.0, 48.0, dist);
    if (fade <= 0.005) {
        discard;
    }

    // Antialiased 0.5m minor & 1.0m major architectural floor grid
    let coord_minor = p / 0.5;
    let g_minor = abs(fract(coord_minor - 0.5) - 0.5) / max(fwidth(coord_minor), vec2<f32>(0.001));
    let line_minor = 1.0 - min(min(g_minor.x, g_minor.y), 1.0);

    let coord_major = p / 1.0;
    let g_major = abs(fract(coord_major - 0.5) - 0.5) / max(fwidth(coord_major), vec2<f32>(0.001));
    let line_major = 1.0 - min(min(g_major.x, g_major.y), 1.0);

    let a = max(line_minor * 0.055, line_major * 0.14) * fade;
    if (a < 0.004) {
        discard;
    }
    return vec4<f32>(0.76, 0.78, 0.82, a);
}
"#;

impl MetalPbrRenderer {
    pub fn new() -> Result<Self, String> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL | wgpu::Backends::PRIMARY,
            ..Default::default()
        });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .ok_or("No Metal GPU adapter available for wgpu")?;

        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("sentinel-studio-metal-pbr"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                memory_hints: wgpu::MemoryHints::Performance,
            },
            None,
        ))
        .map_err(|e| format!("wgpu device error: {e}"))?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("pbr-shader"),
            source: wgpu::ShaderSource::Wgsl(PBR_WGSL.into()),
        });

        let frame_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("frame-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });

        let object_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("object-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let texture_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("texture-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let shadow_frame_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow-frame-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("shadow-layout"),
            bind_group_layouts: &[&shadow_frame_bgl, &object_bgl],
            push_constant_ranges: &[],
        });

        let pbr_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pbr-layout"),
            bind_group_layouts: &[&frame_bgl, &object_bgl, &texture_bgl],
            push_constant_ranges: &[],
        });

        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("shadow-pipeline"),
            layout: Some(&shadow_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_shadow"),
                buffers: &[Vertex::LAYOUT],
                compilation_options: Default::default(),
            },
            fragment: None,
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: Default::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 2.0,
                    clamp: 0.0,
                },
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let bg_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bg-layout"),
            bind_group_layouts: &[&frame_bgl],
            push_constant_ranges: &[],
        });

        let bg_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("bg-pipeline"),
            layout: Some(&bg_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_bg"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_bg"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Bgra8Unorm,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::Always,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: MSAA_SAMPLES,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview: None,
            cache: None,
        });

        let pbr_opaque_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("pbr-opaque-pipeline"),
            layout: Some(&pbr_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Vertex::LAYOUT],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Bgra8Unorm,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::GreaterEqual,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: MSAA_SAMPLES,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview: None,
            cache: None,
        });

        let pbr_opaque_cull_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("pbr-opaque-cull-pipeline"),
                layout: Some(&pbr_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    buffers: &[Vertex::LAYOUT],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Bgra8Unorm,
                        blend: Some(wgpu::BlendState::REPLACE),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: Some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: true,
                    depth_compare: wgpu::CompareFunction::GreaterEqual,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: MSAA_SAMPLES,
                    mask: !0,
                    alpha_to_coverage_enabled: false,
                },
                multiview: None,
                cache: None,
            });

        let pbr_blend_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("pbr-blend-pipeline"),
            layout: Some(&pbr_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Vertex::LAYOUT],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Bgra8Unorm,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::GreaterEqual,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: MSAA_SAMPLES,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview: None,
            cache: None,
        });

        let grid_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("grid-pipeline"),
            layout: Some(&pbr_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Vertex::LAYOUT],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_grid"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Bgra8Unorm,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::GreaterEqual,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: MSAA_SAMPLES,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview: None,
            cache: None,
        });

        let shadow_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shadow-map"),
            size: wgpu::Extent3d {
                width: SHADOW_MAP_SIZE,
                height: SHADOW_MAP_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_view = shadow_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadow-sampler"),
            compare: Some(wgpu::CompareFunction::LessEqual),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let frame_uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("frame-uniform"),
            contents: bytemuck::bytes_of(&FrameUniforms {
                view_proj: Matrix4::identity().into(),
                light_view_proj: Matrix4::identity().into(),
                camera_pos: [0.0, 5.0, 5.0, 1.0],
                light_dir: [0.5, 0.8, 0.4, 0.0],
                bg_color: [0.11, 0.12, 0.12, 1.0],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let shadow_frame_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow-frame-bg"),
            layout: &shadow_frame_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame_uniform_buf.as_entire_binding(),
            }],
        });

        let frame_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame-bg"),
            layout: &frame_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&shadow_sampler),
                },
            ],
        });

        let default_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("pbr-sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            anisotropy_clamp: 16,
            ..Default::default()
        });

        let white_tex_bind_group =
            create_rgba_texture_bind_group(&device, &queue, &texture_bgl, &default_sampler, 1, 1, &[255, 255, 255, 255]);

        // Large studio floor grid quad (-28..28m) at Y = -0.003
        let grid_verts = [
            Vertex { position: [-28.0, -0.003, -28.0], normal: [0.0, 1.0, 0.0], uv: [0.0, 0.0] },
            Vertex { position: [28.0, -0.003, -28.0], normal: [0.0, 1.0, 0.0], uv: [1.0, 0.0] },
            Vertex { position: [28.0, -0.003, 28.0], normal: [0.0, 1.0, 0.0], uv: [1.0, 1.0] },
            Vertex { position: [-28.0, -0.003, 28.0], normal: [0.0, 1.0, 0.0], uv: [0.0, 1.0] },
        ];
        let grid_indices: [u32; 6] = [0, 1, 2, 0, 2, 3];
        let grid_vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("grid-vb"),
            contents: bytemuck::cast_slice(&grid_verts),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let grid_ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("grid-ib"),
            contents: bytemuck::cast_slice(&grid_indices),
            usage: wgpu::BufferUsages::INDEX,
        });

        let grid_obj_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("grid-obj-uniform"),
            contents: bytemuck::bytes_of(&ObjectUniforms {
                model: Matrix4::identity().into(),
                base_color: [1.0, 1.0, 1.0, 1.0],
                pbr_params: [0.0, 1.0, 0.0, 0.0],
                tint_override: [0.0, 0.0, 0.0, 0.0],
            }),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let grid_obj_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("grid-obj-bg"),
            layout: &object_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: grid_obj_buf.as_entire_binding(),
            }],
        });

        Ok(Self {
            device,
            queue,
            shadow_pipeline,
            bg_pipeline,
            pbr_opaque_pipeline,
            pbr_opaque_cull_pipeline,
            pbr_blend_pipeline,
            grid_pipeline,
            object_bgl,
            texture_bgl,
            frame_uniform_buf,
            shadow_view,
            shadow_frame_bind_group,
            frame_bind_group,
            default_sampler,
            white_tex_bind_group,
            grid_vb,
            grid_ib,
            grid_index_count: 6,
            grid_obj_bg,
            glb_cache: HashMap::new(),
            last_disk_check: None,
            targets: None,
            last_view_proj: Matrix4::identity(),
            last_camera_pos: Vector3::new(0.0, 5.0, 5.0),
        })
    }

    fn ensure_targets(&mut self, width: u32, height: u32) {
        let w = width.clamp(64, 2560);
        let h = height.clamp(64, 1600);
        if let Some(ref t) = self.targets {
            if t.width == w && t.height == h {
                return;
            }
        }

        let msaa_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("pbr-msaa"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: MSAA_SAMPLES,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let resolve_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("pbr-resolve"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let depth_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("pbr-depth"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: MSAA_SAMPLES,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });

        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let unpadded = w * 4;
        let padded_bytes_per_row = ((unpadded + align - 1) / align) * align;
        let readback_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pbr-readback"),
            size: (padded_bytes_per_row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        self.targets = Some(RenderTargets {
            width: w,
            height: h,
            msaa_view: msaa_tex.create_view(&wgpu::TextureViewDescriptor::default()),
            resolve_view: resolve_tex.create_view(&wgpu::TextureViewDescriptor::default()),
            resolve_tex,
            depth_view: depth_tex.create_view(&wgpu::TextureViewDescriptor::default()),
            readback_buf,
            padded_bytes_per_row,
        });
    }

    fn ensure_glb_loaded(&mut self, key: &str, signature: &str, full_path: &Path) {
        if let Some(existing) = self.glb_cache.get(key) {
            if existing.signature == signature {
                return;
            }
        }
        if !full_path.is_file() {
            return;
        }
        if let Ok(prims) = self.load_glb_file(full_path) {
            self.glb_cache.insert(
                key.to_string(),
                LoadedGlb {
                    signature: signature.to_string(),
                    primitives: prims,
                },
            );
        }
    }

    fn load_glb_file(&self, path: &Path) -> Result<Vec<GpuPrimitive>, String> {
        let (doc, buffers, images) = load_glb_with_meshopt(path)?;

        // Pre-upload all embedded glTF textures
        let mut tex_bgs: Vec<wgpu::BindGroup> = Vec::with_capacity(images.len());
        for img in &images {
            let rgba = gltf_image_to_rgba8(img);
            let bg = create_rgba_texture_bind_group(
                &self.device,
                &self.queue,
                &self.texture_bgl,
                &self.default_sampler,
                img.width,
                img.height,
                &rgba,
            );
            tex_bgs.push(bg);
        }

        let mut out = Vec::new();

        fn traverse_node(
            renderer: &MetalPbrRenderer,
            node: &gltf::Node,
            parent_xform: Matrix4<f32>,
            buffers: &[gltf::buffer::Data],
            tex_bgs: &[wgpu::BindGroup],
            out: &mut Vec<GpuPrimitive>,
        ) {
            let local_m = Matrix4::from(node.transform().matrix());
            let world_m = parent_xform * local_m;

            if let Some(mesh) = node.mesh() {
                for prim in mesh.primitives() {
                    if prim.mode() != gltf::mesh::Mode::Triangles {
                        continue;
                    }
                    let reader = prim.reader(|b| Some(&buffers[b.index()]));
                    let Some(pos_iter) = reader.read_positions() else {
                        continue;
                    };
                    let positions: Vec<[f32; 3]> = pos_iter.collect();
                    let normals: Vec<[f32; 3]> = reader
                        .read_normals()
                        .map(|it| it.collect())
                        .unwrap_or_else(|| vec![[0.0, 1.0, 0.0]; positions.len()]);
                    let uvs: Vec<[f32; 2]> = reader
                        .read_tex_coords(0)
                        .map(|tc| tc.into_f32().collect())
                        .unwrap_or_else(|| vec![[0.0, 0.0]; positions.len()]);
                    let indices: Vec<u32> = reader
                        .read_indices()
                        .map(|it| it.into_u32().collect())
                        .unwrap_or_else(|| (0..positions.len() as u32).collect());
                    if indices.is_empty() {
                        continue;
                    }

                    let mat = prim.material();
                    let pbr = mat.pbr_metallic_roughness();
                    let tex_transform = pbr
                        .base_color_texture()
                        .and_then(|info| info.texture_transform());

                    let mut verts = Vec::with_capacity(positions.len());
                    let mut p_min = [f32::INFINITY; 3];
                    let mut p_max = [f32::NEG_INFINITY; 3];
                    for i in 0..positions.len() {
                        let p = positions[i];
                        for k in 0..3 {
                            p_min[k] = p_min[k].min(p[k]);
                            p_max[k] = p_max[k].max(p[k]);
                        }
                        let mut uv = *uvs.get(i).unwrap_or(&[0.0, 0.0]);
                        if let Some(ref tt) = tex_transform {
                            let sc = tt.scale();
                            let off = tt.offset();
                            let rot = tt.rotation();
                            let (sx, sy) = (uv[0] * sc[0], uv[1] * sc[1]);
                            let (c, s) = (rot.cos(), rot.sin());
                            uv = [sx * c + sy * s + off[0], -sx * s + sy * c + off[1]];
                        }
                        verts.push(Vertex {
                            position: p,
                            normal: *normals.get(i).unwrap_or(&[0.0, 1.0, 0.0]),
                            uv,
                        });
                    }
                    if !p_min[0].is_finite() {
                        p_min = [0.0; 3];
                        p_max = [0.0; 3];
                    }

                    let base_color = pbr.base_color_factor();
                    let metallic = pbr.metallic_factor();
                    let roughness = pbr.roughness_factor();
                    let emissive = mat
                        .emissive_factor()
                        .iter()
                        .copied()
                        .fold(0.0_f32, f32::max)
                        * mat.emissive_strength().unwrap_or(1.0).min(4.0);
                    let is_transparent =
                        mat.alpha_mode() == gltf::material::AlphaMode::Blend || base_color[3] < 0.99;
                    let double_sided = mat.double_sided();

                    let tex_bg = pbr
                        .base_color_texture()
                        .and_then(|info| tex_bgs.get(info.texture().source().index()))
                        .cloned()
                        .unwrap_or_else(|| renderer.white_tex_bind_group.clone());

                    let vb = renderer.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("glb-vb"),
                        contents: bytemuck::cast_slice(&verts),
                        usage: wgpu::BufferUsages::VERTEX,
                    });
                    let ib = renderer.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("glb-ib"),
                        contents: bytemuck::cast_slice(&indices),
                        usage: wgpu::BufferUsages::INDEX,
                    });

                    let make_cached_bg = |alpha: f32| {
                        renderer.make_object_bg(&ObjectUniforms {
                            model: world_m.into(),
                            base_color: [base_color[0], base_color[1], base_color[2], alpha],
                            pbr_params: [metallic, roughness, emissive, 0.0],
                            tint_override: [0.0, 0.0, 0.0, 0.0],
                        })
                    };
                    let lc = Vector4::new(
                        (p_min[0] + p_max[0]) * 0.5,
                        (p_min[1] + p_max[1]) * 0.5,
                        (p_min[2] + p_max[2]) * 0.5,
                        1.0,
                    );
                    let wc = world_m * lc;

                    out.push(GpuPrimitive {
                        node_name: node.name().unwrap_or("").to_string(),
                        vertex_buffer: vb,
                        index_buffer: ib,
                        index_count: indices.len() as u32,
                        base_color,
                        metallic,
                        roughness,
                        emissive,
                        is_transparent,
                        double_sided,
                        local_transform: world_m,
                        tex_bind_group: tex_bg,
                        opaque_obj_bg: make_cached_bg(base_color[3]),
                        xray_site_bg: make_cached_bg(0.26),
                        xray_ext_bg: make_cached_bg(0.12),
                        xray_wall_bg: make_cached_bg(0.16),
                        world_center: [wc.x, wc.y, wc.z],
                        local_min: p_min,
                        local_max: p_max,
                    });
                }
            }

            for child in node.children() {
                traverse_node(renderer, &child, world_m, buffers, tex_bgs, out);
            }
        }

        for scene in doc.scenes() {
            for node in scene.nodes() {
                traverse_node(self, &node, Matrix4::identity(), &buffers, &tex_bgs, &mut out);
            }
        }

        Ok(out)
    }

    pub fn clear_cache(&mut self) {
        self.glb_cache.clear();
        self.last_disk_check = None;
    }

    /// Computes dynamic glTF Y-up `(center, radius)` bounding sphere across VISIBLE room shells & equipment.
    fn compute_scene_bounds_gltf(
        &self,
        scene: &TwinSceneResponse,
        hidden_rooms: &HashSet<String>,
        frame_full_site: bool,
    ) -> ([f32; 3], f32) {
        let has_house_shell = scene.room_shells.iter().any(|s| {
            !hidden_rooms.contains(&s.room_id) && !s.room_id.contains("site") && !s.room_id.contains("terrain")
        });
        let focus_house_only = !frame_full_site && has_house_shell;
        let mut min_p = [f32::INFINITY; 3];
        let mut max_p = [f32::NEG_INFINITY; 3];

        for shell in &scene.room_shells {
            if hidden_rooms.contains(&shell.room_id) {
                continue;
            }
            if focus_house_only && (shell.room_id.contains("site") || shell.room_id.contains("terrain")) {
                continue;
            }
            if let Some(loaded) = self.glb_cache.get(&shell.room_id) {
                for prim in &loaded.primitives {
                    let corners = [
                        [prim.local_min[0], prim.local_min[1], prim.local_min[2]],
                        [prim.local_max[0], prim.local_max[1], prim.local_max[2]],
                    ];
                    for c in corners {
                        let w = prim.local_transform * Vector4::new(c[0], c[1], c[2], 1.0);
                        min_p[0] = min_p[0].min(w.x);
                        min_p[1] = min_p[1].min(w.y);
                        min_p[2] = min_p[2].min(w.z);
                        max_p[0] = max_p[0].max(w.x);
                        max_p[1] = max_p[1].max(w.y);
                        max_p[2] = max_p[2].max(w.z);
                    }
                }
            }
        }
        for eq in &scene.equipment {
            if let Some(ref rid) = eq.asset.room_id {
                if hidden_rooms.contains(rid) {
                    continue;
                }
                if focus_house_only && (rid.contains("site") || rid.contains("terrain")) {
                    continue;
                }
            }
            let m = &eq.model;
            let gx = m.center_x as f32;
            let gy = m.center_z as f32;
            let gz = -(m.center_y as f32);
            let hx = (m.size_x as f32 * 0.5).max(0.2);
            let hy = (m.size_z as f32 * 0.5).max(0.2);
            let hz = (m.size_y as f32 * 0.5).max(0.2);
            min_p[0] = min_p[0].min(gx - hx);
            max_p[0] = max_p[0].max(gx + hx);
            min_p[1] = min_p[1].min(gy - hy);
            max_p[1] = max_p[1].max(gy + hy);
            min_p[2] = min_p[2].min(gz - hz);
            max_p[2] = max_p[2].max(gz + hz);
        }

        if !min_p[0].is_finite() {
            return ([0.0, 1.0, 0.0], 3.2);
        }
        let center = [
            (min_p[0] + max_p[0]) * 0.5,
            (min_p[1] + max_p[1]) * 0.48,
            (min_p[2] + max_p[2]) * 0.5,
        ];
        let dx = (max_p[0] - min_p[0]).max(1.5);
        let dy = (max_p[1] - min_p[1]).max(1.5);
        let dz = (max_p[2] - min_p[2]).max(1.5);
        let radius = ((dx * dx + dy * dy + dz * dz).sqrt() * 0.5).clamp(1.8, 75.0);
        (center, radius)
    }

    /// Renders the entire canonical TwinScene (real Blender/procedural `.glb` rooms + `.glb`
    /// equipment models + 3D volumetric MEP conduit tubes + shadows + MSAA) on Metal GPU
    /// and returns a zero-swizzle BGRA `Arc<RenderImage>` ready for GPUI `window.paint_image`.
    pub fn render_scene(
        &mut self,
        scene: &TwinSceneResponse,
        assets_dir: &Path,
        opts: &PbrRenderOptions<'_>,
    ) -> Result<Arc<RenderImage>, String> {
        let img = self.render_scene_bgra(scene, assets_dir, opts)?;
        Ok(Arc::new(RenderImage::new(smallvec![Frame::new(img)])))
    }

    /// Headless Metal PBR snapshot helper for autonomous AI visual verification:
    /// renders offscreen on Apple Silicon Metal GPU and saves an RGBA PNG without opening a window.
    pub fn render_scene_to_png(
        &mut self,
        scene: &TwinSceneResponse,
        assets_dir: &Path,
        opts: &PbrRenderOptions<'_>,
        out_png: &Path,
    ) -> Result<(), String> {
        let mut img = self.render_scene_bgra(scene, assets_dir, opts)?;
        for px in img.pixels_mut() {
            px.0.swap(0, 2); // BGRA8Unorm -> RGBA8 for standard PNG
        }
        if let Some(parent) = out_png.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| format!("mkdir snapshot dir: {e}"))?;
            }
        }
        img.save(out_png)
            .map_err(|e| format!("save snapshot png {}: {e}", out_png.display()))
    }

    fn render_scene_bgra(
        &mut self,
        scene: &TwinSceneResponse,
        assets_dir: &Path,
        opts: &PbrRenderOptions<'_>,
    ) -> Result<RgbaImage, String> {
        self.ensure_targets(opts.width, opts.height);

        // 1. Hot-load all room & equipment .glb meshes from disk (keyed by sha256 or file mtime)
        // Throttle filesystem mtime checks (every 2s or on cache miss) so orbiting never stalls on disk stat()!
        let should_stat_disk = self
            .last_disk_check
            .map(|t| t.elapsed().as_secs_f32() >= 2.0)
            .unwrap_or(true);
        if should_stat_disk {
            self.last_disk_check = Some(Instant::now());
        }
        for shell in &scene.room_shells {
            if !should_stat_disk && self.glb_cache.contains_key(&shell.room_id) {
                continue;
            }
            let rel = shell.glb_url.trim_start_matches("/assets/");
            let full = assets_dir.join(rel);
            let sig = std::fs::metadata(&full)
                .and_then(|m| m.modified())
                .map(|t| format!("{t:?}"))
                .unwrap_or_else(|_| rel.to_string());
            self.ensure_glb_loaded(&shell.room_id, &sig, &full);
        }
        for eq in &scene.equipment {
            if !should_stat_disk && self.glb_cache.contains_key(&eq.asset.id) {
                continue;
            }
            let full = assets_dir.join(&eq.model.glb_relative_path);
            self.ensure_glb_loaded(&eq.asset.id, &eq.model.glb_sha256, &full);
        }

        let t_width = self.targets.as_ref().unwrap().width;
        let t_height = self.targets.as_ref().unwrap().height;
        let aspect = (t_width as f32) / (t_height as f32).max(1.0);

        // 2. Dynamic auto-framed perspective camera orbiting VISIBLE scene bounds OR focused camera target!
        let (auto_center, auto_radius) =
            self.compute_scene_bounds_gltf(scene, opts.hidden_rooms, opts.frame_full_site);
        let pivot = opts.camera.target_world_gltf.unwrap_or(auto_center);
        // pan_x / pan_y are horizontal ground-plane offsets in glTF meters (X=East, Z=-North)
        let target = Point3::new(
            pivot[0] + opts.camera.pan_x,
            pivot[1],
            pivot[2] + opts.camera.pan_y,
        );
        let base_dist = opts
            .camera
            .dist_override
            .unwrap_or_else(|| (auto_radius * 2.05).clamp(3.2, 110.0));
        let dist = if opts.orthographic {
            (auto_radius * 3.0).clamp(12.0, 140.0)
        } else {
            (base_dist / opts.camera.zoom.clamp(0.20, 28.0)).clamp(0.75, 240.0)
        };
        let yaw = opts.camera.yaw_deg.to_radians();
        let max_pitch = if opts.orthographic { 89.8 } else { 86.0 };
        let pitch = opts.camera.pitch_deg.clamp(8.0, max_pitch).to_radians();

        let cam_x = target.x + dist * pitch.cos() * yaw.sin();
        let cam_y = target.y + dist * pitch.sin();
        let cam_z = target.z + dist * pitch.cos() * yaw.cos();
        let eye = Point3::new(cam_x, cam_y, cam_z);

        let up_vec = if opts.camera.pitch_deg >= 88.0 {
            Vector3::new(0.0, 0.0, -1.0)
        } else {
            Vector3::y()
        };
        let view = Matrix4::look_at_rh(&eye, &target, &up_vec);
        let proj = if opts.orthographic {
            let half_h = (auto_radius * 0.85 / opts.camera.zoom.clamp(0.20, 28.0)).clamp(0.75, 120.0);
            let half_w = half_h * aspect;
            ortho_wgpu_revz(
                -half_w,
                half_w,
                -half_h,
                half_h,
                0.1,
                (auto_radius * 8.0 + dist * 2.0).max(200.0),
            )
        } else {
            perspective_wgpu_revz(
                42.0_f32.to_radians(),
                aspect,
                (dist * 0.015).clamp(0.08, 0.80),
                (auto_radius * 10.0 + dist * 2.5).max(200.0),
            )
        };
        let view_proj = proj * view;
        self.last_view_proj = view_proj;
        self.last_camera_pos = eye.coords;

        // Dynamic directional sunlight (astronomical solar vector when sun_hour is set, else architectural key light)
        let (light_dir, auto_night_blend) = if let Some(hour) = opts.sun_hour {
            compute_solar_light_dir(40.0, hour, opts.foliage_season, opts.night_mode)
        } else {
            (
                Vector3::new(0.55, 0.85, 0.48).normalize(),
                if opts.night_mode { 1.0 } else { 0.0 },
            )
        };
        let light_target = Point3::new(auto_center[0], auto_center[1], auto_center[2]);
        let shadow_extent = (auto_radius * 1.45).clamp(4.5, 65.0);
        let light_eye = light_target + light_dir * (shadow_extent * 1.8);
        let light_view = Matrix4::look_at_rh(&light_eye, &light_target, &Vector3::y());
        let light_proj = ortho_wgpu(
            -shadow_extent,
            shadow_extent,
            -shadow_extent,
            shadow_extent,
            0.5,
            shadow_extent * 4.5,
        );
        let light_view_proj = light_proj * light_view;

        let bg_lin = hex_to_linear_rgb(opts.theme.bg0_h);
        let frame_u = FrameUniforms {
            view_proj: view_proj.into(),
            light_view_proj: light_view_proj.into(),
            camera_pos: [eye.x, eye.y, eye.z, 1.0],
            light_dir: [light_dir.x, light_dir.y, light_dir.z, auto_night_blend],
            bg_color: [bg_lin[0], bg_lin[1], bg_lin[2], 1.0],
        };
        self.queue
            .write_buffer(&self.frame_uniform_buf, 0, bytemuck::bytes_of(&frame_u));

        // 3. Collect Draw Calls (Room Shells + Equipment Models + 3D Conduit Tubes)
        struct DrawItem {
            vb_is_owned: Option<(wgpu::Buffer, wgpu::Buffer, u32)>,
            cache_key: Option<(String, usize)>,
            obj_bg: wgpu::BindGroup,
            tex_bg: wgpu::BindGroup,
            transparent: bool,
            double_sided: bool,
            casts_shadow: bool,
            sort_dist_sq: f32,
        }

        let mut draws: Vec<DrawItem> = Vec::with_capacity(1400);

        let room_layer_map: HashMap<&str, &str> = scene
            .rooms
            .iter()
            .map(|r| (r.id.as_str(), r.layer.as_str()))
            .collect();

        // Hide raw interior structural framing behind opaque finished walls/siding,
        // while keeping framing 100% solid & visible when peeled down to `Frame` on top of `Site` + `Foundation`!
        let finished_walls_visible = scene.room_shells.iter().any(|s| {
            !opts.hidden_rooms.contains(&s.room_id)
                && !s.room_id.starts_with("rm_framing_")
                && !s.room_id.contains("site")
                && !s.room_id.contains("terrain")
                && !s.room_id.contains("foundation")
        });

        // Room Shells (zero per-frame GPU buffer allocations via pre-baked static bind groups!)
        for shell in &scene.room_shells {
            if opts.hidden_rooms.contains(&shell.room_id) {
                continue;
            }
            if opts.show_walls && finished_walls_visible && shell.room_id.starts_with("rm_framing_") {
                continue;
            }
            let layer = room_layer_map
                .get(shell.room_id.as_str())
                .copied()
                .unwrap_or("architectural");
            let is_site_shell = shell.room_id.contains("site") || shell.room_id.contains("terrain");
            let is_ext_shell = shell.room_id.contains("exterior") || shell.room_id.contains("roof");
            if let Some(loaded) = self.glb_cache.get(&shell.room_id) {
                for (pi, prim) in loaded.primitives.iter().enumerate() {
                    let (xray_this, bg) = if !opts.show_walls {
                        if is_site_shell {
                            (true, prim.xray_site_bg.clone())
                        } else if is_ext_shell || layer == "property" {
                            (true, prim.xray_ext_bg.clone())
                        } else if pi == 0 {
                            (false, prim.opaque_obj_bg.clone())
                        } else {
                            (true, prim.xray_wall_bg.clone())
                        }
                    } else {
                        (false, prim.opaque_obj_bg.clone())
                    };
                    let dx = prim.world_center[0] - eye.x;
                    let dy = prim.world_center[1] - eye.y;
                    let dz = prim.world_center[2] - eye.z;
                    draws.push(DrawItem {
                        vb_is_owned: None,
                        cache_key: Some((shell.room_id.clone(), pi)),
                        obj_bg: bg,
                        tex_bg: prim.tex_bind_group.clone(),
                        transparent: prim.is_transparent || xray_this,
                        double_sided: prim.double_sided,
                        casts_shadow: !xray_this && !is_site_shell && prim.double_sided,
                        sort_dist_sq: dx * dx + dy * dy + dz * dz,
                    });
                }
            }
        }

        // Equipment Models (Building Z-up -> glTF Y-up: pos=(cx, cz, -cy), rotY=yaw)
        for eq in &scene.equipment {
            if opts.hidden_assets.contains(&eq.asset.id) {
                continue;
            }
            if let Some(ref rid) = eq.asset.room_id {
                if opts.hidden_rooms.contains(rid) {
                    continue;
                }
            }
            let m = &eq.model;
            let pos = Vector3::new(m.center_x as f32, m.center_z as f32, -(m.center_y as f32));
            let rot = Matrix4::from_axis_angle(&Vector3::y_axis(), (m.yaw_deg as f32).to_radians());
            let world_m = Matrix4::new_translation(&pos) * rot;

            let is_sel = opts.selected_asset_id == Some(eq.asset.id.as_str());
            let tint = if opts.show_outage_overlay {
                if opts.protected_assets.contains(&eq.asset.id) {
                    let c = hex_to_linear_rgb(opts.theme.green);
                    [c[0], c[1], c[2], 0.55]
                } else if opts.offline_assets.contains(&eq.asset.id) {
                    let c = hex_to_linear_rgb(opts.theme.red);
                    [c[0], c[1], c[2], 0.60]
                } else {
                    [0.0, 0.0, 0.0, 0.0]
                }
            } else {
                [0.0, 0.0, 0.0, 0.0]
            };

            let dx_e = pos.x - eye.x;
            let dy_e = pos.y - eye.y;
            let dz_e = pos.z - eye.z;
            let eq_dist_sq = dx_e * dx_e + dy_e * dy_e + dz_e * dz_e;

            // Parse optional `seasonal_foliage` rig state for botanical trees (`TreeFoliage*` / `TreeNeedles*`)
            let foliage_state: Option<(bool, Option<[f32; 3]>)> = if eq.asset.specs_json.contains("seasonal_foliage") {
                serde_json::from_str::<serde_json::Value>(&eq.asset.specs_json)
                    .ok()
                    .and_then(|v| {
                        let st = v.get("seasonal_states")?.get(opts.foliage_season)?;
                        let vis = st.get("visible").and_then(|b| b.as_bool()).unwrap_or(true);
                        let col = st.get("color_hex").and_then(|s| s.as_str()).and_then(|hx| {
                            let clean = hx.trim_start_matches('#');
                            u32::from_str_radix(clean, 16).ok().map(hex_to_linear_rgb)
                        });
                        Some((vis, col))
                    })
            } else {
                None
            };

            if let Some(loaded) = self.glb_cache.get(&eq.asset.id) {
                for (pi, prim) in loaded.primitives.iter().enumerate() {
                    let mut eff_base = prim.base_color;
                    let is_foliage_mesh = prim.node_name.starts_with("TreeFoliage")
                        || prim.node_name.starts_with("TreeNeedles");
                    if is_foliage_mesh {
                        if let Some((vis, opt_rgb)) = foliage_state {
                            if !vis {
                                continue;
                            }
                            if let Some(rgb) = opt_rgb {
                                // Preserve natural inner/outer shade contrast while adopting seasonal leaf color!
                                let shade = if prim.node_name.contains("inner") {
                                    0.72
                                } else if prim.node_name.contains("accent") {
                                    1.12
                                } else {
                                    1.0
                                };
                                eff_base = [
                                    (rgb[0] * shade).min(1.0),
                                    (rgb[1] * shade).min(1.0),
                                    (rgb[2] * shade).min(1.0),
                                    prim.base_color[3],
                                ];
                            }
                        }
                    }
                    let obj_u = ObjectUniforms {
                        model: (world_m * prim.local_transform).into(),
                        base_color: eff_base,
                        pbr_params: [
                            prim.metallic,
                            prim.roughness,
                            prim.emissive,
                            if is_sel { 1.0 } else { 0.0 },
                        ],
                        tint_override: tint,
                    };
                    let bg = self.make_object_bg(&obj_u);
                    draws.push(DrawItem {
                        vb_is_owned: None,
                        cache_key: Some((eq.asset.id.clone(), pi)),
                        obj_bg: bg,
                        tex_bg: prim.tex_bind_group.clone(),
                        transparent: prim.is_transparent,
                        double_sided: prim.double_sided,
                        casts_shadow: !prim.is_transparent,
                        sort_dist_sq: eq_dist_sq,
                    });
                }
            }
        }

        // 3D Volumetric MEP Conduit / Pipe Tubes (`system_edges`)
        if opts.show_connections {
            let site_hidden = opts.hidden_rooms.contains("rm_site_terrain");
            for conn in &scene.connections {
                if opts.hidden_run_domains.contains(&conn.domain) {
                    continue;
                }
                let is_underground = conn.points_bldg_z_up.iter().any(|p| p[2] < 0.0);
                if site_hidden && (conn.domain == "environmental" || conn.domain == "site") {
                    continue;
                }
                let pts_gltf: Vec<[f32; 3]> = conn
                    .points_bldg_z_up
                    .iter()
                    .map(|p| [p[0] as f32, p[2] as f32, -(p[1] as f32)])
                    .collect();
                let tube_r = if conn.domain == "environmental" || conn.domain == "site" || is_underground {
                    0.055
                } else {
                    0.015
                };
                if let Some((verts, idxs)) = build_tube_mesh(&pts_gltf, tube_r) {
                    let vb = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("tube-vb"),
                        contents: bytemuck::cast_slice(&verts),
                        usage: wgpu::BufferUsages::VERTEX,
                    });
                    let ib = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("tube-ib"),
                        contents: bytemuck::cast_slice(&idxs),
                        usage: wgpu::BufferUsages::INDEX,
                    });
                    let col = hex_to_linear_rgb(opts.theme.domain_hex(&conn.domain));
                    let obj_u = ObjectUniforms {
                        model: Matrix4::identity().into(),
                        base_color: [col[0], col[1], col[2], 1.0],
                        pbr_params: [0.35, 0.30, 0.45, 0.0],
                        tint_override: [0.0, 0.0, 0.0, 0.0],
                    };
                    let bg = self.make_object_bg(&obj_u);
                    draws.push(DrawItem {
                        vb_is_owned: Some((vb, ib, idxs.len() as u32)),
                        cache_key: None,
                        obj_bg: bg,
                        tex_bg: self.white_tex_bind_group.clone(),
                        transparent: false,
                        double_sided: true,
                        casts_shadow: true,
                        sort_dist_sq: 0.0,
                    });
                }
            }
        }

        // Dynamic Seasonal Event Actors (Santa's Sleigh & Rudolph, Halloween Ghosts, Firework Bursts) + Glowing Trails
        for actor in opts.dynamic_actors {
            let candidates = [
                assets_dir.join(&actor.glb_relative_path),
                assets_dir.join("blender_build").join(&actor.glb_relative_path),
            ];
            let glb_path = candidates.into_iter().find(|p| p.is_file());
            let pos_gltf = Vector3::new(
                actor.pos_bldg_z_up[0],
                actor.pos_bldg_z_up[2],
                -actor.pos_bldg_z_up[1],
            );
            let trans = Matrix4::new_translation(&pos_gltf);
            // Yaw around Y-up, pitch around local X, roll around local Z
            let rot_y = Matrix4::from_axis_angle(&Vector3::y_axis(), (-actor.yaw_deg).to_radians());
            let rot_x = Matrix4::from_axis_angle(&Vector3::x_axis(), actor.pitch_deg.to_radians());
            let rot_z = Matrix4::from_axis_angle(&Vector3::z_axis(), actor.roll_deg.to_radians());
            let scl = Matrix4::new_scaling(actor.scale.max(0.05));
            let actor_model = trans * rot_y * rot_x * rot_z * scl;

            if let Some(path) = glb_path {
                let key = path.to_string_lossy().to_string();
                self.ensure_glb_loaded(&key, &key, &path);
                if let Some(loaded) = self.glb_cache.get(&key) {
                    for (pi, prim) in loaded.primitives.iter().enumerate() {
                        let model = actor_model * prim.local_transform;
                        let is_glow = prim.emissive > 0.1
                            || prim.node_name.to_lowercase().contains("rudolph")
                            || prim.node_name.to_lowercase().contains("nose")
                            || prim.node_name.to_lowercase().contains("lantern")
                            || prim.node_name.to_lowercase().contains("star");
                        let obj_u = ObjectUniforms {
                            model: model.into(),
                            base_color: prim.base_color,
                            pbr_params: [
                                prim.metallic,
                                prim.roughness,
                                if is_glow {
                                    (prim.emissive.max(1.4)) * if opts.night_mode { 2.8 } else { 1.6 }
                                } else {
                                    prim.emissive
                                },
                                0.0,
                            ],
                            tint_override: [0.0, 0.0, 0.0, 0.0],
                        };
                        let bg = self.make_object_bg(&obj_u);
                        let sort_dist_sq = (pos_gltf - eye.coords).norm_squared();
                        draws.push(DrawItem {
                            vb_is_owned: None,
                            cache_key: Some((key.clone(), pi)),
                            obj_bg: bg,
                            tex_bg: prim.tex_bind_group.clone(),
                            transparent: prim.is_transparent,
                            double_sided: prim.double_sided,
                            casts_shadow: !prim.is_transparent,
                            sort_dist_sq,
                        });
                    }
                }
            }

            // Glowing 3D stardust / flight ribbon behind the animated actor
            if actor.trail_points_bldg_z_up.len() >= 2 {
                let trail_gltf: Vec<[f32; 3]> = actor
                    .trail_points_bldg_z_up
                    .iter()
                    .map(|p| [p[0], p[2], -p[1]])
                    .collect();
                if let Some((verts, idxs)) = build_tube_mesh(&trail_gltf, 0.075) {
                    let vb = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("event-trail-vb"),
                        contents: bytemuck::cast_slice(&verts),
                        usage: wgpu::BufferUsages::VERTEX,
                    });
                    let ib = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("event-trail-ib"),
                        contents: bytemuck::cast_slice(&idxs),
                        usage: wgpu::BufferUsages::INDEX,
                    });
                    let col = hex_to_linear_rgb(actor.trail_color_hex);
                    let obj_u = ObjectUniforms {
                        model: Matrix4::identity().into(),
                        base_color: [col[0], col[1], col[2], 0.82],
                        pbr_params: [0.0, 0.25, 2.4, 0.0],
                        tint_override: [0.0, 0.0, 0.0, 0.0],
                    };
                    let bg = self.make_object_bg(&obj_u);
                    draws.push(DrawItem {
                        vb_is_owned: Some((vb, ib, idxs.len() as u32)),
                        cache_key: None,
                        obj_bg: bg,
                        tex_bg: self.white_tex_bind_group.clone(),
                        transparent: true,
                        double_sided: true,
                        casts_shadow: false,
                        sort_dist_sq: 1.0,
                    });
                }
            }
        }

        // Back-to-front index order for smooth, non-flickering transparent glass & X-Ray blending
        let mut transparent_indices: Vec<usize> = draws
            .iter()
            .enumerate()
            .filter_map(|(i, d)| if d.transparent { Some(i) } else { None })
            .collect();
        transparent_indices.sort_by(|&a, &b| {
            draws[b]
                .sort_dist_sq
                .partial_cmp(&draws[a].sort_dist_sq)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        // 4. Encode Shadow Pass + 4x MSAA Main PBR Pass + GPU Readback
        let targets = self.targets.as_ref().unwrap();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("pbr-encoder"),
            });

        // Pass 1: 2048x2048 Directional Shadow Map
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow-pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.shadow_pipeline);
            pass.set_bind_group(0, &self.shadow_frame_bind_group, &[]);
            for d in &draws {
                if !d.casts_shadow {
                    continue;
                }
                pass.set_bind_group(1, &d.obj_bg, &[]);
                if let Some((ref vb, ref ib, cnt)) = d.vb_is_owned {
                    pass.set_vertex_buffer(0, vb.slice(..));
                    pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..cnt, 0, 0..1);
                } else if let Some((ref k, pi)) = d.cache_key {
                    let prim = &self.glb_cache[k].primitives[pi];
                    pass.set_vertex_buffer(0, prim.vertex_buffer.slice(..));
                    pass.set_index_buffer(prim.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..prim.index_count, 0, 0..1);
                }
            }
        }

        // Pass 2: 4x MSAA PBR Lighting + Studio Grid + Transparent Passes
        let bg_srgb = hex_to_srgb(opts.theme.bg0_h);
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main-pbr-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.msaa_view,
                    resolve_target: Some(&targets.resolve_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: bg_srgb[0] as f64,
                            g: bg_srgb[1] as f64,
                            b: bg_srgb[2] as f64,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            // Architectural Studio Gradient Backdrop
            pass.set_pipeline(&self.bg_pipeline);
            pass.set_bind_group(0, &self.frame_bind_group, &[]);
            pass.draw(0..3, 0..1);

            // Opaque PBR meshes (double-sided first, then glTF single-sided backface-culled ceilings/cutaways)
            pass.set_pipeline(&self.pbr_opaque_pipeline);
            pass.set_bind_group(0, &self.frame_bind_group, &[]);
            for d in &draws {
                if d.transparent || !d.double_sided {
                    continue;
                }
                pass.set_bind_group(1, &d.obj_bg, &[]);
                pass.set_bind_group(2, &d.tex_bg, &[]);
                if let Some((ref vb, ref ib, cnt)) = d.vb_is_owned {
                    pass.set_vertex_buffer(0, vb.slice(..));
                    pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..cnt, 0, 0..1);
                } else if let Some((ref k, pi)) = d.cache_key {
                    let prim = &self.glb_cache[k].primitives[pi];
                    pass.set_vertex_buffer(0, prim.vertex_buffer.slice(..));
                    pass.set_index_buffer(prim.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..prim.index_count, 0, 0..1);
                }
            }
            pass.set_pipeline(&self.pbr_opaque_cull_pipeline);
            pass.set_bind_group(0, &self.frame_bind_group, &[]);
            for d in &draws {
                if d.transparent || d.double_sided {
                    continue;
                }
                pass.set_bind_group(1, &d.obj_bg, &[]);
                pass.set_bind_group(2, &d.tex_bg, &[]);
                if let Some((ref k, pi)) = d.cache_key {
                    let prim = &self.glb_cache[k].primitives[pi];
                    pass.set_vertex_buffer(0, prim.vertex_buffer.slice(..));
                    pass.set_index_buffer(prim.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..prim.index_count, 0, 0..1);
                }
            }

            // Studio Floor Grid
            pass.set_pipeline(&self.grid_pipeline);
            pass.set_bind_group(0, &self.frame_bind_group, &[]);
            pass.set_bind_group(1, &self.grid_obj_bg, &[]);
            pass.set_bind_group(2, &self.white_tex_bind_group, &[]);
            pass.set_vertex_buffer(0, self.grid_vb.slice(..));
            pass.set_index_buffer(self.grid_ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.grid_index_count, 0, 0..1);

            // Transparent meshes sorted back-to-front (camera FOV cones, glass, X-Ray walls)
            pass.set_pipeline(&self.pbr_blend_pipeline);
            pass.set_bind_group(0, &self.frame_bind_group, &[]);
            for &idx in &transparent_indices {
                let d = &draws[idx];
                pass.set_bind_group(1, &d.obj_bg, &[]);
                pass.set_bind_group(2, &d.tex_bg, &[]);
                if let Some((ref k, pi)) = d.cache_key {
                    let prim = &self.glb_cache[k].primitives[pi];
                    pass.set_vertex_buffer(0, prim.vertex_buffer.slice(..));
                    pass.set_index_buffer(prim.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..prim.index_count, 0, 0..1);
                }
            }
        }

        // Copy resolved BGRA8Unorm texture into readback buffer
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &targets.resolve_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &targets.readback_buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(targets.padded_bytes_per_row),
                    rows_per_image: Some(targets.height),
                },
            },
            wgpu::Extent3d {
                width: targets.width,
                height: targets.height,
                depth_or_array_layers: 1,
            },
        );

        self.queue.submit(Some(encoder.finish()));

        // Map buffer synchronously (fast unified-memory copy on Apple Silicon Metal!)
        let slice = targets.readback_buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        self.device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|_| "GPU readback channel error".to_string())?
            .map_err(|e| format!("GPU map error: {e:?}"))?;

        let mapped = slice.get_mapped_range();
        let row_bytes = (targets.width * 4) as usize;
        let padded = targets.padded_bytes_per_row as usize;
        let mut pixels = Vec::with_capacity(row_bytes * targets.height as usize);
        for row in 0..targets.height as usize {
            let start = row * padded;
            pixels.extend_from_slice(&mapped[start..start + row_bytes]);
        }
        drop(mapped);
        targets.readback_buf.unmap();

        let img = RgbaImage::from_raw(targets.width, targets.height, pixels)
            .ok_or("Failed to wrap BGRA frame buffer")?;
        Ok(img)
    }

    /// True 3D Ray-OBB click picking in the Metal PBR viewport.
    /// `norm_x`, `norm_y` are normalized `[0..1]` coordinates inside the viewport.
    pub fn pick_asset(
        &self,
        scene: &TwinSceneResponse,
        hidden_rooms: &HashSet<String>,
        hidden_assets: &HashSet<String>,
        norm_x: f32,
        norm_y: f32,
    ) -> Option<String> {
        let inv_vp = self.last_view_proj.try_inverse()?;
        let ndc_x = norm_x * 2.0 - 1.0;
        let ndc_y = 1.0 - norm_y * 2.0;

        // Reversed-Z NDC: near plane = 1.0, far plane = 0.0
        let near_h = inv_vp * Vector4::new(ndc_x, ndc_y, 1.0, 1.0);
        let far_h = inv_vp * Vector4::new(ndc_x, ndc_y, 0.0, 1.0);
        let near = near_h.xyz() / near_h.w;
        let far = far_h.xyz() / far_h.w;
        let ray_origin = self.last_camera_pos;
        let ray_dir = (far - near).normalize();

        let mut best: Option<(f32, String)> = None;
        for eq in &scene.equipment {
            if hidden_assets.contains(&eq.asset.id) {
                continue;
            }
            if let Some(ref rid) = eq.asset.room_id {
                if hidden_rooms.contains(rid) {
                    continue;
                }
            }
            let m = &eq.model;
            let pos = Vector3::new(m.center_x as f32, m.center_z as f32, -(m.center_y as f32));
            let rot = Matrix4::from_axis_angle(&Vector3::y_axis(), (m.yaw_deg as f32).to_radians());
            let world = Matrix4::new_translation(&pos) * rot;
            let Some(inv_model) = world.try_inverse() else {
                continue;
            };
            let lo = (inv_model * Vector4::new(ray_origin.x, ray_origin.y, ray_origin.z, 1.0)).xyz();
            let ld = (inv_model * Vector4::new(ray_dir.x, ray_dir.y, ray_dir.z, 0.0)).xyz();

            // Local glTF half extents: W=size_x, H=size_z, D=size_y (+small pick padding)
            let half = Vector3::new(
                (m.size_x as f32 * 0.5).max(0.08) + 0.04,
                (m.size_z as f32 * 0.5).max(0.08) + 0.04,
                (m.size_y as f32 * 0.5).max(0.08) + 0.04,
            );
            if let Some(t_hit) = ray_aabb_hit(lo, ld, -half, half) {
                if best.as_ref().map(|(d, _)| t_hit < *d).unwrap_or(true) {
                    best = Some((t_hit, eq.asset.id.clone()));
                }
            }
        }
        best.map(|(_, id)| id)
    }

    /// Returns the 3D center `[cx, cy, cz]` and bounding radius in glTF Y-up world coordinates for a loaded room shell.
    pub fn room_center_and_radius_gltf(&self, room_id: &str) -> Option<([f32; 3], f32)> {
        let loaded = self.glb_cache.get(room_id)?;
        if loaded.primitives.is_empty() {
            return None;
        }
        let mut mn = [f32::INFINITY; 3];
        let mut mx = [f32::NEG_INFINITY; 3];
        for prim in &loaded.primitives {
            let corners = [
                [prim.local_min[0], prim.local_min[1], prim.local_min[2]],
                [prim.local_max[0], prim.local_min[1], prim.local_min[2]],
                [prim.local_min[0], prim.local_max[1], prim.local_min[2]],
                [prim.local_max[0], prim.local_max[1], prim.local_min[2]],
                [prim.local_min[0], prim.local_min[1], prim.local_max[2]],
                [prim.local_max[0], prim.local_min[1], prim.local_max[2]],
                [prim.local_min[0], prim.local_max[1], prim.local_max[2]],
                [prim.local_max[0], prim.local_max[1], prim.local_max[2]],
            ];
            for c in corners {
                let wp = prim.local_transform * Vector4::new(c[0], c[1], c[2], 1.0);
                for k in 0..3 {
                    mn[k] = mn[k].min(wp[k]);
                    mx[k] = mx[k].max(wp[k]);
                }
            }
        }
        if !mn[0].is_finite() {
            return None;
        }
        let center = [(mn[0] + mx[0]) * 0.5, (mn[1] + mx[1]) * 0.46, (mn[2] + mx[2]) * 0.5];
        let dx = (mx[0] - mn[0]).max(1.2);
        let dy = (mx[1] - mn[1]).max(1.2);
        let dz = (mx[2] - mn[2]).max(1.2);
        let radius = ((dx * dx + dy * dy + dz * dz).sqrt() * 0.5).clamp(1.2, 24.0);
        Some((center, radius))
    }

    /// Returns the top-center `[cx, max_y, cz]` in glTF Y-up world coordinates for a loaded room shell.
    pub fn room_top_center_world(&self, room_id: &str) -> Option<[f32; 3]> {
        let loaded = self.glb_cache.get(room_id)?;
        if loaded.primitives.is_empty() {
            return None;
        }
        let mut mn = [f32::INFINITY; 3];
        let mut mx = [f32::NEG_INFINITY; 3];
        for prim in &loaded.primitives {
            let corners = [
                [prim.local_min[0], prim.local_min[1], prim.local_min[2]],
                [prim.local_max[0], prim.local_min[1], prim.local_min[2]],
                [prim.local_min[0], prim.local_max[1], prim.local_min[2]],
                [prim.local_max[0], prim.local_max[1], prim.local_min[2]],
                [prim.local_min[0], prim.local_min[1], prim.local_max[2]],
                [prim.local_max[0], prim.local_min[1], prim.local_max[2]],
                [prim.local_min[0], prim.local_max[1], prim.local_max[2]],
                [prim.local_max[0], prim.local_max[1], prim.local_max[2]],
            ];
            for c in corners {
                let wp = prim.local_transform * Vector4::new(c[0], c[1], c[2], 1.0);
                for k in 0..3 {
                    mn[k] = mn[k].min(wp[k]);
                    mx[k] = mx[k].max(wp[k]);
                }
            }
        }
        if !mn[0].is_finite() {
            return None;
        }
        Some([(mn[0] + mx[0]) * 0.5, mx[1], (mn[2] + mx[2]) * 0.5])
    }

    /// Projects a glTF Y-up 3D world point onto viewport screen coordinates using the active PBR camera.
    pub fn project_world_to_viewport(
        &self,
        world_gltf: [f32; 3],
        bounds: gpui::Bounds<gpui::Pixels>,
    ) -> Option<gpui::Point<gpui::Pixels>> {
        let clip = self.last_view_proj
            * Vector4::new(world_gltf[0], world_gltf[1], world_gltf[2], 1.0);
        if clip.w <= 0.01 {
            return None;
        }
        let ndc_x = clip.x / clip.w;
        let ndc_y = clip.y / clip.w;
        if ndc_x.abs() > 1.05 || ndc_y.abs() > 1.05 {
            return None;
        }
        let bw: f32 = bounds.size.width.into();
        let bh: f32 = bounds.size.height.into();
        let sx = f32::from(bounds.origin.x) + (ndc_x * 0.5 + 0.5) * bw;
        let sy = f32::from(bounds.origin.y) + (0.5 - ndc_y * 0.5) * bh;
        Some(gpui::point(gpui::px(sx), gpui::px(sy)))
    }

    /// Unprojects normalized viewport coordinates `[0..1]` onto a horizontal glTF Y-up plane
    /// (`y = plane_y_gltf`) for smooth 60fps direct 3D drag-to-move equipment positioning!
    /// Returns canonical Building Z-up `[x, y, z]`.
    pub fn ray_intersect_horizontal_plane_bldg(
        &self,
        norm_x: f32,
        norm_y: f32,
        plane_z_bldg: f32,
    ) -> Option<[f64; 3]> {
        let inv_vp = self.last_view_proj.try_inverse()?;
        let ndc_x = norm_x * 2.0 - 1.0;
        let ndc_y = 1.0 - norm_y * 2.0;

        // Reversed-Z NDC: near plane = 1.0, far plane = 0.0
        let near_h = inv_vp * Vector4::new(ndc_x, ndc_y, 1.0, 1.0);
        let far_h = inv_vp * Vector4::new(ndc_x, ndc_y, 0.0, 1.0);
        let near = near_h.xyz() / near_h.w;
        let far = far_h.xyz() / far_h.w;
        let ray_origin = self.last_camera_pos;
        let ray_dir = (far - near).normalize();

        if ray_dir.y.abs() < 1e-4 {
            return None;
        }
        let t = (plane_z_bldg - ray_origin.y) / ray_dir.y;
        if t <= 0.0 || t > 80.0 {
            return None;
        }
        let hit_gltf = ray_origin + ray_dir * t;
        // Convert glTF Y-up (x, y, z) -> Building Z-up (x, -z, y)
        Some([hit_gltf.x as f64, (-hit_gltf.z) as f64, plane_z_bldg as f64])
    }

    fn make_object_bg(&self, u: &ObjectUniforms) -> wgpu::BindGroup {
        let buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("obj-uniform"),
            contents: bytemuck::bytes_of(u),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("obj-bg"),
            layout: &self.object_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buf.as_entire_binding(),
            }],
        })
    }
}

fn ray_aabb_hit(origin: Vector3<f32>, dir: Vector3<f32>, min_b: Vector3<f32>, max_b: Vector3<f32>) -> Option<f32> {
    let mut tmin = 0.0_f32;
    let mut tmax = f32::INFINITY;
    for i in 0..3 {
        if dir[i].abs() < 1e-6 {
            if origin[i] < min_b[i] || origin[i] > max_b[i] {
                return None;
            }
        } else {
            let inv = 1.0 / dir[i];
            let mut t1 = (min_b[i] - origin[i]) * inv;
            let mut t2 = (max_b[i] - origin[i]) * inv;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            tmin = tmin.max(t1);
            tmax = tmax.min(t2);
            if tmin > tmax {
                return None;
            }
        }
    }
    Some(tmin)
}

fn perspective_wgpu_revz(fovy: f32, aspect: f32, znear: f32, zfar: f32) -> Matrix4<f32> {
    let f = 1.0 / (fovy * 0.5).tan();
    let inv = 1.0 / (zfar - znear);
    Matrix4::new(
        f / aspect, 0.0, 0.0, 0.0,
        0.0, f, 0.0, 0.0,
        0.0, 0.0, znear * inv, znear * zfar * inv,
        0.0, 0.0, -1.0, 0.0,
    )
}

fn ortho_wgpu_revz(left: f32, right: f32, bottom: f32, top: f32, near: f32, far: f32) -> Matrix4<f32> {
    let rml = right - left;
    let tmb = top - bottom;
    let fmn = far - near;
    Matrix4::new(
        2.0 / rml, 0.0, 0.0, -(right + left) / rml,
        0.0, 2.0 / tmb, 0.0, -(top + bottom) / tmb,
        0.0, 0.0, 1.0 / fmn, far / fmn,
        0.0, 0.0, 0.0, 1.0,
    )
}

fn ortho_wgpu(left: f32, right: f32, bottom: f32, top: f32, near: f32, far: f32) -> Matrix4<f32> {
    let rml = right - left;
    let tmb = top - bottom;
    let fmn = far - near;
    Matrix4::new(
        2.0 / rml, 0.0, 0.0, -(right + left) / rml,
        0.0, 2.0 / tmb, 0.0, -(top + bottom) / tmb,
        0.0, 0.0, -1.0 / fmn, -near / fmn,
        0.0, 0.0, 0.0, 1.0,
    )
}

fn downsample_rgba_box2(src: &[u8], sw: u32, sh: u32) -> (u32, u32, Vec<u8>) {
    let dw = (sw / 2).max(1);
    let dh = (sh / 2).max(1);
    let mut dst = vec![0u8; (dw * dh * 4) as usize];
    for y in 0..dh {
        let sy0 = (y * 2).min(sh - 1);
        let sy1 = (y * 2 + 1).min(sh - 1);
        for x in 0..dw {
            let sx0 = (x * 2).min(sw - 1);
            let sx1 = (x * 2 + 1).min(sw - 1);
            let p00 = ((sy0 * sw + sx0) * 4) as usize;
            let p10 = ((sy0 * sw + sx1) * 4) as usize;
            let p01 = ((sy1 * sw + sx0) * 4) as usize;
            let p11 = ((sy1 * sw + sx1) * 4) as usize;
            let o = ((y * dw + x) * 4) as usize;
            for c in 0..4 {
                let sum = src[p00 + c] as u32
                    + src[p10 + c] as u32
                    + src[p01 + c] as u32
                    + src[p11 + c] as u32;
                dst[o + c] = ((sum + 2) / 4) as u8;
            }
        }
    }
    (dw, dh, dst)
}

fn create_rgba_texture_bind_group(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> wgpu::BindGroup {
    let w0 = width.max(1);
    let h0 = height.max(1);
    let mip_level_count = w0.max(h0).ilog2() + 1;
    let size = wgpu::Extent3d {
        width: w0,
        height: h0,
        depth_or_array_layers: 1,
    };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("glb-base-tex"),
        size,
        mip_level_count,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut cur_w = w0;
    let mut cur_h = h0;
    let mut cur_data = rgba.to_vec();
    for level in 0..mip_level_count {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &cur_data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * cur_w),
                rows_per_image: Some(cur_h),
            },
            wgpu::Extent3d {
                width: cur_w,
                height: cur_h,
                depth_or_array_layers: 1,
            },
        );
        if level + 1 < mip_level_count {
            let (nw, nh, ndata) = downsample_rgba_box2(&cur_data, cur_w, cur_h);
            cur_w = nw;
            cur_h = nh;
            cur_data = ndata;
        }
    }
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("tex-bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

fn gltf_image_to_rgba8(img: &gltf::image::Data) -> Vec<u8> {
    match img.format {
        gltf::image::Format::R8G8B8A8 => img.pixels.clone(),
        gltf::image::Format::R8G8B8 => {
            let mut out = Vec::with_capacity((img.width * img.height * 4) as usize);
            for chunk in img.pixels.chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        gltf::image::Format::R8 => {
            let mut out = Vec::with_capacity((img.width * img.height * 4) as usize);
            for &g in &img.pixels {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        gltf::image::Format::R8G8 => {
            let mut out = Vec::with_capacity((img.width * img.height * 4) as usize);
            for chunk in img.pixels.chunks_exact(2) {
                out.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            out
        }
        _ => vec![255u8; (img.width * img.height * 4) as usize],
    }
}

/// Generates a smooth 8-sided 3D cylindrical conduit/pipe mesh along a sequence of glTF Y-up points.
fn build_tube_mesh(points: &[[f32; 3]], radius: f32) -> Option<(Vec<Vertex>, Vec<u32>)> {
    if points.len() < 2 {
        return None;
    }
    let segs = 8usize;
    let mut verts: Vec<Vertex> = Vec::new();
    let mut idxs: Vec<u32> = Vec::new();

    for seg in points.windows(2) {
        let a = Vector3::new(seg[0][0], seg[0][1], seg[0][2]);
        let b = Vector3::new(seg[1][0], seg[1][1], seg[1][2]);
        let diff = b - a;
        let len = diff.norm();
        if len < 1e-4 {
            continue;
        }
        let dir = diff / len;
        let ref_up = if dir.y.abs() < 0.9 {
            Vector3::y()
        } else {
            Vector3::x()
        };
        let right = dir.cross(&ref_up).normalize();
        let up = right.cross(&dir).normalize();

        let base = verts.len() as u32;
        for i in 0..=segs {
            let theta = 2.0 * std::f32::consts::PI * (i as f32) / (segs as f32);
            let n = right * theta.cos() + up * theta.sin();
            let pa = a + n * radius;
            let pb = b + n * radius;
            verts.push(Vertex {
                position: [pa.x, pa.y, pa.z],
                normal: [n.x, n.y, n.z],
                uv: [0.0, 0.0],
            });
            verts.push(Vertex {
                position: [pb.x, pb.y, pb.z],
                normal: [n.x, n.y, n.z],
                uv: [1.0, 0.0],
            });
        }
        for i in 0..segs {
            let v0 = base + (i as u32) * 2;
            let v1 = v0 + 1;
            let v2 = v0 + 2;
            let v3 = v0 + 3;
            idxs.extend_from_slice(&[v0, v2, v3, v0, v3, v1]);
        }
    }

    if idxs.is_empty() {
        None
    } else {
        Some((verts, idxs))
    }
}

fn hex_to_srgb(hex: u32) -> [f32; 3] {
    [
        ((hex >> 16) & 0xFF) as f32 / 255.0,
        ((hex >> 8) & 0xFF) as f32 / 255.0,
        (hex & 0xFF) as f32 / 255.0,
    ]
}

fn hex_to_linear_rgb(hex: u32) -> [f32; 3] {
    let s = hex_to_srgb(hex);
    [s[0].powf(2.2), s[1].powf(2.2), s[2].powf(2.2)]
}

/// Computes an astronomical directional sun vector in glTF Y-up space (`+X = East`, `-Z = North`, `+Y = Up`)
/// from latitude, local solar hour (`6.0..=21.0`), and season (`spring | summer | autumn | winter`).
/// Also returns a smooth night/twilight blend factor `0.0..=1.0` when the sun dips near/below the horizon.
fn compute_solar_light_dir(
    lat_deg: f32,
    hour_local: f32,
    season: &str,
    force_night: bool,
) -> (Vector3<f32>, f32) {
    let decl_deg: f32 = match season {
        "summer" => 22.0,
        "winter" => -22.0,
        "spring" => 8.0,
        "autumn" => -8.0,
        _ => 12.0,
    };
    let lat = lat_deg.to_radians();
    let decl = decl_deg.to_radians();
    // Hour angle: 0 at 12:30 solar noon, -15 deg/hr morning (East), +15 deg/hr afternoon (West)
    let ha = ((hour_local - 12.5) * 15.0).to_radians();

    let sin_alt = lat.sin() * decl.sin() + lat.cos() * decl.cos() * ha.cos();
    let alt = sin_alt.clamp(-1.0, 1.0).asin();
    let cos_alt = alt.cos().max(1e-4);

    // Azimuth: 0 = North, +90 = East, 180 = South, 270 = West
    let sin_az = -decl.cos() * ha.sin() / cos_alt;
    let cos_az = (decl.sin() - lat.sin() * sin_alt) / (lat.cos() * cos_alt);
    let az = sin_az.atan2(cos_az);

    // Map (East, Up, South) -> glTF (+X = East, +Y = Up, +Z = South)
    let eff_alt = alt.max(12.0_f32.to_radians());
    let east = eff_alt.cos() * az.sin();
    let north = eff_alt.cos() * az.cos();
    let up = eff_alt.sin();
    let dir = Vector3::new(east, up, -north).normalize();

    let alt_deg = alt.to_degrees();
    let night_blend = if force_night {
        1.0
    } else if alt_deg < 2.0 {
        1.0
    } else if alt_deg < 14.0 {
        ((14.0 - alt_deg) / 12.0).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (dir, night_blend)
}

/// Loads a `.glb` file into `gltf::Document` + buffers + images, transparently decoding
/// `EXT_meshopt_compression` (via `meshopt`) and promoting `KHR_mesh_quantization` vertex
/// accessors to F32 when present so `sentinel-studio` natively renders `gltfpack -cc` bundles.
fn load_glb_with_meshopt(
    path: &Path,
) -> Result<(gltf::Document, Vec<gltf::buffer::Data>, Vec<gltf::image::Data>), String> {
    let raw = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    if raw.len() >= 20 && &raw[0..4] == b"glTF" {
        let json_len = u32::from_le_bytes([raw[12], raw[13], raw[14], raw[15]]) as usize;
        let json_type = u32::from_le_bytes([raw[16], raw[17], raw[18], raw[19]]);
        if json_type == 0x4E4F_534A && raw.len() >= 20 + json_len {
            let json_slice = &raw[20..20 + json_len];
            let needs_decode = json_slice
                .windows(b"EXT_meshopt_compression".len())
                .any(|w| w == b"EXT_meshopt_compression")
                || json_slice
                    .windows(b"KHR_mesh_quantization".len())
                    .any(|w| w == b"KHR_mesh_quantization");
            if needs_decode {
                let decoded_glb = decode_meshopt_and_quantized_glb(&raw)
                    .map_err(|e| format!("meshopt decode {}: {e}", path.display()))?;
                return gltf::import_slice(&decoded_glb)
                    .map_err(|e| format!("gltf import_slice {}: {e}", path.display()));
            }
        }
    }
    gltf::import(path).map_err(|e| format!("gltf import {}: {e}", path.display()))
}

fn decode_meshopt_and_quantized_glb(raw: &[u8]) -> Result<Vec<u8>, String> {
    if raw.len() < 20 || &raw[0..4] != b"glTF" {
        return Err("invalid GLB header".into());
    }
    let json_len = u32::from_le_bytes([raw[12], raw[13], raw[14], raw[15]]) as usize;
    let json_type = u32::from_le_bytes([raw[16], raw[17], raw[18], raw[19]]);
    if json_type != 0x4E4F_534A || raw.len() < 20 + json_len {
        return Err("invalid GLB JSON chunk".into());
    }
    let mut json_val: serde_json::Value =
        serde_json::from_slice(&raw[20..20 + json_len]).map_err(|e| format!("json parse: {e}"))?;

    let bin_start = 20 + json_len;
    let orig_bin: &[u8] = if raw.len() >= bin_start + 8 {
        let bin_len = u32::from_le_bytes([
            raw[bin_start],
            raw[bin_start + 1],
            raw[bin_start + 2],
            raw[bin_start + 3],
        ]) as usize;
        let bin_type = u32::from_le_bytes([
            raw[bin_start + 4],
            raw[bin_start + 5],
            raw[bin_start + 6],
            raw[bin_start + 7],
        ]);
        if bin_type == 0x004E_4942 && raw.len() >= bin_start + 8 + bin_len {
            &raw[bin_start + 8..bin_start + 8 + bin_len]
        } else {
            &[]
        }
    } else {
        &[]
    };

    let mut new_bin: Vec<u8> = Vec::with_capacity(orig_bin.len() * 2);

    // 1. Decode all EXT_meshopt_compression bufferViews and pack all bufferViews into new_bin
    if let Some(bvs) = json_val.get_mut("bufferViews").and_then(|v| v.as_array_mut()) {
        for bv in bvs.iter_mut() {
            let Some(obj) = bv.as_object_mut() else {
                continue;
            };
            while new_bin.len() % 4 != 0 {
                new_bin.push(0);
            }
            let new_off = new_bin.len();

            if let Some(ext) = obj
                .get("extensions")
                .and_then(|e| e.get("EXT_meshopt_compression"))
                .cloned()
            {
                let src_off = ext.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let src_len = ext
                    .get("byteLength")
                    .and_then(|v| v.as_u64())
                    .ok_or("EXT_meshopt_compression missing byteLength")?
                    as usize;
                let stride = ext
                    .get("byteStride")
                    .and_then(|v| v.as_u64())
                    .ok_or("EXT_meshopt_compression missing byteStride")?
                    as usize;
                let count = ext
                    .get("count")
                    .and_then(|v| v.as_u64())
                    .ok_or("EXT_meshopt_compression missing count")?
                    as usize;
                let mode = ext
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .ok_or("EXT_meshopt_compression missing mode")?;
                let filter = ext.get("filter").and_then(|v| v.as_str()).unwrap_or("NONE");

                if src_off + src_len > orig_bin.len() {
                    return Err("EXT_meshopt_compression slice out of bounds".into());
                }
                let src_slice = &orig_bin[src_off..src_off + src_len];
                let mut decoded = vec![0u8; count * stride];

                let rc = unsafe {
                    match mode {
                        "ATTRIBUTES" => meshopt::ffi::meshopt_decodeVertexBuffer(
                            decoded.as_mut_ptr().cast(),
                            count,
                            stride,
                            src_slice.as_ptr(),
                            src_slice.len(),
                        ),
                        "TRIANGLES" => meshopt::ffi::meshopt_decodeIndexBuffer(
                            decoded.as_mut_ptr().cast(),
                            count,
                            stride,
                            src_slice.as_ptr(),
                            src_slice.len(),
                        ),
                        "INDICES" => meshopt::ffi::meshopt_decodeIndexSequence(
                            decoded.as_mut_ptr().cast(),
                            count,
                            stride,
                            src_slice.as_ptr(),
                            src_slice.len(),
                        ),
                        other => return Err(format!("unsupported meshopt mode: {other}")),
                    }
                };
                if rc != 0 {
                    return Err(format!("meshopt decode ({mode}) failed with rc={rc}"));
                }

                unsafe {
                    match filter {
                        "NONE" => {}
                        "OCTAHEDRAL" => meshopt::ffi::meshopt_decodeFilterOct(
                            decoded.as_mut_ptr().cast(),
                            count,
                            stride,
                        ),
                        "QUATERNION" => meshopt::ffi::meshopt_decodeFilterQuat(
                            decoded.as_mut_ptr().cast(),
                            count,
                            stride,
                        ),
                        "EXPONENTIAL" => meshopt::ffi::meshopt_decodeFilterExp(
                            decoded.as_mut_ptr().cast(),
                            count,
                            stride,
                        ),
                        "COLOR" => meshopt::ffi::meshopt_decodeFilterColor(
                            decoded.as_mut_ptr().cast(),
                            count,
                            stride,
                        ),
                        _ => {}
                    }
                }

                let decoded_len = decoded.len();
                new_bin.extend_from_slice(&decoded);
                obj.insert("buffer".into(), serde_json::json!(0));
                obj.insert("byteOffset".into(), serde_json::json!(new_off));
                obj.insert("byteLength".into(), serde_json::json!(decoded_len));
                if let Some(exts) = obj.get_mut("extensions").and_then(|e| e.as_object_mut()) {
                    exts.remove("EXT_meshopt_compression");
                    if exts.is_empty() {
                        obj.remove("extensions");
                    }
                }
            } else {
                let src_off = obj.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let src_len = obj.get("byteLength").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                if src_off + src_len <= orig_bin.len() {
                    new_bin.extend_from_slice(&orig_bin[src_off..src_off + src_len]);
                } else {
                    new_bin.resize(new_off + src_len, 0);
                }
                obj.insert("buffer".into(), serde_json::json!(0));
                obj.insert("byteOffset".into(), serde_json::json!(new_off));
                obj.insert("byteLength".into(), serde_json::json!(src_len));
            }
        }
    }

    // 2. Promote any KHR_mesh_quantization vertex attributes (POSITION / NORMAL / TEXCOORD_*)
    //    from integer component types (I8/U8/I16/U16) to F32 so gltf 1.4 reads them natively.
    let mut quantized_attr_accessors: std::collections::HashSet<usize> =
        std::collections::HashSet::new();
    if let Some(meshes) = json_val.get("meshes").and_then(|v| v.as_array()) {
        for mesh in meshes {
            if let Some(prims) = mesh.get("primitives").and_then(|v| v.as_array()) {
                for prim in prims {
                    if let Some(attrs) = prim.get("attributes").and_then(|v| v.as_object()) {
                        for (k, v) in attrs {
                            if (k == "POSITION" || k == "NORMAL" || k.starts_with("TEXCOORD_"))
                                && v.as_u64().is_some()
                            {
                                quantized_attr_accessors.insert(v.as_u64().unwrap() as usize);
                            }
                        }
                    }
                }
            }
        }
    }

    let bv_meta: Vec<(usize, usize, Option<usize>)> = json_val
        .get("bufferViews")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|bv| {
                    let off = bv.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                    let len = bv.get("byteLength").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                    let stride = bv.get("byteStride").and_then(|v| v.as_u64()).map(|s| s as usize);
                    (off, len, stride)
                })
                .collect()
        })
        .unwrap_or_default();

    let mut extra_bvs: Vec<serde_json::Value> = Vec::new();
    let base_bv_count = bv_meta.len();

    if let Some(accessors) = json_val.get_mut("accessors").and_then(|v| v.as_array_mut()) {
        for (acc_idx, acc) in accessors.iter_mut().enumerate() {
            if !quantized_attr_accessors.contains(&acc_idx) {
                continue;
            }
            let Some(obj) = acc.as_object_mut() else {
                continue;
            };
            let comp_type = obj.get("componentType").and_then(|v| v.as_u64()).unwrap_or(5126);
            if comp_type == 5126 {
                continue; // already F32
            }
            let Some(bv_idx) = obj.get("bufferView").and_then(|v| v.as_u64()).map(|v| v as usize) else {
                continue;
            };
            if bv_idx >= bv_meta.len() {
                continue;
            }
            let acc_off = obj.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let count = obj.get("count").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let normalized = obj.get("normalized").and_then(|v| v.as_bool()).unwrap_or(false);
            let num_comps: usize = match obj.get("type").and_then(|v| v.as_str()).unwrap_or("") {
                "SCALAR" => 1,
                "VEC2" => 2,
                "VEC3" => 3,
                "VEC4" => 4,
                _ => continue,
            };
            let comp_bytes: usize = match comp_type {
                5120 | 5121 => 1,
                5122 | 5123 => 2,
                _ => continue,
            };
            let (bv_off, bv_len, bv_stride) = bv_meta[bv_idx];
            let stride = bv_stride.unwrap_or(num_comps * comp_bytes);
            let mut promoted_f32: Vec<f32> = Vec::with_capacity(count * num_comps);
            let mut mins = vec![f32::INFINITY; num_comps];
            let mut maxs = vec![f32::NEG_INFINITY; num_comps];

            for i in 0..count {
                let elem_base = bv_off + acc_off + i * stride;
                for c in 0..num_comps {
                    let pos = elem_base + c * comp_bytes;
                    let val = if pos + comp_bytes <= bv_off + bv_len && pos + comp_bytes <= new_bin.len() {
                        match comp_type {
                            5120 => {
                                let v = new_bin[pos] as i8 as f32;
                                if normalized { (v / 127.0).max(-1.0) } else { v }
                            }
                            5121 => {
                                let v = new_bin[pos] as f32;
                                if normalized { v / 255.0 } else { v }
                            }
                            5122 => {
                                let v = i16::from_le_bytes([new_bin[pos], new_bin[pos + 1]]) as f32;
                                if normalized { (v / 32767.0).max(-1.0) } else { v }
                            }
                            5123 => {
                                let v = u16::from_le_bytes([new_bin[pos], new_bin[pos + 1]]) as f32;
                                if normalized { v / 65535.0 } else { v }
                            }
                            _ => 0.0,
                        }
                    } else {
                        0.0
                    };
                    if val < mins[c] {
                        mins[c] = val;
                    }
                    if val > maxs[c] {
                        maxs[c] = val;
                    }
                    promoted_f32.push(val);
                }
            }

            while new_bin.len() % 4 != 0 {
                new_bin.push(0);
            }
            let new_off = new_bin.len();
            let raw_bytes: &[u8] = bytemuck::cast_slice(&promoted_f32);
            new_bin.extend_from_slice(raw_bytes);
            let new_bv_idx = base_bv_count + extra_bvs.len();
            extra_bvs.push(serde_json::json!({
                "buffer": 0,
                "byteOffset": new_off,
                "byteLength": raw_bytes.len(),
                "target": 34962
            }));

            obj.insert("bufferView".into(), serde_json::json!(new_bv_idx));
            obj.insert("byteOffset".into(), serde_json::json!(0));
            obj.insert("componentType".into(), serde_json::json!(5126));
            obj.remove("normalized");
            if count > 0 {
                obj.insert("min".into(), serde_json::json!(mins));
                obj.insert("max".into(), serde_json::json!(maxs));
            }
        }
    }

    if !extra_bvs.is_empty() {
        if let Some(bvs) = json_val.get_mut("bufferViews").and_then(|v| v.as_array_mut()) {
            bvs.extend(extra_bvs);
        }
    }

    // 3. Finalize single uncompressed BIN buffer & strip decoded extensions
    while new_bin.len() % 4 != 0 {
        new_bin.push(0);
    }
    json_val["buffers"] = serde_json::json!([{ "byteLength": new_bin.len() }]);

    for key in ["extensionsUsed", "extensionsRequired"] {
        if let Some(arr) = json_val.get_mut(key).and_then(|v| v.as_array_mut()) {
            arr.retain(|e| {
                let s = e.as_str().unwrap_or("");
                s != "EXT_meshopt_compression" && s != "KHR_mesh_quantization"
            });
            if arr.is_empty() {
                if let Some(root) = json_val.as_object_mut() {
                    root.remove(key);
                }
            }
        }
    }

    let mut new_json = serde_json::to_vec(&json_val).map_err(|e| format!("json encode: {e}"))?;
    while new_json.len() % 4 != 0 {
        new_json.push(b' ');
    }

    let total_len = 12 + 8 + new_json.len() + 8 + new_bin.len();
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total_len as u32).to_le_bytes());
    out.extend_from_slice(&(new_json.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&new_json);
    out.extend_from_slice(&(new_bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    out.extend_from_slice(&new_bin);
    Ok(out)
}
