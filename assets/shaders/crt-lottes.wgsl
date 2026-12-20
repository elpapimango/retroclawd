// Single-pass CRT after Timothy Lottes' public-domain CRTS scalar (libretro crt-lottes-fast, adapted by hunterk): an 8-tap
// gaussian horizontal filter over two source lines, a windowed-cosine scanline between them, an aperture-grille mask, mild
// screen warp with a vignette that blanks the corners, and a tone curve that gives back the brightness the scanlines and the
// mask took. A fresh WGSL port of the GPU path with the upstream defaults (mask type 1, mask intensity 0.5, scanline
// intensity 0.5, sharpness 2.5, curvature 0.02, corner 3, CRT gamma 2.4). The other mask types and the 2-tap mode are left out.
//
// shader_intensity (0..1) scales the curvature and the mask; scanline_intensity (0..1) the scanline thickness (0 fuses them).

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

const MASK_INTENSITY: f32 = 0.5;
const SCANLINE_THINNESS: f32 = 0.5;
const SCAN_BLUR: f32 = 2.5;
const CURVATURE: f32 = 0.02;
const CORNER: f32 = 3.0;
const CRT_GAMMA: f32 = 2.4;

fn from_srgb(c: vec3<f32>) -> vec3<f32> {
    let lo = c * (1.0 / 12.92);
    let hi = pow(abs(c) * (1.0 / 1.055) + vec3<f32>(0.055 / 1.055), vec3<f32>(CRT_GAMMA));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn to_srgb(c: vec3<f32>) -> vec3<f32> {
    let lo = c * 12.92;
    let hi = 1.055 * pow(max(c, vec3<f32>(0.0)), vec3<f32>(0.41666)) - vec3<f32>(0.055);
    return select(hi, lo, c < vec3<f32>(0.0031308));
}

fn fetch(uv: vec2<f32>) -> vec3<f32> {
    return from_srgb(textureSampleLevel(input_texture, input_sampler, uv, 0.0).rgb);
}

// Mask type 1: the aperture grille darkens one channel of every three output columns.
fn crts_mask(pos_x: f32, dark: f32) -> vec3<f32> {
    var m = vec3<f32>(1.0);
    let x = fract(pos_x * (1.0 / 3.0));
    if x < 1.0 / 3.0 {
        m.r = dark;
    } else if x < 2.0 / 3.0 {
        m.g = dark;
    } else {
        m.b = dark;
    }
    return m;
}

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let shader_strength = clamp(params.shader_intensity, 0.0, 1.0);
    let thin = 0.5 + 0.5 * SCANLINE_THINNESS * clamp(params.scanline_intensity, 0.0, 1.0);
    let blur = -SCAN_BLUR;
    let mask = 1.0 - MASK_INTENSITY * shader_strength;
    let input_size = params.texture_size;
    let rcp_input = 1.0 / input_size;
    let output_size = params.output_size;
    let ipos = mesh.uv * output_size;

    // screen warp (pushes the image outside -1..1) and the vignette that hides what is wrong at the edges
    let warp = vec2<f32>(CURVATURE, 0.75 * CURVATURE) * shader_strength;
    var pos = mesh.uv * 2.0 - vec2<f32>(1.0);
    pos = pos * vec2<f32>(1.0 + pos.y * pos.y * warp.x, 1.0 + pos.x * pos.x * warp.y);
    var vin = (1.0 - (1.0 - saturate(pos.x * pos.x)) * (1.0 - saturate(pos.y * pos.y))) * (0.998 + 0.001 * CORNER);
    vin = saturate(-vin * input_size.y + input_size.y);
    pos = pos * (0.5 * input_size) + 0.5 * input_size;

    // the two nearest scanlines, four texels each
    let y0 = floor(pos.y - 0.5) + 0.5;
    let x0 = floor(pos.x - 1.5) + 0.5;
    let off0 = pos.x - x0;
    var sum_a = vec3<f32>(0.0);
    var sum_b = vec3<f32>(0.0);
    var weight_sum = 0.0;
    for (var i = 0; i < 4; i++) {
        let o = f32(i);
        let d = off0 - o;
        let w = exp2(blur * d * d);
        let p = vec2<f32>((x0 + o) * rcp_input.x, y0 * rcp_input.y);
        sum_a += fetch(p) * w;
        sum_b += fetch(p + vec2<f32>(0.0, rcp_input.y)) * w;
        weight_sum += w;
    }

    let off = pos.y - y0;
    let tau = 6.28318530717958;
    let pix_t = vin / weight_sum;
    let scan_a = (cos(min(0.5, off * thin) * tau) * 0.5 + 0.5) * pix_t;
    let scan_b = (cos(min(0.5, -off * thin + thin) * tau) * 0.5 + 0.5) * pix_t;
    var color = sum_a * scan_a + sum_b * scan_b;
    color = color * crts_mask(ipos.x, mask);

    // tone curve: boost the mid level by the reciprocal of what the scanlines and the mask darken
    let tone_mask = 0.5 + mask * 0.5;
    let mid_out = 0.18 / ((1.5 - thin) * (0.5 * tone_mask + 0.5));
    let p_mid_in = 0.18;
    let tone_y = (-p_mid_in + mid_out) / ((1.0 - p_mid_in) * mid_out);
    let tone_z = (-p_mid_in * mid_out + p_mid_in) / (mid_out * -p_mid_in + mid_out);
    var peak = max(1.0 / (256.0 * 65536.0), max(color.r, max(color.g, color.b)));
    let ratio = color / peak;
    peak = peak / (peak * tone_y + tone_z);
    return vec4<f32>(to_srgb(ratio * peak), 1.0);
}
