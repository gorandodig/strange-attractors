//! The GPU side: particle buffer, HDR accumulation target and five pipelines.
//!
//! [`GpuSim`] knows nothing about egui. The window drives it from a paint callback and the
//! screenshot mode drives it directly, so both render the same way.

use std::borrow::Cow;

use eframe::wgpu;

use crate::error::AppError;

pub const SHADER_SOURCE: &str = include_str!("shaders/attractor.wgsl");
const WORKGROUP_SIZE: u32 = 256;
const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// One `vec4<f32>` per particle: position in xyz, speed in w.
const PARTICLE_STRIDE: u64 = 16;
const PARAMS_SIZE: u64 = size_of::<Params>() as u64;
/// Largest target side requested from the device: eframe's own choice, for 4K+ displays.
pub const MAX_TEXTURE_SIDE: u32 = 8192;

/// Uniforms for every entry point. Mirrors `struct Params` in the shader.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Params {
    pub view_proj: [[f32; 4]; 4],
    pub coeffs0: [f32; 4],
    pub coeffs1: [f32; 4],
    pub center_scale: [f32; 4],
    pub pal_a: [f32; 4],
    pub pal_b: [f32; 4],
    pub pal_c: [f32; 4],
    pub pal_d: [f32; 4],
    pub background: [f32; 4],
    pub spawn: [f32; 4],
    pub step_h: f32,
    pub substeps: u32,
    pub kind: u32,
    pub count: u32,
    pub seed: u32,
    pub inject: f32,
    pub intensity: f32,
    pub speed_ref: f32,
    pub exposure: f32,
    pub encode_srgb: u32,
    pub draw_share: f32,
    pub pad0: u32,
}

/// Everything the GPU needs for one frame, captured on the UI thread.
#[derive(Clone, Copy, Debug)]
pub struct FrameInputs {
    pub size_px: [u32; 2],
    /// `params.count` is the particle count.
    pub params: Params,
    pub trail: f32,
    pub reset_generation: u64,
    pub simulate: bool,
}

#[derive(Debug)]
struct Particles {
    count: u32,
    compute: wgpu::BindGroup,
    render: wgpu::BindGroup,
    _buffer: wgpu::Buffer,
}

#[derive(Debug)]
struct HdrTarget {
    size: [u32; 2],
    view: wgpu::TextureView,
    composite: wgpu::BindGroup,
    _texture: wgpu::Texture,
}

#[derive(Debug)]
pub struct GpuSim {
    params: wgpu::Buffer,
    sampler: wgpu::Sampler,
    compute_layout: wgpu::BindGroupLayout,
    render_layout: wgpu::BindGroupLayout,
    composite_layout: wgpu::BindGroupLayout,
    reset_pipeline: wgpu::ComputePipeline,
    simulate_pipeline: wgpu::ComputePipeline,
    particle_pipeline: wgpu::RenderPipeline,
    fade_pipeline: wgpu::RenderPipeline,
    composite_pipeline: wgpu::RenderPipeline,
    encode_srgb: bool,
    particles: Option<Particles>,
    hdr: Option<HdrTarget>,
    seen_generation: Option<u64>,
}

/// Fails with a readable message on adapters this renderer cannot use, instead of letting
/// pipeline creation panic. It needs compute shaders and storage buffers in the vertex stage,
/// which rules out WebGL2 and most OpenGL / GLES drivers.
pub fn check_support(adapter: &wgpu::Adapter) -> Result<(), AppError> {
    let needed = wgpu::DownlevelFlags::COMPUTE_SHADERS | wgpu::DownlevelFlags::VERTEX_STORAGE;
    if adapter.get_downlevel_capabilities().flags.contains(needed) {
        return Ok(());
    }
    let info = adapter.get_info();
    Err(AppError::Gpu(format!(
        "{} ({:?}) has no compute shaders or no vertex-stage storage buffers; \
         Strange attractors needs a Vulkan, Metal, DX12, WebGPU or desktop OpenGL 4.3 adapter",
        info.name, info.backend
    )))
}

/// eframe's default wgpu setup, except for the device limits (see [`required_limits`]).
pub fn wgpu_configuration() -> eframe::egui_wgpu::WgpuConfiguration {
    use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew};
    let mut setup = WgpuSetupCreateNew::without_display_handle();
    setup.device_descriptor = std::sync::Arc::new(|adapter| wgpu::DeviceDescriptor {
        label: Some("egui wgpu device"),
        required_limits: required_limits(adapter.get_info().backend),
        ..Default::default()
    });
    WgpuConfiguration {
        wgpu_setup: WgpuSetup::CreateNew(setup),
        ..Default::default()
    }
}

