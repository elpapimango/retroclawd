# Shader presets

`--shader` takes a bundled name, a `.toml` preset or a `.wgsl` file (see `apps/retroclawd/src/gui/shader.rs`).

Bundled: `passthrough` (default), `crt`, `scanlines`, `sharp-bilinear`, `crt-geom`, `zfast-crt`, `crt-potato`, `crt-easymode`, `crt-lottes`, `crt-caligari`, `crt-aperture`, `lcd3x`, `bicubic`,
`pixellate`, `lcd1x`, `zfast-lcd`, `dot`, `smootheststep`, `smuberstep`, `controlled-sharpness`, `sharp-bilinear-scanlines`, `aa-shader-4`, `advanced-aa`, `scale2x`, `scale2xplus`, `epx`, `scale3x`, `sabr`, `xbr-lv2` (one pass each) and
`crt-bloom` (four passes, `crt-bloom.toml`), `smaa` (three passes, with two lookup tables) and `crt-hyllian` (three passes, with a colour lookup table).

## A preset

```toml
name = "mine"

[[texture]]            # a PNG a pass can read as `aux`
name = "mask"
path = "mask.png"      # relative to this file
raw = false            # true: the pixels are data (a lookup table), read as they are, not as sRGB colour

[[pass]]
shader = "bloom-prefilter"   # a bundled pass shader or a .wgsl path relative to this file
scale_type = "source"        # source (default): scale x the pass's input size; viewport: scale x the picture on screen
scale = 0.5                  # absolute: width and height instead
filter = "linear"            # how the NEXT pass samples this pass's output (linear default, nearest)
aux = "pass0" or "mask"      # optional: an earlier pass's output or a [[texture]]
aux2 = "lut"                 # optional: a second one, the same kind of value

[[pass]]
shader = "crt-bloom"         # the last pass draws on screen
```

Every pass but the last draws into an image; the last draws the picture on screen (4:3 inside the window, or inside the bezel).

## What a pass shader sees

```wgsl
struct PassParams {
    shader_intensity: f32,       // --shader-intensity
    scanline_intensity: f32,     // --scanline-intensity
    texture_size: vec2<f32>,     // size of `input`
    original_size: vec2<f32>,    // size of the emulated picture
    output_size: vec2<f32>,      // size this pass draws at
    frame_count: f32,
    pass_index: f32,
}
@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<uniform> params: PassParams;
@group(#{MATERIAL_BIND_GROUP}) @binding(1) var input_texture: texture_2d<f32>;     // the pass before (the picture for pass 0)
@group(#{MATERIAL_BIND_GROUP}) @binding(2) var input_sampler: sampler;
@group(#{MATERIAL_BIND_GROUP}) @binding(3) var original_texture: texture_2d<f32>;  // the emulated picture, nearest filtered
@group(#{MATERIAL_BIND_GROUP}) @binding(4) var original_sampler: sampler;
@group(#{MATERIAL_BIND_GROUP}) @binding(5) var aux_texture: texture_2d<f32>;       // `aux`, or a black pixel
@group(#{MATERIAL_BIND_GROUP}) @binding(6) var aux_sampler: sampler;
@group(#{MATERIAL_BIND_GROUP}) @binding(7) var aux2_texture: texture_2d<f32>;      // `aux2`, or a black pixel
@group(#{MATERIAL_BIND_GROUP}) @binding(8) var aux2_sampler: sampler;
```

A shader declares only what it uses (the single-pass shaders declare the first four fields of `PassParams` and bindings 0-2).
A pass starts with `#import bevy_sprite::mesh2d_vertex_output::VertexOutput` and reads `mesh.uv` and `mesh.position`. The line and
`#{MATERIAL_BIND_GROUP}` are filled in by the program (`apps/retroclawd/src/gui/wgpu_front/gfx.rs`) before the shader is compiled;
the names are kept from the Bevy front end the shaders were first written for, so existing shader files keep working.

crt-royale and mame_hlsl are not bundled: they would have to be ported pass by pass to this format.
