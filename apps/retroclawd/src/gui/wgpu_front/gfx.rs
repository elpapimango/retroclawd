//! The picture: a wgpu surface, the machine's frame as a texture, the shader preset's chain of passes, the bezel and the
//! one-line messages.
//!
//! The shaders are the same WGSL files the Bevy front end runs (`assets/shaders`, see its README). They were written against
//! Bevy's 2D mesh pipeline, so two things are filled in here before they are compiled: the `#import` of Bevy's `VertexOutput`
//! (a full-screen triangle's vertex stage and the same struct) and `#{MATERIAL_BIND_GROUP}` (group 0). Textures are
//! `Rgba8UnormSrgb` and the surface is sRGB too, as in Bevy, so a pass sees and writes the same values it does there.

use std::sync::Arc;

use glam::UVec2;
use winit::window::Window;

use super::super::layout::BezelGeometry;
use super::super::present::{Mode, PresentChoice, choose};
use super::super::shader::{Aux, Filter, ResolvedPreset, ScaleType};
use super::text;

const TEXTURE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// The bytes of the uniform buffer every pass has: `PassParams` of the shaders (ten floats) rounded up to 48 bytes.
const PARAMS_SIZE: u64 = 48;

/// What stands in for Bevy's `#import ... VertexOutput`.
const PRELUDE: &str = r#"
struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
}

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> VertexOutput {
    var corners = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    let c = corners[index];
    var out: VertexOutput;
    out.position = vec4<f32>(c, 0.0, 1.0);
    out.world_position = out.position;
    out.world_normal = vec3<f32>(0.0, 0.0, 1.0);
    out.uv = vec2<f32>((c.x + 1.0) * 0.5, (1.0 - c.y) * 0.5);
    return out;
}
"#;

const IMPORT_LINE: &str = "#import bevy_sprite::mesh2d_vertex_output::VertexOutput";

/// A textured rectangle with alpha blending: the bezel and the messages. `area` is left, top, right, bottom in clip space.
const SPRITE_SHADER: &str = r#"
@group(0) @binding(0) var<uniform> area: vec4<f32>;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var picture_sampler: sampler;

struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> Out {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    );
    let c = corners[index];
    var out: Out;
    out.position = vec4<f32>(mix(area.x, area.z, c.x), mix(area.y, area.w, c.y), 0.0, 1.0);
    out.uv = c;
    return out;
}

@fragment
fn fragment(in: Out) -> @location(0) vec4<f32> {
    return textureSample(picture, picture_sampler, in.uv);
}
"#;

/// A rectangle in physical window pixels: left, top, width, height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rect {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
}

impl Rect {
    /// Where a rectangle of window-centred logical coordinates (y up: `layout::Placement`) is, in physical pixels.
    pub(crate) fn from_placement(
        window: glam::Vec2,
        center: glam::Vec2,
        size: glam::Vec2,
        scale: f32,
    ) -> Rect {
        Rect {
            x: (window.x / 2.0 + center.x - size.x / 2.0) * scale,
            y: (window.y / 2.0 - center.y - size.y / 2.0) * scale,
            w: size.x * scale,
            h: size.y * scale,
        }
    }
}

/// Preprocesses a pass shader written for Bevy.
fn prepare(wgsl: &str) -> String {
    wgsl.replace(IMPORT_LINE, PRELUDE)
        .replace("#{MATERIAL_BIND_GROUP}", "0")
}

/// The size a pass draws at: `input` is what it reads, `viewport` the picture on screen in physical pixels.
pub(crate) fn pass_size(
    scale_type: ScaleType,
    scale: f32,
    absolute: UVec2,
    input: UVec2,
    viewport: UVec2,
) -> UVec2 {
    let scaled = |of: UVec2| {
        UVec2::new(
            ((of.x as f32 * scale).round() as u32).clamp(1, 8192),
            ((of.y as f32 * scale).round() as u32).clamp(1, 8192),
        )
    };
    match scale_type {
        ScaleType::Source => scaled(input),
        ScaleType::Viewport => scaled(viewport.max(UVec2::ONE)),
        ScaleType::Absolute => absolute,
    }
}

