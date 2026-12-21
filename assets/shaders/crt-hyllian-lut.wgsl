// crt-hyllian, Copyright (C) 2011-2024 Hyllian. Permission is hereby granted, free of charge, to any person obtaining a copy of
// this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without
// limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, subject
// to the above copyright notice and this permission notice being included in all copies or substantial portions of the Software.
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES
// OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE
// LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
// IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
//
// crt-hyllian, pass 1 of 3 (colour): maps the picture through a 32x32x32 colour lookup table (`aux`, a Sony Wega 29FA310 profile
// without gamma, read raw) and then raises it to the input gamma 2.4, so the passes after it work in linear light. After
// libretro `crt/shaders/hyllian/support/multiLUT-linear-fast.slang` with its default (first table). Part of the `crt-hyllian` preset.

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
@group(#{MATERIAL_BIND_GROUP}) @binding(5) var lut_texture: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(6) var lut_sampler: sampler;

const LUT_SIZE: f32 = 32.0;
const INPUT_GAMMA: f32 = 2.4;

fn lut(p: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(lut_texture, lut_sampler, p, 0.0).rgb;
}

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let img = textureSampleLevel(input_texture, input_sampler, mesh.uv, 0.0).rgb;
    let red = (img.r * (LUT_SIZE - 1.0) + 0.4999) / (LUT_SIZE * LUT_SIZE);
    let green = (img.g * (LUT_SIZE - 1.0) + 0.4999) / LUT_SIZE;
    let blue1 = floor(img.b * (LUT_SIZE - 1.0)) / LUT_SIZE + red;
    let blue2 = ceil(img.b * (LUT_SIZE - 1.0)) / LUT_SIZE + red;
    let mixer = clamp(max((img.b - blue1) / (blue2 - blue1), 0.0), 0.0, 32.0);
    let color1 = lut(vec2<f32>(blue1, green));
    let color2 = lut(vec2<f32>(blue2, green));
    // (a.z < 1) ? mix : a  keeps an undefined value from creeping in at the end of the table
    var color = color1;
    if color1.z < 1.0 {
        color = mix(color1, color2, mixer);
    }
    return vec4<f32>(pow(max(color, vec3<f32>(0.0)), vec3<f32>(INPUT_GAMMA)), 1.0);
}
