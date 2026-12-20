// crt-hyllian, Copyright (C) 2011-2024 Hyllian. Permission is hereby granted, free of charge, to any person obtaining a copy of
// this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without
// limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, subject
// to the above copyright notice and this permission notice being included in all copies or substantial portions of the Software.
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES
// OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE
// LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
// IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
//
// crt-hyllian, pass 3 of 3 (mask): applies the phosphor mask to the beam picture of pass 2 and encodes the output gamma (2.2). The
// mask is the classic aperture grille, magenta and green columns (layout 1 of upstream's 17; layouts 2-6, the other aperture
// grilles, are the PHOSPHOR_LAYOUT constant). The mask is mixed in as upstream does it, mask + (1 - 2 mask) |mask - colour|^g. After
// libretro `crt/shaders/hyllian/support/glow/blur-glow-mask-geom.slang` with its defaults; the glow (off by default upstream),
// the curvature (off) and the other layouts are not ported. shader_intensity (0..1) is the mask strength. Part of the
// `crt-hyllian` preset; drawn on screen.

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

const PHOSPHOR_LAYOUT: i32 = 1;
const BRIGHTBOOST: f32 = 1.0;
const OUTPUT_GAMMA: f32 = 2.2;
const MASK_GAMMA: f32 = 2.4;

fn mask_weights(coord: vec2<f32>) -> vec3<f32> {
    let red = vec3<f32>(0.0, 0.0, 1.0);
    let green = vec3<f32>(0.0, 1.0, 0.0);
    let blue = vec3<f32>(1.0, 0.0, 0.0);
    let magenta = vec3<f32>(1.0, 0.0, 1.0);
    let yellow = vec3<f32>(0.0, 1.0, 1.0);
    let cyan = vec3<f32>(1.0, 1.0, 0.0);
    let black = vec3<f32>(0.0);
    let white = vec3<f32>(1.0);
    let x2 = u32(floor(coord.x)) % 2u;
    let x3 = u32(floor(coord.x)) % 3u;
    let x4 = u32(floor(coord.x)) % 4u;
    switch PHOSPHOR_LAYOUT {
        case 1: {
            return select(magenta, green, x2 == 1u);
        }
        case 2: {
            let a = array<vec3<f32>, 3>(red, green, blue);
            return a[x3];
        }
        case 3: {
            let a = array<vec3<f32>, 3>(black, white, black);
            return a[x3];
        }
        case 4: {
            let a = array<vec3<f32>, 4>(red, yellow, cyan, blue);
            return a[x4];
        }
        case 5: {
            let a = array<vec3<f32>, 4>(black, black, white, white);
            return a[x4];
        }
        case 6: {
            let a = array<vec3<f32>, 4>(red, green, blue, black);
            return a[x4];
        }
        default: {
            return white;
        }
    }
}

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let mask = mask_weights(mesh.uv * params.output_size);
    let strength = clamp(params.shader_intensity, 0.0, 1.0);
    var crt = BRIGHTBOOST * textureSampleLevel(input_texture, input_sampler, mesh.uv, 0.0).rgb;
    crt = clamp(crt, vec3<f32>(0.0), vec3<f32>(1.0));
    crt = pow(crt, vec3<f32>(1.0 / OUTPUT_GAMMA));
    crt = mask + (vec3<f32>(1.0) - 2.0 * mask) * pow(abs(mask - crt), mask * strength * (MASK_GAMMA - 1.0) + vec3<f32>(1.0));
    return vec4<f32>(crt, 1.0);
}
