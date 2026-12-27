//! `--screenshot`: run the simulation offscreen and save the final frame as a PNG.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::time::Instant;

use eframe::wgpu;

use crate::camera::OrbitCamera;
use crate::cli::ScreenshotOptions;
use crate::error::{self, AppError};
use crate::gpu::{self, GpuSim};
use crate::scene::{self, AUTO_ROTATE_RAD_PER_SEC, FrameState};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const BYTES_PER_PIXEL: u32 = 4;
/// Simulated frame time, so a screenshot matches a 60 fps window after the same frame count.
const FRAME_DT: f32 = 1.0 / 60.0;

pub fn render_to_png(opts: &ScreenshotOptions) -> Result<(), AppError> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }))
    .map_err(|err| error::gpu("no GPU adapter available", err))?;
    gpu::check_support(&adapter)?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("screenshot"),
        required_features: wgpu::Features::empty(),
        required_limits: gpu::required_limits(adapter.get_info().backend),
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
        memory_hints: wgpu::MemoryHints::Performance,
        trace: wgpu::Trace::Off,
    }))
    .map_err(|err| error::gpu("creating the GPU device", err))?;
    gpu::check_limits(&device.limits())?;

    let [width, height] = opts.size;
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("screenshot target"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let target_view = target.create_view(&wgpu::TextureViewDescriptor::default());

    let mut sim = GpuSim::new(&device, FORMAT);
    let mut camera = OrbitCamera::default();
    let started = Instant::now();
    for frame in 0..opts.frames {
        camera.yaw += AUTO_ROTATE_RAD_PER_SEC * FRAME_DT;
        let state = FrameState {
            size_px: opts.size,
            dt: FRAME_DT,
            frame,
            simulate: true,
            reset_generation: 0,
        };
        let inputs = scene::frame_inputs(&opts.settings, &camera, &state);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        sim.prepare(&device, &queue, &mut encoder, &inputs);
        // One submit per frame: `prepare` updates the uniforms with `write_buffer`.
        queue.submit([encoder.finish()]);
        if frame % 64 == 63 {
            wait(&device)?;
        }
    }

    // Rows in a texture-to-buffer copy must be 256-byte aligned.
    let unpadded_row = width * BYTES_PER_PIXEL;
    let padded_row = unpadded_row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: u64::from(padded_row) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("composite"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target_view,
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
        sim.composite(&mut pass);
    }
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &target,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_row),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);

    let slice = readback.slice(..);
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    slice.map_async(wgpu::MapMode::Read, move |result| {
        // The receiver is alive until `recv` below returns, so this send cannot fail.
        sender.send(result).ok();
    });
    wait(&device)?;
    receiver
        .recv()
        .map_err(|err| error::gpu("waiting for the frame read-back", err))?
        .map_err(|err| error::gpu("mapping the frame read-back", err))?;
    let elapsed = started.elapsed();

    let mapped = slice
        .get_mapped_range()
        .map_err(|err| error::gpu("reading the frame", err))?;
    let mut pixels = Vec::with_capacity(to_usize(unpadded_row * height));
    for row in mapped.chunks_exact(to_usize(padded_row)) {
        pixels.extend_from_slice(&row[..to_usize(unpadded_row)]);
    }
    drop(mapped);
    readback.unmap();

    write_png(&opts.path, width, height, &pixels)?;

    let info = adapter.get_info();
    println!(
        "wrote {} ({width}x{height}, {}, {} particles, {} frames) in {:.2}s on {} ({:?})",
        opts.path.display(),
        opts.settings.attractor.spec().name,
        opts.settings.particle_count,
        opts.frames,
        elapsed.as_secs_f64(),
        info.name,
        info.backend,
    );
    Ok(())
}

/// Writes 8-bit RGBA rows (no padding) to a PNG file.
pub fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), AppError> {
    let mut png = png::Encoder::new(BufWriter::new(File::create(path)?), width, height);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    let mut writer = png.write_header()?;
    writer.write_image_data(rgba)?;
    writer.finish()?;
    Ok(())
}

/// Lossless on every target wgpu supports: they are 32-bit or wider.
fn to_usize(v: u32) -> usize {
    v as usize
}

fn wait(device: &wgpu::Device) -> Result<(), AppError> {
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|err| error::gpu("waiting for the GPU", err))?;
    Ok(())
}
