// Edge-directed pixel-art scaler after SABR v3.0 (libretro edge-smoothing/sabr, Joshua Street, GPL v2 or later): 21 taps around the
// texel, edge weights compared at 30, 45 and 60 degrees decide for each of the four corners whether and how far to mix with
// the neighbour along the edge; the result is the clockwise or counter-clockwise walk that moves furthest from the original. Computed per output pixel from the source texel under it, so it works at any output size. No scanlines or mask, so both intensities are unused.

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

const AI = vec4<f32>(1.0, -1.0, -1.0, 1.0);
const B45 = vec4<f32>(1.0, 1.0, -1.0, -1.0);
const C45 = vec4<f32>(1.5, 0.5, -0.5, 0.5);
const B30 = vec4<f32>(0.5, 2.0, -0.5, -2.0);
const C30 = vec4<f32>(1.0, 1.0, -0.5, 0.0);
const B60 = vec4<f32>(2.0, 0.5, -2.0, -0.5);
const C60 = vec4<f32>(2.0, 0.0, -1.0, 0.5);
const M45 = vec4<f32>(0.4, 0.4, 0.4, 0.4);
const M30 = vec4<f32>(0.2, 0.4, 0.2, 0.4);
const M60 = vec4<f32>(0.4, 0.2, 0.4, 0.2);
const MSHIFT = vec4<f32>(0.2);
const COEF: f32 = 2.0;
const THRESHOLD = vec4<f32>(0.32);
const LUM = vec3<f32>(0.21, 0.72, 0.07);

