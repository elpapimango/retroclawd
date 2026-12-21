// Pixel-art scaler after Scale2xPlus (libretro edge-smoothing/scalenx/scale2xplus, GPL): Scale2x's corner rules, but the four
// corners are bilinearly blended across the texel instead of being hard 2x2 blocks, so it is smooth at any output size. Computed per output pixel from the source texel under it, so it works at any output size. No scanlines or mask, so both intensities are unused.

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
    let fp = fract(uv * params.texture_size);
    let b = tap(uv, vec2<f32>(0.0, -1.0));
    let d = tap(uv, vec2<f32>(-1.0, 0.0));
    let e = tap(uv, vec2<f32>(0.0, 0.0));
    let f = tap(uv, vec2<f32>(1.0, 0.0));
    let h = tap(uv, vec2<f32>(0.0, 1.0));
    let ok = any(b != h) && any(d != f);
    let e0 = select(e, d, all(d == b) && ok);
    let e1 = select(e, f, all(b == f) && ok);
    let e2 = select(e, d, all(d == h) && ok);
    let e3 = select(e, f, all(h == f) && ok);
    let out = (e3 * fp.x + e2 * (1.0 - fp.x)) * fp.y + (e1 * fp.x + e0 * (1.0 - fp.x)) * (1.0 - fp.y);
    return vec4<f32>(out, 1.0);
}