/// Device limits to request. eframe asks OpenGL adapters for WebGL2 limits, which allow no
/// storage buffers at all, although desktop GL 4.3 (VMware's virtual GPU, for one) has them.
pub fn required_limits(backend: wgpu::Backend) -> wgpu::Limits {
    let base = match backend {
        wgpu::Backend::Gl => wgpu::Limits::downlevel_defaults(),
        _ => wgpu::Limits::default(),
    };
    wgpu::Limits {
        max_texture_dimension_2d: MAX_TEXTURE_SIDE,
        ..base
    }
}

/// Fails with a readable message when a device's limits are below what the pipelines use;
/// wgpu would otherwise report it by panicking during pipeline creation.
pub fn check_limits(limits: &wgpu::Limits) -> Result<(), AppError> {
    let max_particles = u64::from(crate::scene::MAX_PARTICLES);
    let workgroup = u64::from(WORKGROUP_SIZE);
    let needs = [
        (
            "storage buffers per shader stage",
            u64::from(limits.max_storage_buffers_per_shader_stage),
            1,
        ),
        (
            "compute invocations per workgroup",
            u64::from(limits.max_compute_invocations_per_workgroup),
            workgroup,
        ),
        (
            "compute workgroup width",
            u64::from(limits.max_compute_workgroup_size_x),
            workgroup,
        ),
        (
            "compute workgroups per dimension",
            u64::from(limits.max_compute_workgroups_per_dimension),
            max_particles.div_ceil(workgroup),
        ),
        (
            "storage buffer binding size",
            limits.max_storage_buffer_binding_size,
            max_particles * PARTICLE_STRIDE,
        ),
    ];
    match needs.iter().find(|(_, have, need)| have < need) {
        None => Ok(()),
        Some((name, have, need)) => Err(AppError::Gpu(format!(
            "the GPU device allows {have} {name}, Strange attractors needs {need}"
        ))),
    }
}

fn uniform_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: wgpu::BufferSize::new(PARAMS_SIZE),
        },
        count: None,
    }
}

#[derive(Clone, Copy, Debug)]
enum Access {
    ReadOnly,
    ReadWrite,
}

fn storage_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    access: Access,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage {
                read_only: matches!(access, Access::ReadOnly),
            },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn begin_hdr_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    label: &str,
    hdr: &HdrTarget,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &hdr.view,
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
    })
}

