// xBR-lv2, Copyright (C) 2011-2022 Hyllian - sergiogdb@gmail.com. Permission is hereby granted, free of charge, to any person
// obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without
// restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, subject to the above copyright notice and this permission notice being included in all copies or
// substantial portions of the Software. THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED,
// INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO
// EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF
// CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
//
// Edge-directed pixel-art scaler: Hyllian's xBR-lv2 (libretro edge-smoothing/xbr/shaders/xbr-lv2-standalone, MIT licence, "incorporates
// some of the ideas from SABR"). Looks at 21 texels around the pixel, finds the edge direction with a weighted colour distance,
// and blends each corner along 45, 30 and 60 degree lines with the smoothness threshold 0.30, anti-aliased at the output
// resolution, corner rule C. Upstream defaults (colour distinction threshold 0.32, smoothness 0.30, blending on).
// Computed per output pixel from the source texel under it, so it works at any output size. No scanlines or mask, so both
// intensities are unused.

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

// The texel `o` texels from the one under `uv` (clamped to the picture), read at its centre.
fn tap(uv: vec2<f32>, o: vec2<f32>) -> vec3<f32> {
    let size = params.texture_size;
    let c = clamp(floor(uv * size) + o, vec2<f32>(0.0), size - vec2<f32>(1.0));
    return textureSampleLevel(input_texture, input_sampler, (c + vec2<f32>(0.5)) / size, 0.0).rgb;
}


const AO = vec4<f32>(1.0, -1.0, -1.0, 1.0);
const BO = vec4<f32>(1.0, 1.0, -1.0, -1.0);
const CO = vec4<f32>(1.5, 0.5, -0.5, 0.5);
const AX = vec4<f32>(1.0, -1.0, -1.0, 1.0);
const BX = vec4<f32>(0.5, 2.0, -0.5, -2.0);
const CX = vec4<f32>(1.0, 1.0, -0.5, 0.0);
const AY = vec4<f32>(1.0, -1.0, -1.0, 1.0);
const BY = vec4<f32>(2.0, 0.5, -2.0, -0.5);
const CY = vec4<f32>(2.0, 0.0, -1.0, 0.5);
const CI = vec4<f32>(0.25);
const V2F = vec3<f32>(65536.0, 256.0, 1.0);
const LUMA = vec3<f32>(0.2627, 0.6780, 0.0593);
const EQ_THRESHOLD: f32 = 0.32;
const LV2_CF: f32 = 2.30;

