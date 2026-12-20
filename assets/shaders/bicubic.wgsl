// Bicubic (Mitchell-Netravali, B = C = 0.33, the libretro `interpolation/bicubic` defaults) reconstruction of the picture with 16
// taps. A smooth scaler without the blur of plain bilinear. A fresh WGSL port; no scanlines or mask, so both intensities are
// unused.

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

const B: f32 = 0.33;
const C: f32 = 0.33;

fn weight(x: f32) -> f32 {
    let ax = abs(x);
    if ax < 1.0 {
        return (x * x * ((12.0 - 9.0 * B - 6.0 * C) * ax + (-18.0 + 12.0 * B + 6.0 * C)) + (6.0 - 2.0 * B)) / 6.0;
    }
    if ax < 2.0 {
        return (x * x * ((-B - 6.0 * C) * ax + (6.0 * B + 30.0 * C))
            + (-12.0 * B - 48.0 * C) * ax + (8.0 * B + 24.0 * C)) / 6.0;
    }
    return 0.0;
}

fn weight4(x: f32) -> vec4<f32> {
    return vec4<f32>(weight(x - 2.0), weight(x - 1.0), weight(x), weight(x + 1.0));
}

fn pixel(x: f32, y: f32) -> vec3<f32> {
    return textureSampleLevel(input_texture, input_sampler, vec2<f32>(x, y), 0.0).rgb;
}

fn line_run(y: f32, xpos: vec4<f32>, taps: vec4<f32>) -> vec3<f32> {
    return pixel(xpos.x, y) * taps.x + pixel(xpos.y, y) * taps.y + pixel(xpos.z, y) * taps.z + pixel(xpos.w, y) * taps.w;
}

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let step_xy = vec2<f32>(1.0) / params.texture_size;
    let pos = mesh.uv + step_xy * 0.5;
    let f = fract(pos / step_xy);
    var linetaps = weight4(1.0 - f.x);
    var columntaps = weight4(1.0 - f.y);
    // the taps add up to exactly 1, or a faint distortion shows
    linetaps = linetaps / dot(linetaps, vec4<f32>(1.0));
    columntaps = columntaps / dot(columntaps, vec4<f32>(1.0));
    let start = (vec2<f32>(-1.5) - f) * step_xy + pos;
    let xpos = vec4<f32>(start.x, start.x + step_xy.x, start.x + step_xy.x * 2.0, start.x + step_xy.x * 3.0);
    let color = line_run(start.y, xpos, linetaps) * columntaps.x
        + line_run(start.y + step_xy.y, xpos, linetaps) * columntaps.y
        + line_run(start.y + step_xy.y * 2.0, xpos, linetaps) * columntaps.z
        + line_run(start.y + step_xy.y * 3.0, xpos, linetaps) * columntaps.w;
    return vec4<f32>(color, 1.0);
}
