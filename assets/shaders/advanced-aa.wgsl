// Edge-directed anti-aliasing after guest(r)'s AdvancedAA (libretro `anti-aliasing/advanced-aa`, GPL v2 or later): nine taps half a
// source pixel apart, the horizontal/vertical and the two diagonal pairs weighted by how different their ends are, and the
// two results blended by which is closer to the centre. The reads are bilinear (done by hand here). Upstream's default input
// resolution (the source size). No scanlines or mask, so both intensities are unused.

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

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let ps = vec2<f32>(1.0) / params.texture_size;
    let dx = ps.x * 0.5;
    let dy = ps.y * 0.5;
    let uv = mesh.uv;
    let c00 = lin(uv + vec2<f32>(-dx, -dy));
    let c10 = lin(uv + vec2<f32>(0.0, -dy));
    let c20 = lin(uv + vec2<f32>(dx, -dy));
    let c01 = lin(uv + vec2<f32>(-dx, 0.0));
    let c11 = lin(uv);
    let c21 = lin(uv + vec2<f32>(dx, 0.0));
    let c02 = lin(uv + vec2<f32>(-dx, dy));
    let c12 = lin(uv + vec2<f32>(0.0, dy));
    let c22 = lin(uv + vec2<f32>(dx, dy));
    let one = vec3<f32>(1.0);
    let d1 = dot(abs(c00 - c22), one) + 0.0001;
    let d2 = dot(abs(c20 - c02), one) + 0.0001;
    let hl = dot(abs(c01 - c21), one) + 0.0001;
    let vl = dot(abs(c10 - c12), one) + 0.0001;
    let k1 = 0.5 * (hl + vl);
    let k2 = 0.5 * (d1 + d2);
    let t1 = (hl * (c10 + c12) + vl * (c01 + c21) + k1 * c11) / (2.5 * (hl + vl));
    let t2 = (d1 * (c20 + c02) + d2 * (c00 + c22) + k2 * c11) / (2.5 * (d1 + d2));
    let e1 = dot(abs(t1 - c11), one) + 0.0001;
    let e2 = dot(abs(t2 - c11), one) + 0.0001;
    return vec4<f32>((e1 * t2 + e2 * t1) / (e1 + e2), 1.0);
}
