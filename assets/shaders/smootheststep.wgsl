// Pixel-art scaler after libretro `pixel-art-scaling/smootheststep`, from Inigo Quilez's "Improved texture interpolation": the
// fractional position inside a texel is remapped by a degree-9 polynomial that is flat at both ends (sharper than Quilez's
// quintic), then read with bilinear filtering, so texel interiors stay sharp and the blend is confined to the edges.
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
    var p = mesh.uv * params.texture_size + vec2<f32>(0.5);
    let i = floor(p);
    var f = p - i;
    f = f * f * f * f * (f * (f * (-20.0 * f + vec2<f32>(70.0)) - vec2<f32>(84.0)) + vec2<f32>(35.0));
    p = (i + f - vec2<f32>(0.5)) / params.texture_size;
    return vec4<f32>(lin(p), 1.0);
}