impl GpuSim {
    /// `target_format` is the format `composite` draws into.
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("attractor.wgsl"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(SHADER_SOURCE)),
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("params"),
            size: PARAMS_SIZE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("hdr sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let compute_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("compute"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::COMPUTE),
                storage_entry(1, wgpu::ShaderStages::COMPUTE, Access::ReadWrite),
            ],
        });
        let render_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("particles"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX),
                storage_entry(2, wgpu::ShaderStages::VERTEX, Access::ReadOnly),
            ],
        });
        let composite_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("composite"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::FRAGMENT),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let pipeline_layout = |label: &str, layouts: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: layouts,
                immediate_size: 0,
            })
        };
        let compute_pipeline_layout = pipeline_layout("compute", &[Some(&compute_layout)]);
        let compute = |entry_point: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry_point),
                layout: Some(&compute_pipeline_layout),
                module: &module,
                entry_point: Some(entry_point),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            })
        };
        let reset_pipeline = compute("reset_particles");
        let simulate_pipeline = compute("simulate");

        let additive = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        // dst * blend constant: the fade pass multiplies the history by the trail factor.
        let fade = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::Constant,
            operation: wgpu::BlendOperation::Add,
        };
        let render = |label: &str,
                      layout: &wgpu::PipelineLayout,
                      (vs, fs): (&str, &str),
                      topology: wgpu::PrimitiveTopology,
                      format: wgpu::TextureFormat,
                      blend: Option<wgpu::BlendState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vs),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState {
                    topology,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let particle_pipeline = render(
            "particles",
            &pipeline_layout("particles", &[Some(&render_layout)]),
            ("particle_vs", "particle_fs"),
            wgpu::PrimitiveTopology::PointList,
            HDR_FORMAT,
            Some(wgpu::BlendState {
                color: additive,
                alpha: additive,
            }),
        );
        let fade_pipeline = render(
            "fade",
            &pipeline_layout("fade", &[]),
            ("fullscreen_vs", "fade_fs"),
            wgpu::PrimitiveTopology::TriangleList,
            HDR_FORMAT,
            Some(wgpu::BlendState {
                color: fade,
                alpha: fade,
            }),
        );
        let composite_pipeline = render(
            "composite",
            &pipeline_layout("composite", &[Some(&composite_layout)]),
            ("fullscreen_vs", "composite_fs"),
            wgpu::PrimitiveTopology::TriangleList,
            target_format,
            None,
        );

        Self {
            params,
            sampler,
            compute_layout,
            render_layout,
            composite_layout,
            reset_pipeline,
            simulate_pipeline,
            particle_pipeline,
            fade_pipeline,
            composite_pipeline,
            encode_srgb: !target_format.is_srgb(),
            particles: None,
            hdr: None,
            seen_generation: None,
        }
    }

    /// Records the simulation step and the HDR accumulation for one frame into `encoder`.
    ///
    /// Uniforms go through `queue.write_buffer`, which takes effect at the next submit, so
    /// submit once per frame.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        inputs: &FrameInputs,
    ) {
        let [width, height] = inputs.size_px;
        let count = inputs.params.count;
        if width == 0 || height == 0 || count == 0 {
            return;
        }
        let new_particles = self.ensure_particles(device, count);
        let new_target = self.ensure_hdr(device, inputs.size_px);
        let reset = new_particles || self.seen_generation != Some(inputs.reset_generation);
        self.seen_generation = Some(inputs.reset_generation);

        let mut params = inputs.params;
        params.encode_srgb = u32::from(self.encode_srgb);
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&params));

        let (Some(particles), Some(hdr)) = (&self.particles, &self.hdr) else {
            return;
        };
        let groups = count.div_ceil(WORKGROUP_SIZE);
        if reset || new_target {
            // Seeding and clearing the trails get their own submit. The caller's encoder may
            // never run: egui-wgpu drops a frame's encoder when the OS gives it no surface
            // texture (for example while the window is still being shown). A lost seed leaves
            // every particle at the zero-initialised origin, a lost clear leaves the old
            // trails, and nothing repeats either until the next reset.
            let mut once = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("reset"),
            });
            if reset {
                let mut pass = once.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("seed particles"),
                    timestamp_writes: None,
                });
                pass.set_bind_group(0, &particles.compute, &[]);
                pass.set_pipeline(&self.reset_pipeline);
                pass.dispatch_workgroups(groups, 1, 1);
            }
            drop(begin_hdr_pass(
                &mut once,
                "clear trails",
                hdr,
                wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            ));
            queue.submit([once.finish()]);
        }
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("simulate"),
                timestamp_writes: None,
            });
            pass.set_bind_group(0, &particles.compute, &[]);
            if inputs.simulate {
                pass.set_pipeline(&self.simulate_pipeline);
                pass.dispatch_workgroups(groups, 1, 1);
            }
        }

        let keep_history = inputs.trail > 0.0;
        let load = if keep_history {
            wgpu::LoadOp::Load
        } else {
            wgpu::LoadOp::Clear(wgpu::Color::BLACK)
        };
        let mut pass = begin_hdr_pass(encoder, "accumulate", hdr, load);
        if keep_history {
            let t = f64::from(inputs.trail);
            pass.set_pipeline(&self.fade_pipeline);
            pass.set_blend_constant(wgpu::Color {
                r: t,
                g: t,
                b: t,
                a: t,
            });
            pass.draw(0..3, 0..1);
        }
        pass.set_pipeline(&self.particle_pipeline);
        pass.set_bind_group(0, &particles.render, &[]);
        pass.draw(0..count, 0..1);
    }

    /// Tonemaps the HDR target into `pass`, filling its viewport.
    pub fn composite(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(hdr) = &self.hdr {
            pass.set_pipeline(&self.composite_pipeline);
            pass.set_bind_group(0, &hdr.composite, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// Returns true when the buffer was (re)created, which means the particles need seeding.
    fn ensure_particles(&mut self, device: &wgpu::Device, count: u32) -> bool {
        if self.particles.as_ref().is_some_and(|p| p.count == count) {
            return false;
        }
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("particles"),
            size: u64::from(count) * PARTICLE_STRIDE,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let bind = |label: &str, layout: &wgpu::BindGroupLayout, binding: u32| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.params.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding,
                        resource: buffer.as_entire_binding(),
                    },
                ],
            })
        };
        self.particles = Some(Particles {
            count,
            compute: bind("compute", &self.compute_layout, 1),
            render: bind("particles", &self.render_layout, 2),
            _buffer: buffer,
        });
        true
    }

    /// Returns true when the HDR target was (re)created, which clears the trails.
    fn ensure_hdr(&mut self, device: &wgpu::Device, size: [u32; 2]) -> bool {
        let max = device.limits().max_texture_dimension_2d;
        let size = size.map(|v| v.clamp(1, max));
        if self.hdr.as_ref().is_some_and(|t| t.size == size) {
            return false;
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("hdr accumulation"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let composite = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("composite"),
            layout: &self.composite_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        self.hdr = Some(HdrTarget {
            size,
            view,
            composite,
            _texture: texture,
        });
        true
    }
}

#[cfg(test)]
#[expect(clippy::panic, reason = "tests report failures by panicking")]
mod tests {
    use super::*;
    use std::mem::offset_of;

    #[test]
    fn requested_limits_cover_the_pipelines_on_every_backend() {
        for backend in [
            wgpu::Backend::Vulkan,
            wgpu::Backend::Metal,
            wgpu::Backend::Dx12,
            wgpu::Backend::Gl,
            wgpu::Backend::BrowserWebGpu,
        ] {
            if let Err(err) = check_limits(&required_limits(backend)) {
                panic!("{backend:?}: {err}");
            }
        }
    }

    #[test]
    fn webgl2_limits_are_refused_with_a_message() {
        // What eframe requests for GL adapters by default; it crashed the app in a VM.
        let err = check_limits(&wgpu::Limits::downlevel_webgl2_defaults());
        assert!(err.is_err_and(|e| e.to_string().contains("storage buffers per shader stage")));
    }

    fn parse_and_validate() -> naga::Module {
        let module = naga::front::wgsl::parse_str(SHADER_SOURCE).unwrap_or_else(|e| {
            panic!("{}", e.emit_to_string(SHADER_SOURCE));
        });
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(SHADER_SOURCE)));
        module
    }

    #[test]
    fn shader_validates_and_has_every_entry_point() {
        let module = parse_and_validate();
        for name in [
            "reset_particles",
            "simulate",
            "particle_vs",
            "particle_fs",
            "fullscreen_vs",
            "fade_fs",
            "composite_fs",
        ] {
            assert!(
                module.entry_points.iter().any(|e| e.name == name),
                "missing entry point {name}"
            );
        }
    }

    /// The classic uniform bug is a Rust struct that drifts from the WGSL one; compare them.
    #[test]
    fn params_layout_matches_the_shader() {
        let module = parse_and_validate();
        let (_, ty) = module
            .types
            .iter()
            .find(|(_, ty)| ty.name.as_deref() == Some("Params"))
            .expect("Params struct in shader");
        let naga::TypeInner::Struct { members, span } = &ty.inner else {
            panic!("Params is not a struct");
        };
        assert_eq!(*span as usize, size_of::<Params>());
        let rust = [
            ("view_proj", offset_of!(Params, view_proj)),
            ("coeffs0", offset_of!(Params, coeffs0)),
            ("coeffs1", offset_of!(Params, coeffs1)),
            ("center_scale", offset_of!(Params, center_scale)),
            ("pal_a", offset_of!(Params, pal_a)),
            ("pal_b", offset_of!(Params, pal_b)),
            ("pal_c", offset_of!(Params, pal_c)),
            ("pal_d", offset_of!(Params, pal_d)),
            ("background", offset_of!(Params, background)),
            ("spawn", offset_of!(Params, spawn)),
            ("step_h", offset_of!(Params, step_h)),
            ("substeps", offset_of!(Params, substeps)),
            ("kind", offset_of!(Params, kind)),
            ("count", offset_of!(Params, count)),
            ("seed", offset_of!(Params, seed)),
            ("inject", offset_of!(Params, inject)),
            ("intensity", offset_of!(Params, intensity)),
            ("speed_ref", offset_of!(Params, speed_ref)),
            ("exposure", offset_of!(Params, exposure)),
            ("encode_srgb", offset_of!(Params, encode_srgb)),
            ("draw_share", offset_of!(Params, draw_share)),
            ("pad0", offset_of!(Params, pad0)),
        ];
        assert_eq!(members.len(), rust.len());
        for (member, (name, offset)) in members.iter().zip(rust) {
            assert_eq!(member.name.as_deref(), Some(name));
            assert_eq!(member.offset as usize, offset, "offset of {name}");
        }
    }
}
