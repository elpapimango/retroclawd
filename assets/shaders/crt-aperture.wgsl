// Single-pass aperture-grille CRT after the libretro crt-aperture shader (GPL): the picture is reconstructed twice with a horizontal
// Lanczos filter (soft and sharp) and the two are combined by their geometric mean, each source line gets a smoothstep beam whose
// width follows the brightness, a gaussian of the neighbourhood adds halation and diffusion glow, and a two-colour (magenta /
// green) grille darkens the columns. A fresh WGSL port with the upstream defaults (sharpness 1 and 3, glow 0.5 x 0.5, halation 0.1,
// diffusion 0.05, mask strength 0.3, beam 0.5..1.5 shape 2.5, gamma 2.4 in and out, brightness 1.5, half-line offset for even
// integer scales). The 3-colour mask is left out.
//
// shader_intensity (0..1) scales the mask and the glow; scanline_intensity (0..1) the scanline darkening.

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
const SHARPNESS_IMAGE: f32 = 1.0;
const SHARPNESS_EDGES: f32 = 3.0;
const GLOW_WIDTH: f32 = 0.5;
const GLOW_HEIGHT: f32 = 0.5;
const GLOW_HALATION: f32 = 0.1;
const GLOW_DIFFUSION: f32 = 0.05;
const MASK_COLORS: f32 = 2.0;
const MASK_STRENGTH: f32 = 0.3;
const SCANLINE_SIZE_MIN: f32 = 0.5;
const SCANLINE_SIZE_MAX: f32 = 1.5;
const SCANLINE_SHAPE: f32 = 2.5;
const GAMMA_INPUT: f32 = 2.4;
const GAMMA_OUTPUT: f32 = 2.4;
const BRIGHTNESS: f32 = 1.5;

fn fetch(co: vec2<f32>) -> vec3<f32> {
    return pow(textureSampleLevel(input_texture, input_sampler, co, 0.0).rgb, vec3<f32>(GAMMA_INPUT));
}

fn blur(m0: vec3<f32>, m1: vec3<f32>, m2: vec3<f32>, dist: f32, rad: f32) -> vec3<f32> {
    let x = vec3<f32>(dist - 1.0, dist, dist + 1.0) / rad;
    let w = exp2(-x * x);
    return (m0 * w.x + m1 * w.y + m2 * w.z) / (w.x + w.y + w.z);
}

fn glow_row(tex_co: vec2<f32>, dx: vec2<f32>, dist_x: f32) -> vec3<f32> {
    return blur(fetch(tex_co - dx), fetch(tex_co), fetch(tex_co + dx), dist_x, GLOW_WIDTH);
}

fn filter_gaussian(co: vec2<f32>, tex_size: vec2<f32>) -> vec3<f32> {
    let dx = vec2<f32>(1.0 / tex_size.x, 0.0);
    let dy = vec2<f32>(0.0, 1.0 / tex_size.y);
    let pix_co = co * tex_size;
    let tex_co = (floor(pix_co) + vec2<f32>(0.5)) / tex_size;
    let dist = (fract(pix_co) - vec2<f32>(0.5)) * -1.0;
    return blur(
        glow_row(tex_co - dy, dx, dist.x),
        glow_row(tex_co, dx, dist.x),
        glow_row(tex_co + dy, dx, dist.x),
        dist.y,
        GLOW_HEIGHT,
    );
}

fn filter_lanczos(co: vec2<f32>, size_in: vec2<f32>, sharp: f32) -> vec3<f32> {
    let tex_size = vec2<f32>(size_in.x * sharp, size_in.y);
    let dx = vec2<f32>(1.0 / tex_size.x, 0.0);
    let pix_co = co * tex_size - vec2<f32>(0.5, 0.0);
    let tex_co = (floor(pix_co) + vec2<f32>(0.5, 0.001)) / tex_size;
    let dist = fract(pix_co);
    var coef = PI * vec4<f32>(dist.x + 1.0, dist.x, dist.x - 1.0, dist.x - 2.0);
    coef = max(abs(coef), vec4<f32>(1e-5));
    coef = 2.0 * sin(coef) * sin(coef * 0.5) / (coef * coef);
    coef = coef / dot(coef, vec4<f32>(1.0));
    return fetch(tex_co) * (coef.x + coef.y) + fetch(tex_co + dx) * (coef.z + coef.w);
}

fn scanline_weight(x: f32, col: vec3<f32>) -> vec3<f32> {
    let beam = mix(
        vec3<f32>(SCANLINE_SIZE_MIN),
        vec3<f32>(SCANLINE_SIZE_MAX),
        pow(col, vec3<f32>(1.0 / SCANLINE_SHAPE)),
    );
    let x_mul = 2.0 / beam;
    let x_offset = x_mul * 0.5;
    let t = clamp(1.0 - abs(x * x_mul - x_offset), vec3<f32>(0.0), vec3<f32>(1.0));
    return t * t * (vec3<f32>(3.0) - 2.0 * t) * x_offset;
}

fn mask_weight(uv_x: f32) -> vec3<f32> {
    let i = floor(uv_x * params.output_size.x) % MASK_COLORS;
    if i < 0.5 {
        return vec3<f32>(1.0, 0.0, 1.0);
    }
    return vec3<f32>(0.0, 1.0, 0.0);
}

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let size = params.texture_size;
    let shader_strength = clamp(params.shader_intensity, 0.0, 1.0);

    // an even integer scale puts a source line's centre between two output lines: half a line of offset keeps them symmetric
    let scale = floor(params.output_size.y / size.y);
    var offset = 0.5 / scale;
    if scale % 2.0 >= 1.0 {
        offset = 0.0;
    }
    let co = (mesh.uv * size - vec2<f32>(0.0, offset)) / size;

    var col_glow = filter_gaussian(co, size);
    let col_soft = filter_lanczos(co, size, SHARPNESS_IMAGE);
    let col_sharp = filter_lanczos(co, size, SHARPNESS_EDGES);
    var col = sqrt(col_sharp * col_soft);
    let weight = mix(vec3<f32>(1.0), scanline_weight(fract(co.y * size.y), col_soft), clamp(params.scanline_intensity, 0.0, 1.0));
    col = col * weight;
    col_glow = saturate(col_glow - col);
    col = col + col_glow * col_glow * GLOW_HALATION * shader_strength;
    col = mix(col, col * mask_weight(mesh.uv.x) * MASK_COLORS, MASK_STRENGTH * shader_strength);
    col = col + col_glow * GLOW_DIFFUSION * shader_strength;
    col = pow(col * BRIGHTNESS, vec3<f32>(1.0 / GAMMA_OUTPUT));
    return vec4<f32>(col, 1.0);
}
