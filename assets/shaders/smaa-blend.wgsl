// SMAA, pass 3 of 3 (neighbourhood blending), after the libretro `anti-aliasing/smaa` preset (SMAA by Jimenez et al., MIT licence,
// the libretro passes Unlicense): mixes every pixel of the emulated picture (`original`, point sampled) with its neighbour on the
// side the weights of pass 2 (`input`, filtered linearly) call for. Drawn on screen. Part of the `smaa` preset.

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
@group(#{MATERIAL_BIND_GROUP}) @binding(3) var original_texture: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(4) var original_sampler: sampler;

fn weight_at(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(input_texture, input_sampler, uv, 0.0);
}

fn colour(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(original_texture, original_sampler, uv, 0.0);
}

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let texcoord = mesh.uv;
    let m = vec2<f32>(1.0) / params.texture_size;
    let offset = vec4<f32>(1.0, 0.0, 0.0, 1.0) * m.xyxy + texcoord.xyxy;
    var a: vec4<f32>;
    a.x = weight_at(offset.xy).a;
    a.y = weight_at(offset.zw).g;
    let here = weight_at(texcoord);
    a.w = here.x;
    a.z = here.z;
    if dot(a, vec4<f32>(1.0)) < 1e-5 {
        return vec4<f32>(colour(texcoord).rgb, 1.0);
    }
    let h = max(a.x, a.z) > max(a.y, a.w);
    var blending_offset = vec4<f32>(0.0, a.y, 0.0, a.w);
    var blending_weight = a.yw;
    if h {
        blending_offset = vec4<f32>(a.x, 0.0, a.z, 0.0);
        blending_weight = a.xz;
    }
    blending_weight = blending_weight / dot(blending_weight, vec2<f32>(1.0));
    let blending_coord = blending_offset * vec4<f32>(m, -m) + texcoord.xyxy;
    let color = blending_weight.x * colour(blending_coord.xy) + blending_weight.y * colour(blending_coord.zw);
    return vec4<f32>(color.rgb, 1.0);
}
