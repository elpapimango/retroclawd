// Pixel-art scaler after libretro `pixel-art-scaling/SmuberStep`: like smootheststep, with the degree-13 "smuberstep" polynomial
// 924x^13 - 6006x^12 + 16380x^11 - 24024x^10 + 20020x^9 - 9009x^8 + 1716x^7 for the blend, the sharpest of the family.
// No scanlines or mask, so both intensities are unused.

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

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let p = mesh.uv * params.texture_size + vec2<f32>(0.5);
    let i = floor(p);
    let f = p - i;
    let f2 = f * f;
    let f4 = f2 * f2;
    let f7 = f4 * f2 * f;
    // 1716 f^7 - 9009 f^8 + 20020 f^9 - 24024 f^10 + 16380 f^11 - 6006 f^12 + 924 f^13, nested
    let poly = f7 * (vec2<f32>(1716.0) + f * (vec2<f32>(-9009.0) + f * (vec2<f32>(20020.0) + f * (vec2<f32>(-24024.0)
        + f * (vec2<f32>(16380.0) + f * (vec2<f32>(-6006.0) + f * 924.0))))));
    return vec4<f32>(lin((i + poly - vec2<f32>(0.5)) / params.texture_size), 1.0);
}