fn lum_to(v0: vec3<f32>, v1: vec3<f32>, v2: vec3<f32>, v3: vec3<f32>) -> vec4<f32> {
    return vec4<f32>(dot(LUM, v0), dot(LUM, v1), dot(LUM, v2), dot(LUM, v3));
}
fn lum_df(a: vec4<f32>, b: vec4<f32>) -> vec4<f32> {
    return abs(a - b);
}
fn lum_eq(a: vec4<f32>, b: vec4<f32>) -> vec4<bool> {
    return lum_df(a, b) < THRESHOLD;
}
fn lum_wd(a: vec4<f32>, b: vec4<f32>, c: vec4<f32>, d: vec4<f32>, e: vec4<f32>, f: vec4<f32>, g: vec4<f32>, h: vec4<f32>) -> vec4<f32> {
    return lum_df(a, b) + lum_df(a, c) + lum_df(d, e) + lum_df(d, f) + 4.0 * lum_df(g, h);
}
fn c_df(c1: vec3<f32>, c2: vec3<f32>) -> f32 {
    let df = abs(c1 - c2);
    return df.r + df.g + df.b;
}

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let uv = mesh.uv;
    let p1 = tap(uv, vec2<f32>(-1.0, -2.0));
    let p2 = tap(uv, vec2<f32>(0.0, -2.0));
    let p3 = tap(uv, vec2<f32>(1.0, -2.0));
    let p5 = tap(uv, vec2<f32>(-2.0, -1.0));
    let p6 = tap(uv, vec2<f32>(-1.0, -1.0));
    let p7 = tap(uv, vec2<f32>(0.0, -1.0));
    let p8 = tap(uv, vec2<f32>(1.0, -1.0));
    let p9 = tap(uv, vec2<f32>(2.0, -1.0));
    let p10 = tap(uv, vec2<f32>(-2.0, 0.0));
    let p11 = tap(uv, vec2<f32>(-1.0, 0.0));
    let p12 = tap(uv, vec2<f32>(0.0, 0.0));
    let p13 = tap(uv, vec2<f32>(1.0, 0.0));
    let p14 = tap(uv, vec2<f32>(2.0, 0.0));
    let p15 = tap(uv, vec2<f32>(-2.0, 1.0));
    let p16 = tap(uv, vec2<f32>(-1.0, 1.0));
    let p17 = tap(uv, vec2<f32>(0.0, 1.0));
    let p18 = tap(uv, vec2<f32>(1.0, 1.0));
    let p19 = tap(uv, vec2<f32>(2.0, 1.0));
    let p21 = tap(uv, vec2<f32>(-1.0, 2.0));
    let p22 = tap(uv, vec2<f32>(0.0, 2.0));
    let p23 = tap(uv, vec2<f32>(1.0, 2.0));

    // luminance of each point in groups of four, one per texel corner
    let l7 = lum_to(p7, p11, p17, p13);
    let l8 = lum_to(p8, p6, p16, p18);
    let l11 = l7.yzwx;
    let l12 = lum_to(p12, p12, p12, p12);
    let l13 = l7.wxyz;
    let l14 = lum_to(p14, p2, p10, p22);
    let l16 = l8.zwxy;
    let l17 = l7.zwxy;
    let l18 = l8.wxyz;
    let l19 = lum_to(p19, p3, p5, p21);
    let l22 = l14.wxyz;
    let l23 = lum_to(p23, p9, p1, p15);

    let fp = fract(uv * params.texture_size);
    let ma45 = smoothstep(C45 - M45, C45 + M45, AI * fp.y + B45 * fp.x);
    let ma30 = smoothstep(C30 - M30, C30 + M30, AI * fp.y + B30 * fp.x);
    let ma60 = smoothstep(C60 - M60, C60 + M60, AI * fp.y + B60 * fp.x);
    let marn = smoothstep(C45 - M45 + MSHIFT, C45 + M45 + MSHIFT, AI * fp.y + B45 * fp.x);

    let e45 = lum_wd(l12, l8, l16, l18, l22, l14, l17, l13);
    let econt = lum_wd(l17, l11, l23, l13, l7, l19, l12, l18);
    let e30 = lum_df(l13, l16);
    let e60 = lum_df(l8, l17);

    let r45_1 = (l12 != l13) & (l12 != l17);
    let r45_2 = !lum_eq(l13, l7) & !lum_eq(l13, l8);
    let r45_3 = !lum_eq(l17, l11) & !lum_eq(l17, l16);
    let r45_4_1 = !lum_eq(l13, l14) & !lum_eq(l13, l19);
    let r45_4_2 = !lum_eq(l17, l22) & !lum_eq(l17, l23);
    let r45_4 = lum_eq(l12, l18) & (r45_4_1 | r45_4_2);
    let r45_5 = lum_eq(l12, l16) | lum_eq(l12, l8);
    let r45 = r45_1 & (r45_2 | r45_3 | r45_4 | r45_5);
    let r30 = (l12 != l16) & (l11 != l16);
    let r60 = (l12 != l8) & (l7 != l8);

    let edr45 = (e45 < econt) & r45;
    let edrrn = e45 <= econt;
    let edr30 = ((COEF * e30) <= e60) & r30;
    let edr60 = ((COEF * e60) <= e30) & r60;

    let final45 = vec4<f32>(!edr30 & !edr60 & edr45);
    let final30 = vec4<f32>(edr45 & !edr60 & edr30);
    let final60 = vec4<f32>(edr45 & !edr30 & edr60);
    let final36 = vec4<f32>(edr60 & edr30 & edr45);
    let finalrn = vec4<f32>(!edr45 & edrrn);

    let px = step(lum_df(l12, l17), lum_df(l12, l13));
    let mac = final36 * max(ma30, ma60) + final30 * ma30 + final60 * ma60 + final45 * ma45 + finalrn * marn;

    // walk clockwise and counter-clockwise around the corners, keep the result further from the original
    var res1 = p12;
    res1 = mix(res1, mix(p13, p17, px.x), mac.x);
    res1 = mix(res1, mix(p7, p13, px.y), mac.y);
    res1 = mix(res1, mix(p11, p7, px.z), mac.z);
    res1 = mix(res1, mix(p17, p11, px.w), mac.w);
    var res2 = p12;
    res2 = mix(res2, mix(p17, p11, px.w), mac.w);
    res2 = mix(res2, mix(p11, p7, px.z), mac.z);
    res2 = mix(res2, mix(p7, p13, px.y), mac.y);
    res2 = mix(res2, mix(p13, p17, px.x), mac.x);
    return vec4<f32>(mix(res1, res2, step(c_df(p12, res1), c_df(p12, res2))), 1.0);
}
