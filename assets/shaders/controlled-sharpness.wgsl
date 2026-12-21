// Pixel-art scaler after libretro `pixel-art-scaling/ControlledSharpness`: the position inside a texel is remapped by a power
// curve whose exponent comes from the sharpness (0.4 here, upstream's default; 0 is plain bilinear, towards 1 is nearest), then
// read with bilinear filtering. No scanlines or mask, so both intensities are unused.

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

const SHARPNESS: f32 = 0.4;

fn curve(x: vec2<f32>, n: f32) -> vec2<f32> {
    let c = 2.0 / (1.0 - SHARPNESS) - 1.0;
    return pow(x, vec2<f32>(c)) / pow(n, c - 1.0);
}

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let p = mesh.uv * params.texture_size + vec2<f32>(0.5);
    let i = floor(p);
    let f = p - i;
    let f0 = curve(f, 0.5);
    let f2 = vec2<f32>(1.0) - curve(vec2<f32>(1.0) - f, 0.5);
    let g = select(f0, f2, f >= vec2<f32>(0.5));
    return vec4<f32>(lin((i + g - vec2<f32>(0.5)) / params.texture_size), 1.0);
}
