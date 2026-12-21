// Pixel-art scaler after EPX (Eric's Pixel Expansion, libretro edge-smoothing/scalenx/epx): each source pixel becomes a 2x2 block;
// a corner takes a neighbour's colour when the two neighbours beside that corner are equal and differ from the other two. Computed per output pixel from the source texel under it, so it works at any output size. No scanlines or mask, so both intensities are unused.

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
    let p = tap(uv, vec2<f32>(0.0, 0.0));
    let a = tap(uv, vec2<f32>(0.0, 1.0));
    let b = tap(uv, vec2<f32>(1.0, 0.0));
    let d = tap(uv, vec2<f32>(0.0, -1.0));
    let c = tap(uv, vec2<f32>(-1.0, 0.0));
    let one = select(p, c, all(c == d) && any(c != a) && any(c != b));
    let two = select(p, d, all(d == b) && any(d != c) && any(d != a));
    let three = select(p, a, all(a == c) && any(a != b) && any(a != d));
    let four = select(p, b, all(b == a) && any(b != d) && any(b != c));
    let px = fract(uv * params.texture_size);
    var out = four;
    if px.x < 0.5 {
        out = select(three, one, px.y < 0.5);
    } else {
        out = select(four, two, px.y < 0.5);
    }
    return vec4<f32>(out, 1.0);
}