fn lt4(a: vec4<f32>, b: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(a < b);
}
fn not4(a: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(1.0) - a;
}
fn diff4(a: vec4<f32>, b: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(a != b);
}
fn dist(a: vec3<f32>, b: vec3<f32>) -> f32 {
    return dot(abs(a - b), LUMA);
}
fn dist4(a: mat4x3<f32>, b: mat4x3<f32>) -> vec4<f32> {
    return vec4<f32>(dist(a[0], b[0]), dist(a[1], b[1]), dist(a[2], b[2]), dist(a[3], b[3]));
}
fn eq4(a: mat4x3<f32>, b: mat4x3<f32>) -> vec4<f32> {
    return step(dist4(a, b), vec4<f32>(EQ_THRESHOLD));
}
fn neq4(a: mat4x3<f32>, b: mat4x3<f32>) -> vec4<f32> {
    return vec4<f32>(1.0) - eq4(a, b);
}
fn weighted_distance(a: mat4x3<f32>, b: mat4x3<f32>, c: mat4x3<f32>, d: mat4x3<f32>, e: mat4x3<f32>, f: mat4x3<f32>, g: mat4x3<f32>, h: mat4x3<f32>) -> vec4<f32> {
    return dist4(a, b) + dist4(a, c) + dist4(d, e) + dist4(d, f) + 4.0 * dist4(g, h);
}

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let uv = mesh.uv;
    let fp = fract(uv * params.texture_size);
    let aa_factor = 2.0 * params.texture_size.x / params.output_size.x;

    let a1 = tap(uv, vec2<f32>(-1.0, -2.0));
    let b1 = tap(uv, vec2<f32>(0.0, -2.0));
    let c1 = tap(uv, vec2<f32>(1.0, -2.0));
    let a = tap(uv, vec2<f32>(-1.0, -1.0));
    let b = tap(uv, vec2<f32>(0.0, -1.0));
    let c = tap(uv, vec2<f32>(1.0, -1.0));
    let d = tap(uv, vec2<f32>(-1.0, 0.0));
    let e = tap(uv, vec2<f32>(0.0, 0.0));
    let f = tap(uv, vec2<f32>(1.0, 0.0));
    let g = tap(uv, vec2<f32>(-1.0, 1.0));
    let h = tap(uv, vec2<f32>(0.0, 1.0));
    let i = tap(uv, vec2<f32>(1.0, 1.0));
    let g5 = tap(uv, vec2<f32>(-1.0, 2.0));
    let h5 = tap(uv, vec2<f32>(0.0, 2.0));
    let i5 = tap(uv, vec2<f32>(1.0, 2.0));
    let a0 = tap(uv, vec2<f32>(-2.0, -1.0));
    let d0 = tap(uv, vec2<f32>(-2.0, 0.0));
    let g0 = tap(uv, vec2<f32>(-2.0, 1.0));
    let c4 = tap(uv, vec2<f32>(2.0, -1.0));
    let f4 = tap(uv, vec2<f32>(2.0, 0.0));
    let i4 = tap(uv, vec2<f32>(2.0, 1.0));

    let mb = mat4x3<f32>(b, d, h, f);
    let mc = mat4x3<f32>(c, a, g, i);
    let md = mat4x3<f32>(d, h, f, b);
    let me = mat4x3<f32>(e, e, e, e);
    let mf = mat4x3<f32>(f, b, d, h);
    let mg = mat4x3<f32>(g, i, c, a);
    let mh = mat4x3<f32>(h, f, b, d);
    let mi = mat4x3<f32>(i, c, a, g);
    let mi4 = mat4x3<f32>(i4, c1, a0, g5);
    let mi5 = mat4x3<f32>(i5, c4, a1, g0);
    let mh5 = mat4x3<f32>(h5, f4, b1, d0);
    let mf4 = mat4x3<f32>(f4, b1, d0, h5);

    let b_ = V2F * mb;
    let c_ = V2F * mc;
    let d_ = b_.yzwx;
    let e_ = V2F * me;
    let f_ = b_.wxyz;
    let g_ = c_.zwxy;
    let h_ = b_.zwxy;

    let fx = AO * fp.y + BO * fp.x;
    let fx_l = AX * fp.y + BX * fp.x;
    let fx_u = AY * fp.y + BY * fp.x;

    let irlv0 = diff4(e_, f_) * diff4(e_, h_);
    let irlv1 = saturate(irlv0 * (neq4(mf, mb) * neq4(mf, mc) + neq4(mh, md) * neq4(mh, mg)
        + eq4(me, mi) * (neq4(mf, mf4) * neq4(mf, mi4) + neq4(mh, mh5) * neq4(mh, mi5)) + eq4(me, mg) + eq4(me, mc)));
    let irlv2l = diff4(e_, g_) * diff4(d_, g_);
    let irlv2u = diff4(e_, c_) * diff4(b_, c_);

    let delta = vec4<f32>(aa_factor);
    let delta_l = vec4<f32>(0.5, 1.0, 0.5, 1.0) * aa_factor;
    let delta_u = delta_l.yxwz;
    var fx45i = saturate(vec4<f32>(0.5) + (fx - CO - CI) / delta);
    var fx45 = saturate(vec4<f32>(0.5) + (fx - CO) / delta);
    var fx30 = saturate(vec4<f32>(0.5) + (fx_l - CX) / delta_l);
    var fx60 = saturate(vec4<f32>(0.5) + (fx_u - CY) / delta_u);

    let wd1 = weighted_distance(me, mc, mg, mi, mh5, mf4, mh, mf);
    let wd2 = weighted_distance(mh, md, mi5, mf, mi4, mb, me, mi);
    let d_fg = dist4(mf, mg);
    let d_hc = dist4(mh, mc);

    let edri = step(wd1, wd2) * irlv0;
    let edr = lt4(wd1, wd2) * irlv1 * not4(edri.yzwx * edri.wxyz);
    let edr_l = step(LV2_CF * d_fg, d_hc) * irlv2l * edr * (not4(edri.yzwx) * eq4(me, mc));
    let edr_u = step(LV2_CF * d_hc, d_fg) * irlv2u * edr * (not4(edri.wxyz) * eq4(me, mg));

    fx45i = edri * fx45i;
    fx45 = edr * fx45;
    fx30 = edr_l * fx30;
    fx60 = edr_u * fx60;

    let px = step(dist4(me, mf), dist4(me, mh));
    let maximos = max(max(fx30, fx60), max(fx45, fx45i));

    var res1 = mix(e, mix(h, f, px.x), maximos.x);
    var res2 = mix(e, mix(b, d, px.z), maximos.z);
    let res1a = mix(res1, res2, step(dist(e, res1), dist(e, res2)));
    res1 = mix(e, mix(f, b, px.y), maximos.y);
    res2 = mix(e, mix(d, h, px.w), maximos.w);
    let res1b = mix(res1, res2, step(dist(e, res1), dist(e, res2)));
    let res = mix(res1a, res1b, step(dist(e, res1a), dist(e, res1b)));
    return vec4<f32>(res, 1.0);
}
