// Single-pass phosphor-spot CRT after caligari's CRT shader (libretro crt-caligari, ported there by Hyllian; GPL v2 or later):
// every source pixel is a soft round spot whose weight falls off as (1 - (d / spot)^2)^2 from its centre, blended with the nearest
// neighbour horizontally and vertically, in a 2.4 gamma space. A fresh WGSL port with the upstream defaults (spot 0.9 x 0.65,
// colour boost 1.45, gamma 2.4 in / 2.2 out). The spot is what makes the scanlines, so there is no mask.
//
// scanline_intensity (0..1) blends the spot height from a full pixel (no gaps) to the upstream 0.65; shader_intensity (0..1)
// blends the colour boost from none to 1.45.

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

const SPOT_WIDTH: f32 = 0.9;
const SPOT_HEIGHT: f32 = 0.65;
const COLOR_BOOST: f32 = 1.45;
const INPUT_GAMMA: f32 = 2.4;
const OUTPUT_GAMMA: f32 = 2.2;

fn fetch(co: vec2<f32>) -> vec3<f32> {
    return pow(textureSampleLevel(input_texture, input_sampler, co, 0.0).rgb, vec3<f32>(INPUT_GAMMA));
}

fn weight(w_in: f32) -> f32 {
    let w = min(w_in, 1.0);
    let v = 1.0 - w * w;
    return v * v;
}

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let size = params.texture_size;
    let onex = vec2<f32>(1.0 / size.x, 0.0);
    let oney = vec2<f32>(0.0, 1.0 / size.y);
    let spot_height = mix(1.0, SPOT_HEIGHT, clamp(params.scanline_intensity, 0.0, 1.0));
    let boost = mix(1.0, COLOR_BOOST, clamp(params.shader_intensity, 0.0, 1.0));

    let coords = mesh.uv * size;
    let pixel_center = floor(coords) + vec2<f32>(0.5);
    let texture_coords = pixel_center / size;
    var color = fetch(texture_coords);

    // horizontal: this pixel and the closer neighbour
    var dx = coords.x - pixel_center.x;
    let h_weight_00 = weight(dx / SPOT_WIDTH);
    color = color * h_weight_00;
    var coords01 = -onex;
    dx = 1.0 + dx;
    if dx - 1.0 > 0.0 {
        coords01 = onex;
        dx = 2.0 - dx;
    }
    let h_weight_01 = weight(dx / SPOT_WIDTH);
    color = color + fetch(texture_coords + coords01) * h_weight_01;

    // vertical: the same, for this pixel's row and the closer row
    var dy = coords.y - pixel_center.y;
    let v_weight_00 = weight(dy / spot_height);
    color = color * v_weight_00;
    var coords10 = -oney;
    dy = 1.0 + dy;
    if dy - 1.0 > 0.0 {
        coords10 = oney;
        dy = 2.0 - dy;
    }
    let v_weight_10 = weight(dy / spot_height);
    color = color + fetch(texture_coords + coords10) * (v_weight_10 * h_weight_00);
    color = color + fetch(texture_coords + coords01 + coords10) * (v_weight_10 * h_weight_01);

    color = color * boost;
    return vec4<f32>(clamp(pow(color, vec3<f32>(1.0 / OUTPUT_GAMMA)), vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