struct Target {
    view: wgpu::TextureView,
}

struct Pass {
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    bind_group: Option<wgpu::BindGroup>,
    /// Where it draws; `None` for the last pass, which draws on the surface.
    target: Option<Target>,
    size: UVec2,
    scale_type: ScaleType,
    scale: f32,
    absolute: UVec2,
    filter: Filter,
    aux: Aux,
    aux2: Aux,
}

struct Source {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: UVec2,
}

/// A rectangle drawn over the picture.
struct Sprite {
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    size: UVec2,
}

pub(crate) struct Gfx {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pass_layout: wgpu::BindGroupLayout,
    pass_pipeline_layout: wgpu::PipelineLayout,
    nearest: wgpu::Sampler,
    linear: wgpu::Sampler,
    source: Source,
    fallback: wgpu::TextureView,
    preset_textures: Vec<wgpu::TextureView>,
    passes: Vec<Pass>,
    shader_intensity: f32,
    scanline_intensity: f32,
    sprite_pipeline: wgpu::RenderPipeline,
    sprite_layout: wgpu::BindGroupLayout,
    bezel: Option<Sprite>,
    toast: Option<(String, Sprite)>,
    overlay: Option<(String, Sprite)>,
    rec: Option<Sprite>,
    show_rec: bool,
    rgba: Vec<u8>,
    pub(crate) adapter_description: String,
    pub(crate) mode: Mode,
}

