// Single-pass dot-matrix after Themaister's `dot` (libretro handheld/dot, public domain): every source pixel is a round dot
// whose brightness falls off as exp(-gamma * distance) from its centre, a little wider when bright, blended with its eight
// neighbours' dots. Upstream defaults (gamma 2.4, shine 0.05, blend 0.65, soft 0). shader_intensity (0..1) blends from the plain
// picture to the dots.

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

const GAMMA: f32 = 2.4;
const SHINE: f32 = 0.05;
const BLEND: f32 = 0.65;

fn color_bloom(color: vec3<f32>) -> f32 {
    let bright = dot(color, vec3<f32>(0.30, 0.59, 0.11));
    return mix(1.0 + SHINE, 1.0 - SHINE, bright);
}

fn lookup(pixel_no: vec2<f32>, offset: vec2<f32>, color: vec3<f32>) -> vec3<f32> {
    let delta = distance(fract(pixel_no), offset + vec2<f32>(0.5));
    return color * exp(-GAMMA * delta * color_bloom(color));
}

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let pixel_no = mesh.uv * params.original_size;
    let colour = nearest(mesh.uv);
    let mid = lookup(pixel_no, vec2<f32>(0.0), colour);
    var sum = vec3<f32>(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            // soft = 0: every neighbour's dot is lit by this pixel's colour, as upstream
            sum += lookup(pixel_no, vec2<f32>(f32(x), f32(y)), colour);
        }
    }
    let dotted = mix(1.2 * mid, sum, BLEND);
    return vec4<f32>(mix(colour, dotted, clamp(params.shader_intensity, 0.0, 1.0)), 1.0);
}
