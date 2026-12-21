// Edge-directed anti-aliasing after libretro `anti-aliasing/aa-shader-4.0` (single pass, internal resolution 1): the picture is
// treated as four times its size, every output sample is a weighted blend of the diagonal neighbour pairs, weighted by which
// diagonal is smoother, and the four corners are bilinearly mixed. Rounds jagged diagonals without blurring flat areas. The
// bilinear reads of upstream are done by hand. No scanlines or mask, so both intensities are unused.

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

fn nearest(uv: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(input_texture, input_sampler, uv, 0.0).rgb;
}

// The input is sampled without filtering, so the bilinear filter the upstream shader gets from the GPU is done by hand.
fn lin(uv: vec2<f32>) -> vec3<f32> {
    let size = params.texture_size;
    let p = uv * size - vec2<f32>(0.5);
    let i = floor(p);
    let f = fract(p);
    let t = 1.0 / size;
    let a = nearest((i + vec2<f32>(0.5, 0.5)) * t);
    let b = nearest((i + vec2<f32>(1.5, 0.5)) * t);
    let c = nearest((i + vec2<f32>(0.5, 1.5)) * t);
    let d = nearest((i + vec2<f32>(1.5, 1.5)) * t);
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

fn smooth_diag(coord: vec2<f32>, inv: vec2<f32>) -> vec3<f32> {
    let s00 = lin(coord + vec2<f32>(-inv.x, -inv.y));
    let s20 = lin(coord + vec2<f32>(inv.x, -inv.y));
    let s22 = lin(coord + vec2<f32>(inv.x, inv.y));
    let s02 = lin(coord + vec2<f32>(-inv.x, inv.y));
    let m1 = dot(abs(s00 - s22), vec3<f32>(1.0)) + 0.001;
    let m2 = dot(abs(s02 - s20), vec3<f32>(1.0)) + 0.001;
    return 0.5 * (m2 * (s00 + s22) + m1 * (s02 + s20)) / (m1 + m2);
}

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let size = 4.0 * params.texture_size;
    let inv = vec2<f32>(1.0) / size;
    let pos = mesh.uv * size;
    let fp = fract(pos);
    let dx = vec2<f32>(inv.x, 0.0);
    let dy = vec2<f32>(0.0, inv.y);
    let g1 = inv;
    let g2 = vec2<f32>(-inv.x, inv.y);
    let p = floor(pos) * 1.0001 * inv;

    let c0 = smooth_diag(p - g1, inv);
    let c1 = smooth_diag(p - dy, inv);
    let c2 = smooth_diag(p - g2, inv);
    let c3 = smooth_diag(p - dx, inv);
    let c4 = smooth_diag(p, inv);
    let c5 = smooth_diag(p + dx, inv);
    let c6 = smooth_diag(p + g2, inv);
    let c7 = smooth_diag(p + dy, inv);
    let c8 = smooth_diag(p + g1, inv);

    let one = vec3<f32>(1.0);
    var m1 = dot(abs(c0 - c4), one) + 0.001;
    var m2 = dot(abs(c1 - c3), one) + 0.001;
    let ul = (m2 * (c0 + c4) + m1 * (c1 + c3)) / (m1 + m2);
    m1 = dot(abs(c1 - c5), one) + 0.001;
    m2 = dot(abs(c2 - c4), one) + 0.001;
    let ur = (m2 * (c1 + c5) + m1 * (c2 + c4)) / (m1 + m2);
    m1 = dot(abs(c3 - c7), one) + 0.001;
    m2 = dot(abs(c6 - c4), one) + 0.001;
    let dl = (m2 * (c3 + c7) + m1 * (c6 + c4)) / (m1 + m2);
    m1 = dot(abs(c4 - c8), one) + 0.001;
    m2 = dot(abs(c5 - c7), one) + 0.001;
    let dr = (m2 * (c4 + c8) + m1 * (c5 + c7)) / (m1 + m2);

    let c11 = 0.5 * ((dr * fp.x + dl * (1.0 - fp.x)) * fp.y + (ur * fp.x + ul * (1.0 - fp.x)) * (1.0 - fp.y));
    return vec4<f32>(c11, 1.0);
}
