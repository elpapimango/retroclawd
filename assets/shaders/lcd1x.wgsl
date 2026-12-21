// Single-pass LCD grid after lcd1x (libretro handheld/lcd1x, a tweak by jdgleaver of Gigaherz's public-domain lcd3x; GPL v2 or later):
// a sine wave of one period per source pixel in each direction, offset by a quarter pixel so the dark lines fall between pixels, and
// no colour separation. Upstream defaults (brighten scanlines 16, brighten LCD 4). shader_intensity (0..1) scales the dark columns;
// scanline_intensity (0..1) the dark rows.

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

const PI: f32 = 3.141592654;
const BRIGHTEN_SCANLINES: f32 = 16.0;
const BRIGHTEN_LCD: f32 = 4.0;

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let size = params.texture_size;
    let colour = nearest((floor(mesh.uv * size) + vec2<f32>(0.5)) / size);
    let angle = 2.0 * PI * (mesh.uv * params.original_size - vec2<f32>(0.25));
    let rows = mix(BRIGHTEN_SCANLINES + 1.0, BRIGHTEN_SCANLINES, clamp(params.scanline_intensity, 0.0, 1.0));
    let cols = mix(BRIGHTEN_LCD + 1.0, BRIGHTEN_LCD, clamp(params.shader_intensity, 0.0, 1.0));
    let yfactor = (rows + sin(angle.y)) / (BRIGHTEN_SCANLINES + 1.0);
    let xfactor = (cols + sin(angle.x)) / (BRIGHTEN_LCD + 1.0);
    return vec4<f32>(yfactor * xfactor * colour, 1.0);
}
