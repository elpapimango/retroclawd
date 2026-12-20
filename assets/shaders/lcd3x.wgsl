// Single-pass LCD grid after Gigaherz's lcd3x (libretro handheld/lcd3x, public domain): every source pixel is lit as three
// colour stripes (R, G, B) side by side with a dark line between rows, a sine wave of one period per source pixel in both
// directions, so a picture drawn at a whole multiple of three keeps the grid crisp. A fresh WGSL port with the upstream defaults
// (brighten scanlines 16, brighten LCD 4). The picture is read at its texel centres, so the filter of the input does not matter.
//
// shader_intensity (0..1) blends from the plain picture to the full colour stripes; scanline_intensity (0..1) the dark row lines.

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

const PI: f32 = 3.141592654;
const BRIGHTEN_SCANLINES: f32 = 16.0;
const BRIGHTEN_LCD: f32 = 4.0;

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let size = params.texture_size;
    let centre = (floor(mesh.uv * size) + vec2<f32>(0.5)) / size;
    let res = textureSampleLevel(input_texture, input_sampler, centre, 0.0).rgb;

    let omega = vec2<f32>(PI * 2.0) * params.original_size;
    let offsets = vec3<f32>(PI) * vec3<f32>(1.0 / 2.0, 1.0 / 2.0 - 2.0 / 3.0, 1.0 / 2.0 - 4.0 / 3.0);
    let angle = mesh.uv * omega;
    let rows = mix(BRIGHTEN_SCANLINES + 1.0, BRIGHTEN_SCANLINES, clamp(params.scanline_intensity, 0.0, 1.0));
    let yfactor = (rows + sin(angle.y)) / (BRIGHTEN_SCANLINES + 1.0);
    let xfactors = (vec3<f32>(BRIGHTEN_LCD) + sin(vec3<f32>(angle.x) + offsets)) / (BRIGHTEN_LCD + 1.0);
    let lit = yfactor * xfactors * res;
    return vec4<f32>(mix(res, lit, clamp(params.shader_intensity, 0.0, 1.0)), 1.0);
}