impl Gfx {
    pub(crate) fn new(
        window: Arc<Window>,
        no_vsync: bool,
        present: PresentChoice,
        width: u32,
        height: u32,
        shader_intensity: f32,
        scanline_intensity: f32,
    ) -> Result<Self, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| e.to_string())?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
        }))
        .map_err(|e| format!("no graphics adapter: {e}"))?;
        let info = adapter.get_info();
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .map_err(|e| e.to_string())?;

        let capabilities = surface.get_capabilities(&adapter);
        // The same colour handling as Bevy: an sRGB surface, so the passes' sRGB textures round-trip.
        let format = capabilities
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .or_else(|| capabilities.formats.first().copied())
            .ok_or("the surface supports no format")?;
        let available: Vec<Mode> = capabilities
            .present_modes
            .iter()
            .filter_map(|m| match m {
                wgpu::PresentMode::Fifo => Some(Mode::Fifo),
                wgpu::PresentMode::Mailbox => Some(Mode::Mailbox),
                wgpu::PresentMode::Immediate => Some(Mode::Immediate),
                _ => None,
            })
            .collect();
        let mode = choose(present, no_vsync, &available);
        let present_mode = match mode {
            Mode::Fifo => wgpu::PresentMode::Fifo,
            Mode::Mailbox => wgpu::PresentMode::Mailbox,
            Mode::Immediate => wgpu::PresentMode::Immediate,
        };
        eprintln!("present mode: {mode:?} (driver offers {available:?}; asked for {present:?})");
        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode,
            // 1 made DX12's Mailbox present at half the display rate (30 a second on a 60 Hz screen)
            desired_maximum_frame_latency: 2,
            alpha_mode: capabilities.alpha_modes[0],
            view_formats: vec![],
        };
        surface.configure(&device, &config);

        let sampler = |filter| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: filter,
                min_filter: filter,
                ..Default::default()
            })
        };
        let nearest = sampler(wgpu::FilterMode::Nearest);
        let linear = sampler(wgpu::FilterMode::Linear);

        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let sampler_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let uniform_entry = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let pass_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("pass"),
            entries: &[
                uniform_entry,
                texture_entry(1),
                sampler_entry(2),
                texture_entry(3),
                sampler_entry(4),
                texture_entry(5),
                sampler_entry(6),
                texture_entry(7),
                sampler_entry(8),
            ],
        });
        let pass_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pass"),
            bind_group_layouts: &[Some(&pass_layout)],
            immediate_size: 0,
        });

        let sprite_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sprite"),
            entries: &[uniform_entry, texture_entry(1), sampler_entry(2)],
        });
        let sprite_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sprite"),
            source: wgpu::ShaderSource::Wgsl(SPRITE_SHADER.into()),
        });
        let sprite_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("sprite"),
                bind_group_layouts: &[Some(&sprite_layout)],
                immediate_size: 0,
            });
        let sprite_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sprite"),
            layout: Some(&sprite_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &sprite_module,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &sprite_module,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let fallback = make_texture(&device, &queue, 1, 1, &[0, 0, 0, 255], false).1;
        let source = {
            let (texture, view) = make_texture(
                &device,
                &queue,
                width,
                height,
                &vec![0u8; width as usize * height as usize * 4],
                false,
            );
            Source {
                texture,
                view,
                size: UVec2::new(width, height),
            }
        };

        Ok(Self {
            surface,
            device,
            queue,
            config,
            pass_layout,
            pass_pipeline_layout,
            nearest,
            linear,
            source,
            fallback,
            preset_textures: Vec::new(),
            passes: Vec::new(),
            shader_intensity,
            scanline_intensity,
            sprite_pipeline,
            sprite_layout,
            bezel: None,
            toast: None,
            overlay: None,
            rec: None,
            show_rec: false,
            rgba: Vec::new(),
            mode,
            adapter_description: format!(
                "{} ({:?}, {:?})",
                info.name, info.backend, info.device_type
            ),
        })
    }

    pub(crate) fn resize(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&self.device, &self.config);
        }
    }

    pub(crate) fn surface_size(&self) -> UVec2 {
        UVec2::new(self.config.width, self.config.height)
    }

    /// Puts the machine's frame (RGB, 3 bytes a pixel) in the source texture, making a new one when the size changed.
    pub(crate) fn upload(&mut self, width: u32, height: u32, rgb: &[u8]) {
        if width == 0 || height == 0 || rgb.len() != width as usize * height as usize * 3 {
            return;
        }
        if self.source.size != UVec2::new(width, height) {
            let (texture, view) = make_texture(
                &self.device,
                &self.queue,
                width,
                height,
                &vec![0u8; width as usize * height as usize * 4],
                false,
            );
            self.source = Source {
                texture,
                view,
                size: UVec2::new(width, height),
            };
            tracing::info!("bitmap size changed: now {width}x{height}");
            // every pass reads the source or something made from it
            for pass in &mut self.passes {
                pass.bind_group = None;
            }
        }
        self.rgba.clear();
        for px in rgb.as_chunks::<3>().0 {
            self.rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
        }
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.source.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &self.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Builds the chain of `preset`. On an error (a shader that does not compile) the chain on hand is kept.
    pub(crate) fn set_preset(
        &mut self,
        preset: &ResolvedPreset,
        viewport: UVec2,
    ) -> Result<(), String> {
        let textures: Vec<wgpu::TextureView> = preset
            .textures
            .iter()
            .map(|t| {
                let format = if t.raw {
                    wgpu::TextureFormat::Rgba8Unorm
                } else {
                    TEXTURE_FORMAT
                };
                make_texture_in(
                    &self.device,
                    &self.queue,
                    t.width,
                    t.height,
                    &t.rgba,
                    format,
                )
                .1
            })
            .collect();
        let count = preset.passes.len();
        let mut passes: Vec<Pass> = Vec::with_capacity(count);
        for (index, pass) in preset.passes.iter().enumerate() {
            let last = index + 1 == count;
            let format = if last {
                self.config.format
            } else {
                TEXTURE_FORMAT
            };
            let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
            let module = self
                .device
                .create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some(&format!("{}:pass{index}", preset.name)),
                    source: wgpu::ShaderSource::Wgsl(prepare(&pass.wgsl).into()),
                });
            let pipeline = self
                .device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("pass"),
                    layout: Some(&self.pass_pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &module,
                        entry_point: Some("vertex"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &module,
                        entry_point: Some("fragment"),
                        compilation_options: Default::default(),
                        targets: &[Some(format.into())],
                    }),
                    multiview_mask: None,
                    cache: None,
                });
            if let Some(error) = pollster::block_on(scope.pop()) {
                return Err(format!("{}: pass {index}: {error}", preset.name));
            }
            let uniform = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("pass parameters"),
                size: PARAMS_SIZE,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            passes.push(Pass {
                pipeline,
                uniform,
                bind_group: None,
                target: None,
                size: UVec2::ZERO,
                scale_type: pass.scale_type,
                scale: pass.scale,
                absolute: UVec2::new(pass.width, pass.height),
                filter: pass.filter,
                aux: pass.aux,
                aux2: pass.aux2,
            });
        }
        self.preset_textures = textures;
        self.passes = passes;
        self.sync(viewport);
        tracing::info!(
            "shader: {} ({count} pass{})",
            preset.name,
            if count == 1 { "" } else { "es" }
        );
        Ok(())
    }

    /// Keeps the passes' sizes, images, bindings and parameters in step with the picture and the window: called every frame.
    pub(crate) fn sync(&mut self, viewport: UVec2) {
        let viewport = viewport.max(UVec2::ONE);
        let source_size = self.source.size;
        let count = self.passes.len();
        let mut input_size = source_size;
        for index in 0..count {
            let last = index + 1 == count;
            let size = if last {
                viewport
            } else {
                let p = &self.passes[index];
                pass_size(p.scale_type, p.scale, p.absolute, input_size, viewport)
            };
            let pass = &mut self.passes[index];
            if !last && (pass.target.is_none() || pass.size != size) {
                let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("pass output"),
                    size: wgpu::Extent3d {
                        width: size.x,
                        height: size.y,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: TEXTURE_FORMAT,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                });
                let view = texture.create_view(&Default::default());
                pass.target = Some(Target { view });
                // this pass's output and everything after it changed
                for later in &mut self.passes[index..] {
                    later.bind_group = None;
                }
            }
            let pass = &mut self.passes[index];
            pass.size = size;
            let params = [
                self.shader_intensity,
                self.scanline_intensity,
                input_size.x as f32,
                input_size.y as f32,
                source_size.x as f32,
                source_size.y as f32,
                size.x as f32,
                size.y as f32,
                // Bevy's front end leaves this at 0 as well, so the shaders draw the same here
                0.0,
                index as f32,
                0.0,
                0.0,
            ];
            let mut bytes = [0u8; PARAMS_SIZE as usize];
            for (i, value) in params.iter().enumerate() {
                bytes[i * 4..i * 4 + 4].copy_from_slice(&value.to_ne_bytes());
            }
            self.queue.write_buffer(&pass.uniform, 0, &bytes);
            input_size = size;
        }
        for index in 0..count {
            if self.passes[index].bind_group.is_none() {
                let group = self.bind_pass(index);
                self.passes[index].bind_group = Some(group);
            }
        }
    }

    fn sampler_for(&self, filter: Filter) -> &wgpu::Sampler {
        match filter {
            Filter::Nearest => &self.nearest,
            Filter::Linear => &self.linear,
        }
    }

    fn bind_pass(&self, index: usize) -> wgpu::BindGroup {
        let pass = &self.passes[index];
        let (input_view, input_sampler) = if index == 0 {
            (&self.source.view, &self.nearest)
        } else {
            let before = &self.passes[index - 1];
            (
                before
                    .target
                    .as_ref()
                    .map_or(&self.source.view, |t| &t.view),
                self.sampler_for(before.filter),
            )
        };
        let (aux_view, aux_sampler) = self.aux_binding(pass.aux);
        let (aux2_view, aux2_sampler) = self.aux_binding(pass.aux2);
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pass"),
            layout: &self.pass_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: pass.uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(input_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(input_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&self.source.view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&self.nearest),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(aux_view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::Sampler(aux_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(aux2_view),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: wgpu::BindingResource::Sampler(aux2_sampler),
                },
            ],
        })
    }

    /// The view and sampler an `aux` / `aux2` setting names (a black pixel when there is none).
    fn aux_binding(&self, aux: Aux) -> (&wgpu::TextureView, &wgpu::Sampler) {
        match aux {
            Aux::None => (&self.fallback, &self.nearest),
            Aux::Pass(n) => match self.passes.get(n) {
                Some(p) => (
                    p.target.as_ref().map_or(&self.fallback, |t| &t.view),
                    self.sampler_for(p.filter),
                ),
                None => (&self.fallback, &self.nearest),
            },
            Aux::Texture(n) => (
                self.preset_textures.get(n).unwrap_or(&self.fallback),
                &self.linear,
            ),
        }
    }

    /// The shader intensities can be changed while running.
    #[allow(dead_code)]
    pub(crate) fn set_intensities(&mut self, shader: f32, scanline: f32) {
        self.shader_intensity = shader;
        self.scanline_intensity = scanline;
    }

    fn sprite(&self, width: u32, height: u32, rgba: &[u8]) -> Sprite {
        let (_, view) = make_texture(&self.device, &self.queue, width, height, rgba, false);
        let uniform = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sprite area"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sprite"),
            layout: &self.sprite_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.linear),
                },
            ],
        });
        Sprite {
            uniform,
            bind_group,
            size: UVec2::new(width, height),
        }
    }

    /// The bezel image drawn over the picture.
    pub(crate) fn set_bezel(&mut self, width: u32, height: u32, rgba: &[u8]) {
        self.bezel = Some(self.sprite(width, height, rgba));
    }

    /// The message line at the bottom left (`None` hides it). `scale` is the window's scale factor.
    pub(crate) fn set_toast(&mut self, message: Option<&str>, scale: f32) {
        match message {
            None => self.toast = None,
            Some(message) => {
                if self.toast.as_ref().is_some_and(|(m, _)| m == message) {
                    return;
                }
                let s = scale.round().max(1.0) as u32;
                let line = text::render(
                    message,
                    2 * s,
                    10 * s,
                    5 * s,
                    [242, 242, 242, 255],
                    [0, 0, 0, 166],
                );
                let sprite = self.sprite(line.width, line.height, &line.rgba);
                self.toast = Some((message.to_string(), sprite));
            }
        }
    }

    /// The debug overlay's text at the top left (`None` hides it).
    pub(crate) fn set_overlay(&mut self, text: Option<&str>, scale: f32) {
        match text {
            None => self.overlay = None,
            Some(text) => {
                if self.overlay.as_ref().is_some_and(|(t, _)| t == text) {
                    return;
                }
                let s = scale.round().max(1.0) as u32;
                let line =
                    text::render(text, s, 6 * s, 6 * s, [242, 242, 242, 235], [0, 0, 0, 128]);
                let sprite = self.sprite(line.width, line.height, &line.rgba);
                self.overlay = Some((text.to_string(), sprite));
            }
        }
    }

    /// The recording mark at the top right.
    pub(crate) fn set_recording(&mut self, recording: bool, scale: f32) {
        self.show_rec = recording;
        if recording && self.rec.is_none() {
            let s = scale.round().max(1.0) as u32;
            let line = text::render(
                "REC",
                2 * s,
                8 * s,
                4 * s,
                [255, 255, 255, 255],
                [200, 0, 0, 220],
            );
            self.rec = Some(self.sprite(line.width, line.height, &line.rgba));
        }
    }

    fn place_sprite(&self, sprite: &Sprite, rect: Rect) {
        let (w, h) = (self.config.width as f32, self.config.height as f32);
        let area = [
            rect.x / w * 2.0 - 1.0,
            1.0 - rect.y / h * 2.0,
            (rect.x + rect.w) / w * 2.0 - 1.0,
            1.0 - (rect.y + rect.h) / h * 2.0,
        ];
        let mut bytes = [0u8; 16];
        for (i, value) in area.iter().enumerate() {
            bytes[i * 4..i * 4 + 4].copy_from_slice(&value.to_ne_bytes());
        }
        self.queue.write_buffer(&sprite.uniform, 0, &bytes);
    }

    /// Draws one frame: the passes, then the picture (`picture`, physical pixels) and the bezel (`bezel`) and messages over it.
    pub(crate) fn render(&mut self, picture: Rect, bezel: Option<Rect>, scale: f32) -> bool {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) => f,
            wgpu::CurrentSurfaceTexture::Suboptimal(f) => {
                drop(f);
                self.surface.configure(&self.device, &self.config);
                return false;
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return false;
            }
            _ => return false, // timeout, occluded, validation: skip this frame
        };
        let view = frame.texture.create_view(&Default::default());

        if let (Some(sprite), Some(rect)) = (&self.bezel, bezel) {
            self.place_sprite(sprite, rect);
        }
        if let Some((_, sprite)) = &self.toast {
            let (w, h) = (sprite.size.x as f32, sprite.size.y as f32);
            let margin = 10.0 * scale;
            let rect = Rect {
                x: margin,
                y: self.config.height as f32 - margin - h,
                w,
                h,
            };
            self.place_sprite(sprite, rect);
        }
        if let Some((_, sprite)) = &self.overlay {
            let margin = 6.0 * scale;
            self.place_sprite(
                sprite,
                Rect {
                    x: margin,
                    y: margin,
                    w: sprite.size.x as f32,
                    h: sprite.size.y as f32,
                },
            );
        }
        if self.show_rec
            && let Some(sprite) = &self.rec
        {
            let margin = 10.0 * scale;
            self.place_sprite(
                sprite,
                Rect {
                    x: self.config.width as f32 - margin - sprite.size.x as f32,
                    y: margin,
                    w: sprite.size.x as f32,
                    h: sprite.size.y as f32,
                },
            );
        }

        let mut encoder = self.device.create_command_encoder(&Default::default());
        let count = self.passes.len();
        for (index, pass) in self.passes.iter().enumerate() {
            let last = index + 1 == count;
            let (target_view, load) = match (&pass.target, last) {
                (Some(t), false) => (&t.view, wgpu::LoadOp::Clear(wgpu::Color::BLACK)),
                _ => (&view, wgpu::LoadOp::Clear(wgpu::Color::BLACK)),
            };
            let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if last {
                let (sw, sh) = (self.config.width as f32, self.config.height as f32);
                let x = picture.x.clamp(0.0, sw);
                let y = picture.y.clamp(0.0, sh);
                let w = picture.w.min(sw - x).max(1.0);
                let h = picture.h.min(sh - y).max(1.0);
                rp.set_viewport(x, y, w, h, 0.0, 1.0);
            }
            if let Some(group) = &pass.bind_group {
                rp.set_pipeline(&pass.pipeline);
                rp.set_bind_group(0, group, &[]);
                rp.draw(0..3, 0..1);
            }
            if last {
                // over the picture: the bezel, then the messages, each with the whole window as its viewport
                rp.set_viewport(
                    0.0,
                    0.0,
                    self.config.width as f32,
                    self.config.height as f32,
                    0.0,
                    1.0,
                );
                rp.set_pipeline(&self.sprite_pipeline);
                if let (Some(sprite), Some(_)) = (&self.bezel, bezel) {
                    rp.set_bind_group(0, &sprite.bind_group, &[]);
                    rp.draw(0..6, 0..1);
                }
                if let Some((_, sprite)) = &self.overlay {
                    rp.set_bind_group(0, &sprite.bind_group, &[]);
                    rp.draw(0..6, 0..1);
                }
                if let Some((_, sprite)) = &self.toast {
                    rp.set_bind_group(0, &sprite.bind_group, &[]);
                    rp.draw(0..6, 0..1);
                }
                if self.show_rec
                    && let Some(sprite) = &self.rec
                {
                    rp.set_bind_group(0, &sprite.bind_group, &[]);
                    rp.draw(0..6, 0..1);
                }
            }
        }
        if count == 0 {
            // no chain: still clear the window
            let _ = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        self.queue.submit([encoder.finish()]);
        frame.present();
        true
    }
}

