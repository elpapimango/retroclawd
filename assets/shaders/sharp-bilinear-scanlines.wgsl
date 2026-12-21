// Pixel-art scaler with scanlines after rsn8887's sharp-bilinear-scanlines (libretro, public domain, based on TheMaister): an
// integer prescale so texel interiors stay sharp and only the edges are blended, then a sine scanline pattern with one period per
// source line. Upstream defaults (base brightness 0.60, horizontal modulation 0, vertical modulation 0.75).
// scanline_intensity (0..1) blends from no scanlines to those defaults.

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

// The input is sampled without filtering, so the bilinear filter the upstream shader gets from the GPU is done by hand.
fn lin(uv: vec2<f32>) -> vec3<f32> {
    let size = params.texture_size;
    let p = uv * size - vec2<f32>(0.5);
    let i = floor(p);
    let f = fract(p);
    let t = 1.0 / size;
    let a = nearest((i + vec2<f32>(0.5, 0.5)) * t);
    let b = nearest((i + vec2<f32>(1.5, 0.5)) * t);
    let c = nearest((i + vec2<f32>(0.5, 1.5)) * t);
    let d = nearest((i + vec2<f32>(1.5, 1.5)) * t);
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

const PI: f32 = 3.141592654;
const BASE_BRIGHTNESS: f32 = 0.60;
const HORIZONTAL_MODULATION: f32 = 0.0;
const VERTICAL_MODULATION: f32 = 0.75;

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let size = params.texture_size;
    let scale = max(floor(params.output_size / size), vec2<f32>(1.0));
    let texel = mesh.uv * size;
    let floored = floor(texel);
    let s = fract(texel);
    let region_range = vec2<f32>(0.5) - vec2<f32>(0.5) / scale;
    let centre_dist = s - vec2<f32>(0.5);
    let f = (centre_dist - clamp(centre_dist, -region_range, region_range)) * scale + vec2<f32>(0.5);
    let res = lin((floored + f) / size);

    let k = clamp(params.scanline_intensity, 0.0, 1.0);
    let omega = 2.0 * PI * size;
    let wave = sin(mesh.uv * omega);
    let modulation = HORIZONTAL_MODULATION * wave.x + VERTICAL_MODULATION * wave.y;
    let brightness = mix(1.0, BASE_BRIGHTNESS + modulation, k);
    return vec4<f32>(res * brightness, 1.0);
}
