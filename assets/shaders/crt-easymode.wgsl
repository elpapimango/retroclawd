// Single-pass flat CRT in the style of EasyMode's crt-easymode (libretro, GPL): Lanczos-2 horizontal reconstruction with a
// half-circle S-curve on the distance (sharper, more pixelated), a cosine scanline whose width and brightness follow the pixel,
// and an RGB aperture grille. A fresh WGSL port of the progressive path with the upstream defaults baked in (SHARPNESS_H 0.5,
// SHARPNESS_V 1.0, MASK_STRENGTH 0.3, beam 1.5, scanline brightness 0.35..0.65, cutoff 400 lines, gamma 2.0 in / 1.8 out,
// brightness boost 1.2, dilation on). The mask stagger, dot size and mask size parameters are fixed at the aperture-grille
// defaults. shader_intensity (0..1) scales the mask strength; scanline_intensity (0..1) the scanline strength.
// Source lines at or above the cutoff (400, so interlaced and hi-res pictures) get no scanlines, as upstream.

#import bevy_sprite::mesh2d_vertex_output::VertexOutput

struct PassParams {
    shader_intensity: f32,
    scanline_intensity: f32,
    texture_size: vec2<f32>,
    original_size: vec2<f32>,
    output_size: vec2<f32>,
    frame_count: f32,
    pass_index: f32,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<uniform> params: PassParams;
@group(#{MATERIAL_BIND_GROUP}) @binding(1) var input_texture: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(2) var input_sampler: sampler;

const PI: f32 = 3.141592653589;
const SHARPNESS_H: f32 = 0.5;
const SHARPNESS_V: f32 = 1.0;
const MASK_STRENGTH: f32 = 0.3;
const SCANLINE_STRENGTH: f32 = 1.0;
const BEAM_MIN: f32 = 1.5;
const BEAM_MAX: f32 = 1.5;
const BRIGHT_MIN: f32 = 0.35;
const BRIGHT_MAX: f32 = 0.65;
const SCANLINE_CUTOFF: f32 = 400.0;
const GAMMA_INPUT: f32 = 2.0;
const GAMMA_OUTPUT: f32 = 1.8;
const BRIGHT_BOOST: f32 = 1.2;

// DILATION = 1: the colour multiplied by itself.
fn fetch(co: vec2<f32>) -> vec3<f32> {
    let c = textureSampleLevel(input_texture, input_sampler, co, 0.0).rgb;
    return c * c;
}

fn curve_distance(x: f32, sharp: f32) -> f32 {
    let x_step = step(0.5, x);
    let t = x - x_step;
    let curve = 0.5 - sqrt(max(0.25 - t * t, 0.0)) * sign(0.5 - x);
    return mix(x, curve, sharp);
}

fn lanczos_row(co: vec2<f32>, dx: vec2<f32>, coeffs: vec4<f32>) -> vec3<f32> {
    let m1 = fetch(co);
    let m2 = fetch(co + dx);
    let col = fetch(co - dx) * coeffs.x + m1 * coeffs.y + m2 * coeffs.z + fetch(co + 2.0 * dx) * coeffs.w;
    return clamp(col, min(m1, m2), max(m1, m2));
}

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let size = params.texture_size;
    let dx = vec2<f32>(1.0 / size.x, 0.0);
    let dy = vec2<f32>(0.0, 1.0 / size.y);
    let pix_co = mesh.uv * size - vec2<f32>(0.5);
    let tex_co = (floor(pix_co) + vec2<f32>(0.5)) / size;
    let dist = fract(pix_co);

    let curve_x = curve_distance(dist.x, SHARPNESS_H * SHARPNESS_H);
    var coeffs = PI * vec4<f32>(1.0 + curve_x, curve_x, 1.0 - curve_x, 2.0 - curve_x);
    coeffs = max(abs(coeffs), vec4<f32>(1e-5));
    coeffs = 2.0 * sin(coeffs) * sin(coeffs * 0.5) / (coeffs * coeffs);
    coeffs = coeffs / dot(coeffs, vec4<f32>(1.0));

    let row0 = lanczos_row(tex_co, dx, coeffs);
    let row1 = lanczos_row(tex_co + dy, dx, coeffs);
    var col = mix(row0, row1, curve_distance(dist.y, SHARPNESS_V));
    col = pow(col, vec3<f32>(GAMMA_INPUT / 2.0));

    let luma = dot(vec3<f32>(0.2126, 0.7152, 0.0722), col);
    let bright = (max(col.r, max(col.g, col.b)) + luma) * 0.5;
    let scan_bright = clamp(bright, BRIGHT_MIN, BRIGHT_MAX);
    let scan_beam = clamp(bright * BEAM_MAX, BEAM_MIN, BEAM_MAX);
    let strength = SCANLINE_STRENGTH * clamp(params.scanline_intensity, 0.0, 1.0);
    var scan_weight = 1.0 - pow(cos(mesh.uv.y * 2.0 * PI * size.y) * 0.5 + 0.5, scan_beam) * strength;
    if size.y >= SCANLINE_CUTOFF {
        scan_weight = 1.0;
    }

    let mask = 1.0 - MASK_STRENGTH * clamp(params.shader_intensity, 0.0, 1.0);
    let dot_no = u32(floor(mesh.uv.x * params.output_size.x)) % 3u;
    var mask_weight = vec3<f32>(mask, mask, 1.0);
    if dot_no == 0u {
        mask_weight = vec3<f32>(1.0, mask, mask);
    } else if dot_no == 1u {
        mask_weight = vec3<f32>(mask, 1.0, mask);
    }

    let unweighted = col;
    col = mix(col * scan_weight, unweighted, scan_bright);
    col = col * mask_weight;
    col = pow(col, vec3<f32>(1.0 / GAMMA_OUTPUT));
    return vec4<f32>(col * BRIGHT_BOOST, 1.0);
}