/// A texture of `rgba` (8 bits a channel, sRGB) and its view.
fn make_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    width: u32,
    height: u32,
    rgba: &[u8],
    _render_target: bool,
) -> (wgpu::Texture, wgpu::TextureView) {
    make_texture_in(device, queue, width, height, rgba, TEXTURE_FORMAT)
}

fn make_texture_in(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    width: u32,
    height: u32,
    rgba: &[u8],
    format: wgpu::TextureFormat,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("image"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    let view = texture.create_view(&Default::default());
    (texture, view)
}

/// What a `BezelGeometry` and the window say about where the bezel and the picture go, in physical pixels.
pub(crate) fn rects(
    window_logical: glam::Vec2,
    aspect: f32,
    bezel: Option<BezelGeometry>,
    scale: f32,
) -> (Rect, Option<Rect>) {
    let placement = super::super::layout::place(window_logical, aspect, bezel);
    let picture = Rect::from_placement(
        window_logical,
        placement.picture_center,
        placement.picture_size,
        scale,
    );
    let bezel = placement
        .bezel_size
        .map(|size| Rect::from_placement(window_logical, glam::Vec2::ZERO, size, scale));
    (picture, bezel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bevy_hooks_in_a_shader_are_replaced() {
        let source = "#import bevy_sprite::mesh2d_vertex_output::VertexOutput\n@group(#{MATERIAL_BIND_GROUP}) @binding(0) var x: sampler;\n";
        let out = prepare(source);
        assert!(!out.contains('#'));
        assert!(out.contains("fn vertex("));
        assert!(out.contains("@group(0) @binding(0)"));
    }

    #[test]
    fn every_bundled_pass_shader_is_valid_wgsl() {
        // parse and validate without a GPU
        for name in super::super::super::shader::BUNDLED {
            let preset = super::super::super::shader::resolve(Some(name)).unwrap();
            for (i, pass) in preset.passes.iter().enumerate() {
                let text = prepare(&pass.wgsl);
                let result = naga_check(&text);
                assert!(result.is_ok(), "{name} pass {i}: {result:?}");
            }
        }
    }

    /// Parses and validates the WGSL with naga, the compiler wgpu uses, so no GPU is needed.
    fn naga_check(text: &str) -> Result<(), String> {
        let module = naga::front::wgsl::parse_str(text).map_err(|e| e.emit_to_string(text))?;
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .map(|_| ())
        .map_err(|e| format!("{e:?}"))
    }

    #[test]
    fn placement_in_physical_pixels() {
        let window = glam::Vec2::new(1000.0, 800.0);
        let (picture, bezel) = rects(window, 4.0 / 3.0, None, 2.0);
        assert!(bezel.is_none());
        // a 4:3 picture in a 1000x800 window: 1000x750, centred, on a 2x display
        assert_eq!(picture.w, 2000.0);
        assert_eq!(picture.h, 1500.0);
        assert_eq!(picture.x, 0.0);
        assert_eq!(picture.y, 50.0);
    }

    #[test]
    fn pass_sizes_follow_their_scale_type() {
        let input = UVec2::new(320, 224);
        let viewport = UVec2::new(1440, 1080);
        let absolute = UVec2::new(64, 32);
        assert_eq!(
            pass_size(ScaleType::Source, 0.5, absolute, input, viewport),
            UVec2::new(160, 112)
        );
        assert_eq!(
            pass_size(ScaleType::Viewport, 0.5, absolute, input, viewport),
            UVec2::new(720, 540)
        );
        assert_eq!(
            pass_size(ScaleType::Absolute, 9.0, absolute, input, viewport),
            absolute
        );
    }
}
