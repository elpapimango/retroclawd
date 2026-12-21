// Pixel-art scaler after Scale3x (libretro edge-smoothing/scalenx/scale3x, GPL): each source pixel becomes a 3x3 block, the edge
// and corner cells taking a neighbour's colour by the Scale3x rules, so diagonals are rounded and the centre is kept. Computed per output pixel from the source texel under it, so it works at any output size. No scanlines or mask, so both intensities are unused.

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

// The texel `o` texels from the one under `uv` (clamped to the picture), read at its centre.
fn tap(uv: vec2<f32>, o: vec2<f32>) -> vec3<f32> {
    let size = params.texture_size;
    let c = clamp(floor(uv * size) + o, vec2<f32>(0.0), size - vec2<f32>(1.0));
    return textureSampleLevel(input_texture, input_sampler, (c + vec2<f32>(0.5)) / size, 0.0).rgb;
}

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let uv = mesh.uv;
    let fp = floor(3.0 * fract(uv * params.texture_size));
    let a = tap(uv, vec2<f32>(-1.0, -1.0));
    let b = tap(uv, vec2<f32>(0.0, -1.0));
    let c = tap(uv, vec2<f32>(1.0, -1.0));
    let d = tap(uv, vec2<f32>(-1.0, 0.0));
    let e = tap(uv, vec2<f32>(0.0, 0.0));
    let f = tap(uv, vec2<f32>(1.0, 0.0));
    let g = tap(uv, vec2<f32>(-1.0, 1.0));
    let h = tap(uv, vec2<f32>(0.0, 1.0));
    let i = tap(uv, vec2<f32>(1.0, 1.0));
    let eq_bd = all(b == d);
    let eq_bf = all(b == f);
    let eq_hd = all(h == d);
    let eq_hf = all(h == f);
    let neq_ea = any(e != a);
    let neq_ec = any(e != c);
    let neq_eg = any(e != g);
    let neq_ei = any(e != i);
    let e0 = select(e, b, eq_bd);
    let e1 = select(e, b, (eq_bd && neq_ec) || (eq_bf && neq_ea));
    let e2 = select(e, b, eq_bf);
    let e3 = select(e, d, (eq_bd && neq_eg) || (eq_hd && neq_ea));
    let e5 = select(e, f, (eq_bf && neq_ei) || (eq_hf && neq_ec));
    let e6 = select(e, h, eq_hd);
    let e7 = select(e, h, (eq_hd && neq_ei) || (eq_hf && neq_eg));
    let e8 = select(e, h, eq_hf);
    var out = e;
    if any(b != h) && any(d != f) {
        if fp.y < 0.5 {
            out = select(select(e0, e1, fp.x < 1.5), e2, fp.x > 1.5);
            out = select(out, e0, fp.x < 0.5);
        } else if fp.y < 1.5 {
            out = select(select(e3, e, fp.x < 1.5), e5, fp.x > 1.5);
            out = select(out, e3, fp.x < 0.5);
        } else {
            out = select(select(e6, e7, fp.x < 1.5), e8, fp.x > 1.5);
            out = select(out, e6, fp.x < 0.5);
        }
    }
    return vec4<f32>(out, 1.0);
}
