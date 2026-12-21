// Single-pass LCD after zfast_lcd (libretro handheld/zfast_lcd, Greg Hogan, GPL v2 or later): nearest-neighbour scaling with the
// border of every source pixel darkened by a quartic falloff, so the pixels look like separate LCD cells. Upstream defaults (border
// multiplier 14, no GBA gamma hack). shader_intensity (0..1) blends from the plain picture to the full cell borders.
// The border is measured in source pixels of the emulated picture, as upstream.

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

const BORDERMULT: f32 = 14.0;

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let in_pixels = mesh.uv * params.original_size;
    let centre = floor(in_pixels) + vec2<f32>(0.5);
    let dist = abs(centre - in_pixels);
    let y = max(dist.x, dist.y);
    let y2 = y * y;
    let y4 = y2 * y2;
    let y6 = y4 * y2;
    let line_weight = 1.0 - BORDERMULT * (y4 - 2.7 * y6);
    let weight = mix(1.0, line_weight, clamp(params.shader_intensity, 0.0, 1.0));
    let size = params.texture_size;
    let colour = nearest((floor(mesh.uv * size) + vec2<f32>(0.5)) / size);
    return vec4<f32>(colour * weight, 1.0);
}
