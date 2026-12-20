// Pixel-art scaler after the libretro `pixel-art-scaling/pixellate`: each output pixel is the area-weighted average of the (up
// to four) source pixels its footprint covers, so edges between source pixels are anti-aliased at the output resolution and
// the interiors stay perfectly sharp, at any scale factor. Blending in linear light (gamma 2.2, upstream's default). A fresh
// WGSL port; no scanlines or mask, so both intensities are unused.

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

const GAMMA: f32 = 2.2;

fn texel(p: vec2<f32>, texel_size: vec2<f32>) -> vec3<f32> {
    let c = (floor(p / texel_size) + vec2<f32>(0.5)) * texel_size;
    return pow(textureSampleLevel(input_texture, input_sampler, c, 0.0).rgb, vec3<f32>(GAMMA));
}

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let texel_size = vec2<f32>(1.0) / params.texture_size;
    // half the size of one output pixel, in texture coordinates (a hair under, so a footprint never reaches a third texel)
    let range = (vec2<f32>(1.0) / params.output_size) * 0.5 * 0.999;
    let uv = mesh.uv;
    let left = uv.x - range.x;
    let top = uv.y + range.y;
    let right = uv.x + range.x;
    let bottom = uv.y - range.y;

    let top_left = texel(vec2<f32>(left, top), texel_size);
    let bottom_right = texel(vec2<f32>(right, bottom), texel_size);
    let bottom_left = texel(vec2<f32>(left, bottom), texel_size);
    let top_right = texel(vec2<f32>(right, top), texel_size);

    let border = clamp(round(uv / texel_size) * texel_size, vec2<f32>(left, bottom), vec2<f32>(right, top));
    let total_area = 4.0 * range.x * range.y;
    var average = ((border.x - left) * (top - border.y) / total_area) * top_left;
    average += ((right - border.x) * (border.y - bottom) / total_area) * bottom_right;
    average += ((border.x - left) * (border.y - bottom) / total_area) * bottom_left;
    average += ((right - border.x) * (top - border.y) / total_area) * top_right;
    return vec4<f32>(pow(average, vec3<f32>(1.0 / GAMMA)), 1.0);
}
