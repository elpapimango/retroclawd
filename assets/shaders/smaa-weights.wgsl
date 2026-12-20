// SMAA, pass 2 of 3 (blending weights), after the libretro `anti-aliasing/smaa` preset (SMAA by Jimenez et al., MIT licence, the
// libretro passes Unlicense): reads the edges of pass 1 (`input`, filtered linearly), searches along each edge for its ends, up to
// 32 steps horizontally and vertically and 16 diagonally, and looks the coverage up in the area table (`aux`, AreaTex) with the
// search-length table (`aux2`, SearchTex) to give the weights to blend a pixel with its neighbours (corner rounding 25). Both
// tables must be loaded raw (`raw = true`). Part of the `smaa` preset.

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
@group(#{MATERIAL_BIND_GROUP}) @binding(5) var area_texture: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(6) var area_sampler: sampler;
@group(#{MATERIAL_BIND_GROUP}) @binding(7) var search_texture: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(8) var search_sampler: sampler;

const MAX_SEARCH_STEPS: f32 = 32.0;
const MAX_SEARCH_STEPS_DIAG: f32 = 16.0;
const CORNER_ROUNDING_NORM: f32 = 0.25;
const AREATEX_MAX_DISTANCE: f32 = 16.0;
const AREATEX_MAX_DISTANCE_DIAG: f32 = 20.0;
const AREATEX_PIXEL_SIZE = vec2<f32>(1.0 / 160.0, 1.0 / 560.0);
const AREATEX_SUBTEX_SIZE: f32 = 1.0 / 7.0;
const SEARCHTEX_SIZE = vec2<f32>(66.0, 33.0);
const SEARCHTEX_PACKED_SIZE = vec2<f32>(64.0, 16.0);

fn metrics() -> vec4<f32> {
    return vec4<f32>(1.0 / params.texture_size.x, 1.0 / params.texture_size.y, params.texture_size.x, params.texture_size.y);
}

fn edge(uv: vec2<f32>) -> vec2<f32> {
    return textureSampleLevel(input_texture, input_sampler, uv, 0.0).rg;
}

// the same, `o` texels away
fn edge_off(uv: vec2<f32>, o: vec2<f32>) -> vec2<f32> {
    return edge(uv + o * metrics().xy);
}

fn decode_diag2(e_in: vec2<f32>) -> vec2<f32> {
    var e = e_in;
    e.x = e.x * abs(5.0 * e.x - 5.0 * 0.75);
    return round(e);
}

fn decode_diag4(e_in: vec4<f32>) -> vec4<f32> {
    var e = e_in;
    e.x = e.x * abs(5.0 * e.x - 5.0 * 0.75);
    e.z = e.z * abs(5.0 * e.z - 5.0 * 0.75);
    return round(e);
}

// xy: the result (steps, whether it ended on an edge), zw: the last edge value read
fn search_diag1(texcoord: vec2<f32>, dir: vec2<f32>) -> vec4<f32> {
    var coord = vec4<f32>(texcoord, -1.0, 1.0);
    let t = vec3<f32>(metrics().xy, 1.0);
    var e = vec2<f32>(0.0);
    loop {
        if !(coord.z < MAX_SEARCH_STEPS_DIAG - 1.0 && coord.w > 0.9) {
            break;
        }
        let next = t * vec3<f32>(dir, 1.0) + coord.xyz;
        coord = vec4<f32>(next, coord.w);
        e = edge(coord.xy);
        coord.w = dot(e, vec2<f32>(0.5));
    }
    return vec4<f32>(coord.z, coord.w, e);
}

fn search_diag2(texcoord: vec2<f32>, dir: vec2<f32>) -> vec4<f32> {
    var coord = vec4<f32>(texcoord, -1.0, 1.0);
    coord.x += 0.25 * metrics().x;
    let t = vec3<f32>(metrics().xy, 1.0);
    var e = vec2<f32>(0.0);
    loop {
        if !(coord.z < MAX_SEARCH_STEPS_DIAG - 1.0 && coord.w > 0.9) {
            break;
        }
        let next = t * vec3<f32>(dir, 1.0) + coord.xyz;
        coord = vec4<f32>(next, coord.w);
        e = decode_diag2(edge(coord.xy));
        coord.w = dot(e, vec2<f32>(0.5));
    }
    return vec4<f32>(coord.z, coord.w, e);
}

fn area_diag(dist: vec2<f32>, e: vec2<f32>, offset: f32) -> vec2<f32> {
    var texcoord = AREATEX_MAX_DISTANCE_DIAG * e + dist;
    texcoord = AREATEX_PIXEL_SIZE * texcoord + 0.5 * AREATEX_PIXEL_SIZE;
    texcoord.x += 0.5;
    texcoord.y += AREATEX_SUBTEX_SIZE * offset;
    return textureSampleLevel(area_texture, area_sampler, texcoord, 0.0).rg;
}

fn calculate_diag_weights(texcoord: vec2<f32>, e: vec2<f32>, subsample: vec4<f32>) -> vec2<f32> {
    var weights = vec2<f32>(0.0);
    var d = vec4<f32>(0.0);
    var s: vec4<f32>;

    // north-east and south-west
    if e.x > 0.0 {
        s = search_diag1(texcoord, vec2<f32>(-1.0, 1.0));
        d.x = s.x + select(0.0, 1.0, s.w > 0.9);
        d.z = s.y;
    } else {
        d.x = 0.0;
        d.z = 0.0;
    }
    s = search_diag1(texcoord, vec2<f32>(1.0, -1.0));
    d.y = s.x;
    d.w = s.y;
    if d.x + d.y > 2.0 {
        let coords = vec4<f32>(-d.x + 0.25, d.x, d.y, -d.y - 0.25) * metrics().xyxy + texcoord.xyxy;
        var c: vec4<f32>;
        let ca = edge_off(coords.xy, vec2<f32>(-1.0, 0.0));
        let cb = edge_off(coords.zw, vec2<f32>(1.0, 0.0));
        let dec = decode_diag4(vec4<f32>(ca, cb));
        c = vec4<f32>(dec.y, dec.x, dec.w, dec.z);
        var cc = vec2<f32>(2.0) * c.xz + c.yw;
        if step(0.9, d.z) != 0.0 {
            cc.x = 0.0;
        }
        if step(0.9, d.w) != 0.0 {
            cc.y = 0.0;
        }
        weights += area_diag(d.xy, cc, subsample.z);
    }

    // north-west and south-east
    s = search_diag2(texcoord, vec2<f32>(-1.0, -1.0));
    d.x = s.x;
    d.z = s.y;
    if edge_off(texcoord, vec2<f32>(1.0, 0.0)).x > 0.0 {
        s = search_diag2(texcoord, vec2<f32>(1.0, 1.0));
        d.y = s.x + select(0.0, 1.0, s.w > 0.9);
        d.w = s.y;
    } else {
        d.y = 0.0;
        d.w = 0.0;
    }
    if d.x + d.y > 2.0 {
        let coords = vec4<f32>(-d.x, -d.x, d.y, d.y) * metrics().xyxy + texcoord.xyxy;
        var c: vec4<f32>;
        c.x = edge_off(coords.xy, vec2<f32>(-1.0, 0.0)).y;
        c.y = edge_off(coords.xy, vec2<f32>(0.0, -1.0)).x;
        let cz = edge_off(coords.zw, vec2<f32>(1.0, 0.0));
        c.z = cz.y;
        c.w = cz.x;
        var cc = vec2<f32>(2.0) * c.xz + c.yw;
        if step(0.9, d.z) != 0.0 {
            cc.x = 0.0;
        }
        if step(0.9, d.w) != 0.0 {
            cc.y = 0.0;
        }
        weights += area_diag(d.xy, cc, subsample.w).yx;
    }
    return weights;
}

fn search_length(e: vec2<f32>, offset: f32) -> f32 {
    var scale = SEARCHTEX_SIZE * vec2<f32>(0.5, -1.0);
    var bias = SEARCHTEX_SIZE * vec2<f32>(offset, 1.0);
    scale += vec2<f32>(-1.0, 1.0);
    bias += vec2<f32>(0.5, -0.5);
    scale = scale / SEARCHTEX_PACKED_SIZE;
    bias = bias / SEARCHTEX_PACKED_SIZE;
    return textureSampleLevel(search_texture, search_sampler, scale * e + bias, 0.0).r;
}

fn search_x_left(texcoord_in: vec2<f32>, end: f32) -> f32 {
    var texcoord = texcoord_in;
    var e = vec2<f32>(0.0, 1.0);
    loop {
        if !(texcoord.x > end && e.y > 0.8281 && e.x == 0.0) {
            break;
        }
        e = edge(texcoord);
        texcoord = -vec2<f32>(2.0, 0.0) * metrics().xy + texcoord;
    }
    let offset = -(255.0 / 127.0) * search_length(e, 0.0) + 3.25;
    return metrics().x * offset + texcoord.x;
}

fn search_x_right(texcoord_in: vec2<f32>, end: f32) -> f32 {
    var texcoord = texcoord_in;
    var e = vec2<f32>(0.0, 1.0);
    loop {
        if !(texcoord.x < end && e.y > 0.8281 && e.x == 0.0) {
            break;
        }
        e = edge(texcoord);
        texcoord = vec2<f32>(2.0, 0.0) * metrics().xy + texcoord;
    }
    let offset = -(255.0 / 127.0) * search_length(e, 0.5) + 3.25;
    return -metrics().x * offset + texcoord.x;
}

fn search_y_up(texcoord_in: vec2<f32>, end: f32) -> f32 {
    var texcoord = texcoord_in;
    var e = vec2<f32>(1.0, 0.0);
    loop {
        if !(texcoord.y > end && e.x > 0.8281 && e.y == 0.0) {
            break;
        }
        e = edge(texcoord);
        texcoord = -vec2<f32>(0.0, 2.0) * metrics().xy + texcoord;
    }
    let offset = -(255.0 / 127.0) * search_length(e.yx, 0.0) + 3.25;
    return metrics().y * offset + texcoord.y;
}

fn search_y_down(texcoord_in: vec2<f32>, end: f32) -> f32 {
    var texcoord = texcoord_in;
    var e = vec2<f32>(1.0, 0.0);
    loop {
        if !(texcoord.y < end && e.x > 0.8281 && e.y == 0.0) {
            break;
        }
        e = edge(texcoord);
        texcoord = vec2<f32>(0.0, 2.0) * metrics().xy + texcoord;
    }
    let offset = -(255.0 / 127.0) * search_length(e.yx, 0.5) + 3.25;
    return -metrics().y * offset + texcoord.y;
}

fn area(dist: vec2<f32>, e1: f32, e2: f32, offset: f32) -> vec2<f32> {
    var texcoord = vec2<f32>(AREATEX_MAX_DISTANCE) * round(4.0 * vec2<f32>(e1, e2)) + dist;
    texcoord = AREATEX_PIXEL_SIZE * texcoord + 0.5 * AREATEX_PIXEL_SIZE;
    texcoord.y = AREATEX_SUBTEX_SIZE * offset + texcoord.y;
    return textureSampleLevel(area_texture, area_sampler, texcoord, 0.0).rg;
}

fn corner_horizontal(weights_in: vec2<f32>, texcoord: vec4<f32>, d: vec2<f32>) -> vec2<f32> {
    let left_right = step(d.xy, d.yx);
    var rounding = (1.0 - CORNER_ROUNDING_NORM) * left_right;
    rounding = rounding / (left_right.x + left_right.y);
    var factor = vec2<f32>(1.0);
    factor.x -= rounding.x * edge_off(texcoord.xy, vec2<f32>(0.0, 1.0)).x;
    factor.x -= rounding.y * edge_off(texcoord.zw, vec2<f32>(1.0, 1.0)).x;
    factor.y -= rounding.x * edge_off(texcoord.xy, vec2<f32>(0.0, -2.0)).x;
    factor.y -= rounding.y * edge_off(texcoord.zw, vec2<f32>(1.0, -2.0)).x;
    return weights_in * saturate(factor);
}

fn corner_vertical(weights_in: vec2<f32>, texcoord: vec4<f32>, d: vec2<f32>) -> vec2<f32> {
    let left_right = step(d.xy, d.yx);
    var rounding = (1.0 - CORNER_ROUNDING_NORM) * left_right;
    rounding = rounding / (left_right.x + left_right.y);
    var factor = vec2<f32>(1.0);
    factor.x -= rounding.x * edge_off(texcoord.xy, vec2<f32>(1.0, 0.0)).y;
    factor.x -= rounding.y * edge_off(texcoord.zw, vec2<f32>(1.0, 1.0)).y;
    factor.y -= rounding.x * edge_off(texcoord.xy, vec2<f32>(-2.0, 0.0)).y;
    factor.y -= rounding.y * edge_off(texcoord.zw, vec2<f32>(-2.0, 1.0)).y;
    return weights_in * saturate(factor);
}

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let texcoord = mesh.uv;
    let m = metrics();
    let pixcoord = texcoord * m.zw;
    // the vertex stage of upstream, per pixel
    let offset0 = vec4<f32>(-0.25, -0.125, 1.25, -0.125) * m.xyxy + texcoord.xyxy;
    let offset1 = vec4<f32>(-0.125, -0.25, -0.125, 1.25) * m.xyxy + texcoord.xyxy;
    let offset2 = vec4<f32>(-2.0, 2.0, -2.0, 2.0) * MAX_SEARCH_STEPS * m.xxyy + vec4<f32>(offset0.x, offset0.z, offset1.y, offset1.w);
    let subsample = vec4<f32>(0.0);

    var weights = vec4<f32>(0.0);
    var e = edge(texcoord);
    if e.y > 0.0 {
        // diagonals first: if one is found, the horizontal pattern is skipped
        weights = vec4<f32>(calculate_diag_weights(texcoord, e, subsample), weights.zw);
        if weights.x == -weights.y {
            var d: vec2<f32>;
            var coords: vec3<f32>;
            coords.x = search_x_left(offset0.xy, offset2.x);
            coords.y = offset1.y;
            d.x = coords.x;
            let e1 = edge(coords.xy).x;
            coords.z = search_x_right(offset0.zw, offset2.y);
            d.y = coords.z;
            d = abs(round(m.zz * d - vec2<f32>(pixcoord.x)));
            let sqrt_d = sqrt(d);
            let e2 = edge_off(coords.zy, vec2<f32>(1.0, 0.0)).x;
            let rg = area(sqrt_d, e1, e2, subsample.y);
            coords.y = texcoord.y;
            weights = vec4<f32>(corner_horizontal(rg, vec4<f32>(coords.x, coords.y, coords.z, coords.y), d), weights.zw);
        } else {
            e.x = 0.0;
        }
    }
    if e.x > 0.0 {
        var d: vec2<f32>;
        var coords: vec3<f32>;
        coords.y = search_y_up(offset1.xy, offset2.z);
        coords.x = offset0.x;
        d.x = coords.y;
        let e1 = edge(coords.xy).y;
        coords.z = search_y_down(offset1.zw, offset2.w);
        d.y = coords.z;
        d = abs(round(m.ww * d - vec2<f32>(pixcoord.y)));
        let sqrt_d = sqrt(d);
        let e2 = edge_off(coords.xz, vec2<f32>(0.0, 1.0)).y;
        let ba = area(sqrt_d, e1, e2, subsample.x);
        coords.x = texcoord.x;
        weights = vec4<f32>(weights.xy, corner_vertical(ba, vec4<f32>(coords.x, coords.y, coords.x, coords.z), d));
    }
    return weights;
}
