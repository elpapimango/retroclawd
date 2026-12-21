// crt-hyllian, Copyright (C) 2011-2024 Hyllian. Permission is hereby granted, free of charge, to any person obtaining a copy of
// this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without
// limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, subject
// to the above copyright notice and this permission notice being included in all copies or substantial portions of the Software.
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES
// OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE
// LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
// IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
//
// crt-hyllian, pass 2 of 3 (beam): reconstructs the picture with a Catmull-Rom filter across a line and draws the scanlines as
// gaussian beams whose width follows the brightness (beam width 0.72..1.0, strength 0.72 less 0.16 for the soft shape), on two
// neighbouring source lines, with the filter's ringing clamped. After libretro `crt/shaders/hyllian/crt-hyllian-base.slang` with its
// defaults (custom beam, soft shape, scanlines off from 400 source lines up, no downsampling, horizontal lines).
// scanline_intensity (0..1) blends from the plain picture to the scanlined one. Part of the `crt-hyllian` preset; drawn at the
// size of the picture on screen.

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

const BEAM_MIN_WIDTH: f32 = 0.72;
const BEAM_MAX_WIDTH: f32 = 1.0;
const SCANLINES_STRENGTH: f32 = 0.56;
const SCANLINES_CUTOFF: f32 = 400.0;

fn tap(uv: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(input_texture, input_sampler, uv, 0.0).rgb;
}

// the Catmull-Rom weights of the four texels around a position `x` texel-fractions in
fn catmull_rom(x: f32) -> vec4<f32> {
    let x2 = x * x;
    let x3 = x2 * x;
    return vec4<f32>(
        -0.5 * x3 + x2 - 0.5 * x,
        1.5 * x3 - 2.5 * x2 + 1.0,
        -1.5 * x3 + 2.0 * x2 + 0.5 * x,
        0.5 * x3 - 0.5 * x2,
    );
}

fn filtered_row(tc: vec2<f32>, dx: vec2<f32>, w: vec4<f32>) -> vec3<f32> {
    let c0 = tap(tc - dx);
    let c1 = tap(tc);
    let c2 = tap(tc + dx);
    let c3 = tap(tc + 2.0 * dx);
    let color = c0 * w.x + c1 * w.y + c2 * w.z + c3 * w.w;
    // anti-ringing: no value beyond the two texels the position is between
    return clamp(color, min(c1, c2), max(c1, c2));
}

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let size = params.texture_size;
    let dx = vec2<f32>(1.0 / size.x, 0.0);
    let dy = vec2<f32>(0.0, 1.0 / size.y);
    let plain = tap(mesh.uv);
    if size.y > SCANLINES_CUTOFF {
        return vec4<f32>(plain, 1.0);
    }
    let pix_coord = mesh.uv * size - vec2<f32>(0.5);
    let lr = floor(pix_coord);
    let tc = (lr + vec2<f32>(0.5)) / size;
    let fp = fract(pix_coord);
    let w = catmull_rom(fp.x);
    let color0 = filtered_row(tc, dx, w);
    let color1 = filtered_row(tc + dy, dx, w);

    let lum0 = mix(vec3<f32>(BEAM_MIN_WIDTH), vec3<f32>(BEAM_MAX_WIDTH), color0);
    let lum1 = mix(vec3<f32>(BEAM_MIN_WIDTH), vec3<f32>(BEAM_MAX_WIDTH), color1);
    let d0 = SCANLINES_STRENGTH * fp.y / (lum0 * lum0 + vec3<f32>(0.0000001));
    let d1 = SCANLINES_STRENGTH * (1.0 - fp.y) / (lum1 * lum1 + vec3<f32>(0.0000001));
    let beam = color0 * exp(-16.0 * d0 * d0) + color1 * exp(-16.0 * d1 * d1);
    return vec4<f32>(mix(plain, beam, clamp(params.scanline_intensity, 0.0, 1.0)), 1.0);
}
