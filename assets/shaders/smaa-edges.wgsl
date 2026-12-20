// SMAA, pass 1 of 3 (edge detection), after the libretro `anti-aliasing/smaa` preset (SMAA by Jimenez et al., MIT licence, the
// libretro passes Unlicense): for every pixel, whether there is an edge to its left (red) and above it (green), by the largest
// colour difference to the neighbours (colour edge detection, threshold 0.05, local contrast adaptation factor 2.0).
// Writes 0 where there is no edge. Part of the `smaa` preset.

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

const THRESHOLD: f32 = 0.05;
const LOCAL_CONTRAST_ADAPTATION_FACTOR: f32 = 2.0;

// point-sampled colour of the texel at `uv`
fn colour(uv: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(input_texture, input_sampler, uv, 0.0).rgb;
}

fn max3(v: vec3<f32>) -> f32 {
    return max(max(v.x, v.y), v.z);
}

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let uv = mesh.uv;
    let m = vec2<f32>(1.0) / params.texture_size;
    let c = colour(uv);
    let c_left = colour(uv + vec2<f32>(-m.x, 0.0));
    let c_top = colour(uv + vec2<f32>(0.0, -m.y));
    var delta = vec4<f32>(max3(abs(c - c_left)), max3(abs(c - c_top)), 0.0, 0.0);
    var edges = step(vec2<f32>(THRESHOLD), delta.xy);
    if edges.x + edges.y == 0.0 {
        return vec4<f32>(0.0);
    }
    let c_right = colour(uv + vec2<f32>(m.x, 0.0));
    let c_bottom = colour(uv + vec2<f32>(0.0, m.y));
    delta.z = max3(abs(c - c_right));
    delta.w = max3(abs(c - c_bottom));
    var max_delta = max(delta.xy, delta.zw);
    let c_leftleft = colour(uv + vec2<f32>(-2.0 * m.x, 0.0));
    let c_toptop = colour(uv + vec2<f32>(0.0, -2.0 * m.y));
    delta.z = max3(abs(c_left - c_leftleft));
    delta.w = max3(abs(c_top - c_toptop));
    max_delta = max(max_delta, delta.zw);
    let final_delta = max(max_delta.x, max_delta.y);
    edges = edges * step(vec2<f32>(final_delta), LOCAL_CONTRAST_ADAPTATION_FACTOR * delta.xy);
    return vec4<f32>(edges, 0.0, 0.0);
}
