//! The window: a full-window GPU canvas with a floating control panel.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use eframe::egui::{self, Align2, Color32, ColorImage, FontId, Key, RichText, ViewportCommand};
use eframe::{egui_wgpu, wgpu};

use crate::attractor::Attractor;
use crate::camera::OrbitCamera;
use crate::cli::{Capture, WindowOptions};
use crate::error::AppError;
use crate::gpu::{self, FrameInputs, GpuSim};
use crate::headless::write_png;
use crate::identity;
use crate::palette::Palette;
use crate::scene::{
    self, AUTO_ROTATE_RAD_PER_SEC, FrameState, MAX_FRAME_DT, MAX_TRAIL, PARTICLE_CHOICES, Settings,
    Spawn, to_f32,
};

/// How long the "saved ..." note stays on screen, in seconds.
const TOAST_SECONDS: f64 = 3.0;
/// In ink-drop mode the drop is released again this often, because a fully mixed attractor
/// is less striking than one being spread. 0 turns it off.
const DEFAULT_REDROP_SECONDS: f32 = 20.0;

pub fn run(opts: WindowOptions) -> Result<(), AppError> {
    let WindowOptions { settings, capture } = opts;
    // `--capture` reports a failed save after the window has closed.
    let capture_error: Rc<RefCell<Option<String>>> = Rc::default();
    let app_error = Rc::clone(&capture_error);
    #[cfg(target_os = "macos")]
    identity::set_process_name();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(identity::APP_NAME)
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([720.0, 480.0]);
    if let Some(icon) = identity::icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.device_descriptor = Arc::new(|adapter| wgpu::DeviceDescriptor {
        label: Some("egui wgpu device"),
        required_limits: gpu::required_limits(adapter.get_info().backend),
        ..Default::default()
    });
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport,
        wgpu_options: egui_wgpu::WgpuConfiguration {
            wgpu_setup: egui_wgpu::WgpuSetup::CreateNew(setup),
            ..Default::default()
        },
        ..Default::default()
    };
    eframe::run_native(
        "strange-attractors",
        options,
        Box::new(move |cc| {
            Ok(Box::new(AttractorApp::new(
                cc, settings, capture, app_error,
            )?))
        }),
    )?;
    match capture_error.borrow_mut().take() {
        Some(err) => Err(AppError::Capture(err)),
        None => Ok(()),
    }
}

/// What the window does once a requested PNG has been written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AfterSave {
    /// Interactive save: show a note and keep running.
    KeepRunning,
    /// `--capture`: report on stdout and close the window.
    Close,
}

#[derive(Debug)]
struct SaveTarget {
    path: PathBuf,
    after: AfterSave,
    /// Filled by egui's screenshot callback once the frame has been read back.
    image: Arc<Mutex<Option<Arc<ColorImage>>>>,
}

/// Hands one frame's inputs to the [`GpuSim`] stored in egui-wgpu's callback resources.
#[derive(Debug)]
struct SimCallback {
    inputs: FrameInputs,
    /// Counts frames that actually reach the GPU; egui skips painting when the OS gives no
    /// frame buffer, so this can be far below the number of `ui()` passes.
    rendered: Arc<AtomicU32>,
    /// Debug only: counts GPU completions, to measure how many frames are queued.
    gpu_completed: Option<Arc<AtomicU32>>,
}

impl egui_wgpu::CallbackTrait for SimCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(sim) = resources.get_mut::<GpuSim>() {
            sim.prepare(device, queue, encoder, &self.inputs);
            self.rendered.fetch_add(1, Ordering::Relaxed);
            if let Some(completed) = &self.gpu_completed {
                // Fires when the GPU finishes the previous submission (the previous frame).
                let completed = Arc::clone(completed);
                queue.on_submitted_work_done(move || {
                    completed.fetch_add(1, Ordering::Relaxed);
                });
            }
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &egui_wgpu::CallbackResources,
    ) {
        if let Some(sim) = resources.get::<GpuSim>() {
            sim.composite(pass);
        }
    }
}

#[derive(Debug)]
struct AttractorApp {
    settings: Settings,
    camera: OrbitCamera,
    auto_rotate: bool,
    paused: bool,
    show_controls: bool,
    reset_generation: u64,
    /// Seconds simulated since the particles were last seeded.
    since_seed: f32,
    redrop_seconds: f32,
    frame: u32,
    fps: f32,
    gpu_label: String,
    auto_capture: Option<Capture>,
    capture_error: Rc<RefCell<Option<String>>>,
    saving: Option<SaveTarget>,
    toast: Option<(String, f64)>,
    stats: FrameStats,
    rendered: Arc<AtomicU32>,
    /// `STRANGE_ATTRACTORS_DEBUG_FRAMES=1`: print UI passes vs rendered frames every second.
    debug_frames: Option<FrameProbe>,
}

impl AttractorApp {
    fn new(
        cc: &eframe::CreationContext<'_>,
        settings: Settings,
        auto_capture: Option<Capture>,
        capture_error: Rc<RefCell<Option<String>>>,
    ) -> Result<Self, String> {
        let render_state = cc
            .wgpu_render_state
            .as_ref()
            .ok_or("eframe started without the wgpu renderer")?;
        gpu::check_support(&render_state.adapter)?;
        gpu::check_limits(&render_state.device.limits())?;
        let sim = GpuSim::new(&render_state.device, render_state.target_format);
        render_state.renderer.write().callback_resources.insert(sim);
        let info = render_state.adapter.get_info();
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        Ok(Self {
            settings,
            camera: OrbitCamera::default(),
            auto_rotate: true,
            paused: false,
            show_controls: true,
            reset_generation: 0,
            since_seed: 0.0,
            redrop_seconds: DEFAULT_REDROP_SECONDS,
            frame: 0,
            fps: 0.0,
            gpu_label: format!("{} ({:?})", info.name, info.backend),
            auto_capture,
            capture_error,
            saving: None,
            toast: None,
            stats: FrameStats::default(),
            rendered: Arc::default(),
            debug_frames: std::env::var_os("STRANGE_ATTRACTORS_DEBUG_FRAMES")
                .map(|_| FrameProbe::default()),
        })
    }

    fn select_attractor(&mut self, attractor: Attractor) {
        if self.settings.attractor != attractor {
            self.settings.attractor = attractor;
            self.reseed();
        }
    }

    fn reseed(&mut self) {
        self.reset_generation += 1;
        self.since_seed = 0.0;
    }

    fn respawn_as(&mut self, spawn: Spawn) {
        self.settings.spawn = spawn;
        self.reseed();
    }

    /// Asks egui-wgpu for the next rendered frame; [`Self::finish_save`] writes it out.
    fn request_save(&mut self, ctx: &egui::Context, path: PathBuf, after: AfterSave) {
        if self.saving.is_none() {
            let image: Arc<Mutex<Option<Arc<ColorImage>>>> = Arc::default();
            let slot = Arc::clone(&image);
            ctx.request_screenshot(move |captured| {
                // A poisoned lock means the UI thread panicked; there is nobody left to save for.
                if let Ok(mut slot) = slot.lock() {
                    *slot = Some(captured);
                }
            });
            self.saving = Some(SaveTarget { path, after, image });
        }
    }

    fn finish_save(&mut self, ctx: &egui::Context) {
        let image = self
            .saving
            .as_ref()
            .and_then(|target| target.image.lock().ok().and_then(|mut slot| slot.take()));
        let Some(image) = image else {
            return;
        };
        let Some(target) = self.saving.take() else {
            return;
        };
        let [width, height] = image.resolution();
        let result = match (u32::try_from(width), u32::try_from(height)) {
            (Ok(w), Ok(h)) => {
                write_png(&target.path, w, h, image.as_raw()).map_err(|e| e.to_string())
            }
            _ => Err("screenshot is too large".to_owned()),
        };
        let message = match &result {
            Ok(()) => format!("saved {} ({width}x{height})", target.path.display()),
            Err(err) => format!("could not save {}: {err}", target.path.display()),
        };
        if target.after == AfterSave::Close {
            match result {
                Ok(()) => println!("{message}\n{}", self.stats.summary()),
                Err(_) => *self.capture_error.borrow_mut() = Some(message),
            }
            ctx.send_viewport_cmd(ViewportCommand::Close);
        } else {
            self.toast = Some((message, ctx.input(|i| i.time) + TOAST_SECONDS));
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let digits = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
        ];
        let (drop, cloud, save) = ctx.input(|i| {
            (
                i.key_pressed(Key::D),
                i.key_pressed(Key::C),
                i.key_pressed(Key::S),
            )
        });
        if save {
            self.save_png(ctx);
        }
        let (pause, hide, reseed, rotate, palette, chosen) = ctx.input(|i| {
            (
                i.key_pressed(Key::Space),
                i.key_pressed(Key::H),
                i.key_pressed(Key::R),
                i.key_pressed(Key::A),
                i.key_pressed(Key::P),
                digits
                    .iter()
                    .zip(Attractor::ALL)
                    .find(|(key, _)| i.key_pressed(**key))
                    .map(|(_, a)| a),
            )
        });
        self.paused ^= pause;
        self.show_controls ^= hide;
        self.auto_rotate ^= rotate;
        if reseed {
            self.reseed();
        }
        if drop {
            self.respawn_as(Spawn::Drop);
        }
        if cloud {
            self.respawn_as(Spawn::Cloud);
        }
        if palette {
            self.settings.palette = self.settings.palette.next();
        }
        if let Some(attractor) = chosen {
            self.select_attractor(attractor);
        }
    }

    fn save_png(&mut self, ctx: &egui::Context) {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        self.request_save(
            ctx,
            PathBuf::from(format!("attractor-{stamp}.png")),
            AfterSave::KeepRunning,
        );
    }

    fn canvas(&mut self, ui: &mut egui::Ui, dt: f32) {
        if !self.paused {
            self.since_seed += dt;
            let redrop_due = self.redrop_seconds > 0.0 && self.since_seed > self.redrop_seconds;
            if self.settings.spawn == Spawn::Drop && redrop_due {
                self.reseed();
            }
        }
        let rect = ui.max_rect();
        let response = ui.allocate_rect(rect, egui::Sense::drag());
        if response.dragged() {
            let delta = response.drag_delta();
            self.camera.orbit(delta.x, delta.y);
        } else if self.auto_rotate {
            self.camera.yaw += AUTO_ROTATE_RAD_PER_SEC * dt;
        }
        if response.hovered() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            self.camera.zoom(pinch * (scroll * 0.002).exp());
        }

        let ppp = ui.ctx().pixels_per_point();
        let state = FrameState {
            size_px: [to_px(rect.width() * ppp), to_px(rect.height() * ppp)],
            dt,
            frame: self.frame,
            simulate: !self.paused,
            reset_generation: self.reset_generation,
        };
        let inputs = scene::frame_inputs(&self.settings, &self.camera, &state);
        ui.painter().add(egui_wgpu::Callback::new_paint_callback(
            rect,
            SimCallback {
                inputs,
                rendered: Arc::clone(&self.rendered),
                gpu_completed: self
                    .debug_frames
                    .as_ref()
                    .map(|p| Arc::clone(&p.gpu_completed)),
            },
        ));
        self.overlay(ui, rect, inputs.params.substeps);
    }

    fn overlay(&self, ui: &egui::Ui, rect: egui::Rect, substeps: u32) {
        let painter = ui.painter();
        let dim = Color32::from_white_alpha(150);
        let steps_per_sec = to_f32(self.settings.particle_count) * to_f32(substeps) * self.fps;
        let status = if self.paused { "  · paused" } else { "" };
        painter.text(
            rect.left_top() + egui::vec2(18.0, 16.0),
            Align2::LEFT_TOP,
            format!(
                "{:>4.0} fps   {:.1}M particles   {:.2}G RK4 steps/s{status}",
                self.fps,
                to_f32(self.settings.particle_count) / 1.0e6,
                steps_per_sec / 1.0e9,
            ),
            FontId::monospace(13.0),
            dim,
        );
        let spec = self.settings.attractor.spec();
        painter.text(
            rect.left_bottom() + egui::vec2(18.0, -40.0),
            Align2::LEFT_BOTTOM,
            format!("{} attractor", spec.name),
            FontId::proportional(30.0),
            Color32::from_white_alpha(220),
        );
        painter.text(
            rect.left_bottom() + egui::vec2(20.0, -18.0),
            Align2::LEFT_BOTTOM,
            "drag orbit · scroll zoom · space pause · D ink drop · C cloud · P palette · 1-6 attractor · S save · H panel",
            FontId::proportional(12.5),
            dim,
        );
        if let Some((message, until)) = &self.toast
            && ui.input(|i| i.time) < *until
        {
            painter.text(
                rect.center_top() + egui::vec2(0.0, 16.0),
                Align2::CENTER_TOP,
                message,
                FontId::proportional(14.0),
                Color32::from_white_alpha(220),
            );
        }
    }

    fn controls(&mut self, ctx: &egui::Context) {
        let frame = egui::Frame::window(&ctx.global_style())
            .fill(Color32::from_rgba_unmultiplied(12, 14, 24, 220))
            .inner_margin(14.0);
        egui::Window::new("Strange attractors")
            .anchor(Align2::RIGHT_TOP, [-14.0, 14.0])
            .resizable(false)
            .default_width(270.0)
            .frame(frame)
            .show(ctx, |ui| {
                ui.spacing_mut().slider_width = 150.0;
                let mut chosen = None;
                egui::Grid::new("attractors")
                    .num_columns(3)
                    .spacing([6.0, 6.0])
                    .show(ui, |ui| {
                        for (i, attractor) in Attractor::ALL.into_iter().enumerate() {
                            let selected = self.settings.attractor == attractor;
                            if ui
                                .selectable_label(selected, attractor.spec().name)
                                .clicked()
                            {
                                chosen = Some(attractor);
                            }
                            if i % 3 == 2 {
                                ui.end_row();
                            }
                        }
                    });
                if let Some(attractor) = chosen {
                    self.select_attractor(attractor);
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new(self.settings.attractor.spec().equations)
                        .monospace()
                        .size(11.5)
                        .color(Color32::from_gray(170)),
                );
                ui.separator();

                ui.horizontal(|ui| {
                    ui.label("Particles");
                    for count in PARTICLE_CHOICES {
                        let label = if count >= 1 << 20 {
                            format!("{}M", count >> 20)
                        } else {
                            format!("{}K", count >> 10)
                        };
                        ui.selectable_value(&mut self.settings.particle_count, count, label);
                    }
                });
                let s = &mut self.settings;
                ui.add(egui::Slider::new(&mut s.speed, 0.0..=3.0).text("Speed"));
                ui.add(egui::Slider::new(&mut s.trail, 0.0..=MAX_TRAIL).text("Trails"));
                ui.add(
                    egui::Slider::new(&mut s.brightness, 0.1..=5.0)
                        .logarithmic(true)
                        .text("Brightness"),
                );
                ui.add(
                    egui::Slider::new(&mut s.exposure, 0.2..=5.0)
                        .logarithmic(true)
                        .text("Exposure"),
                );
                let mut respawn_pct = s.respawn * 100.0;
                if ui
                    .add(
                        egui::Slider::new(&mut respawn_pct, 0.0..=2.0)
                            .suffix(" %/frame")
                            .text("Inject"),
                    )
                    .changed()
                {
                    s.respawn = respawn_pct / 100.0;
                }
                ui.horizontal(|ui| {
                    ui.label("Palette");
                    for palette in Palette::ALL {
                        palette_swatch(ui, &mut s.palette, palette);
                    }
                });
                ui.add_enabled(
                    self.settings.spawn == Spawn::Drop,
                    egui::Slider::new(&mut self.redrop_seconds, 0.0..=60.0)
                        .suffix(" s")
                        .custom_formatter(|v, _| {
                            if v <= 0.0 {
                                "off".to_owned()
                            } else {
                                format!("{v:.0}")
                            }
                        })
                        .text("Re-drop"),
                )
                .on_hover_text("Release a fresh ink drop this often (ink-drop mode only)");
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.auto_rotate, "Auto-rotate");
                    ui.checkbox(&mut self.paused, "Pause");
                });
                ui.horizontal(|ui| {
                    if ui
                        .button("Ink drop")
                        .on_hover_text("Release every particle from one point (D)")
                        .clicked()
                    {
                        self.respawn_as(Spawn::Drop);
                    }
                    if ui
                        .button("Scatter")
                        .on_hover_text("Fill the space around the attractor (C)")
                        .clicked()
                    {
                        self.respawn_as(Spawn::Cloud);
                    }
                    if ui
                        .button("Save PNG")
                        .on_hover_text("Save the window as a PNG (S)")
                        .clicked()
                    {
                        self.save_png(ui.ctx());
                    }
                    if ui.button("Reset view").clicked() {
                        self.camera = OrbitCamera::default();
                    }
                    if ui.button("Defaults").clicked() {
                        self.settings = Settings {
                            attractor: self.settings.attractor,
                            ..Settings::default()
                        };
                    }
                });
                ui.separator();
                ui.label(
                    RichText::new(&self.gpu_label)
                        .small()
                        .color(Color32::from_gray(140)),
                );
            });
    }

    fn probe_frames(&mut self, ctx: &egui::Context) {
        let rendered = self.rendered.load(Ordering::Relaxed);
        let Some(probe) = &mut self.debug_frames else {
            return;
        };
        let completed = probe.gpu_completed.load(Ordering::Relaxed);
        let info = ctx.input(|i| i.viewport().clone());
        let started = *probe.started.get_or_insert_with(Instant::now);
        let now = started.elapsed().as_secs_f64();
        probe.ui_passes += 1;
        if now - probe.second_start >= 1.0 {
            eprintln!(
                "t={now:6.1}s ui_passes={:5} rendered={:5} gpu_done={:5} gpu_backlog={:5} occluded={:?} focused={:?}",
                probe.ui_passes,
                rendered.wrapping_sub(probe.rendered_at_start),
                completed.wrapping_sub(probe.completed_at_start),
                rendered.wrapping_sub(completed),
                info.occluded,
                info.focused,
            );
            probe.second_start = now;
            probe.ui_passes = 0;
            probe.rendered_at_start = rendered;
            probe.completed_at_start = completed;
        }
    }

    fn track_fps(&mut self, dt: f32) {
        if dt > 0.0 {
            let fps = 1.0 / dt;
            self.fps = if self.fps == 0.0 {
                fps
            } else {
                self.fps + (fps - self.fps) * 0.05
            };
        }
    }
}

impl eframe::App for AttractorApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let started = Instant::now();
        let ctx = ui.ctx().clone();
        let (dt, raw_dt) = ctx.input(|i| (i.stable_dt.min(MAX_FRAME_DT), i.unstable_dt));
        self.track_fps(raw_dt);
        self.probe_frames(&ctx);
        self.handle_shortcuts(&ctx);
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(Color32::BLACK))
            .show(ui, |ui| self.canvas(ui, dt));
        if self.show_controls {
            self.controls(&ctx);
        }
        self.finish_save(&ctx);
        if let Some(capture) = self.auto_capture.take_if(|c| self.frame >= c.after_frames) {
            self.request_save(&ctx, capture.path, AfterSave::Close);
        }
        self.frame = self.frame.wrapping_add(1);
        ctx.request_repaint();
        let now = ctx.input(|i| i.time);
        self.stats.record(
            raw_dt,
            now,
            started.elapsed().as_secs_f32(),
            frame.info().cpu_usage,
        );
    }
}

/// Per-second counters for `STRANGE_ATTRACTORS_DEBUG_FRAMES`.
#[derive(Debug, Default)]
struct FrameProbe {
    /// Wall clock from the first `ui()` pass.
    started: Option<Instant>,
    second_start: f64,
    ui_passes: u32,
    rendered_at_start: u32,
    /// Frames the GPU has finished, counted by `Queue::on_submitted_work_done`.
    gpu_completed: Arc<AtomicU32>,
    completed_at_start: u32,
}

/// Frame timings for `--capture`, which prints a summary when it saves: a built-in benchmark.
#[derive(Debug, Default)]
struct FrameStats {
    /// Wall time between frames, in seconds.
    interval: Vec<f32>,
    /// egui's clock at each frame, in seconds, to place the hitches in time.
    at: Vec<f64>,
    /// CPU time inside `App::ui`.
    ui_cpu: Vec<f32>,
    /// eframe's CPU time for the whole previous frame (ui, tessellation, GPU submission).
    frame_cpu: Vec<f32>,
}

impl FrameStats {
    /// Frames ignored at start-up, while shaders compile and buffers are created.
    const IGNORE: usize = 120;
    /// Enough for minutes of 120 Hz without growing unbounded.
    const CAPACITY: usize = 1 << 16;
    /// A frame slower than this is a hitch: six refreshes at 120 Hz.
    const HITCH_MS: f32 = 50.0;
    /// One refresh of a 120 Hz display, the histogram's bucket width.
    const REFRESH_MS: f32 = 1000.0 / 120.0;

    fn record(&mut self, interval: f32, at: f64, ui_cpu: f32, frame_cpu: Option<f32>) {
        if self.interval.len() >= Self::CAPACITY + Self::IGNORE {
            return;
        }
        self.interval.push(interval);
        self.at.push(at);
        self.ui_cpu.push(ui_cpu);
        self.frame_cpu.push(frame_cpu.unwrap_or(f32::NAN));
    }

    fn summary(&self) -> String {
        let describe = |name: &str, samples: &[f32]| {
            let mut ms: Vec<f32> = samples
                .iter()
                .skip(Self::IGNORE)
                .filter(|v| v.is_finite())
                .map(|v| v * 1000.0)
                .collect();
            if ms.is_empty() {
                return format!("{name:>10}: no samples");
            }
            ms.sort_by(f32::total_cmp);
            let at = |q: f32| ms[percentile_index(ms.len(), q)];
            format!(
                "{name:>10}: median {:6.2} ms   p95 {:6.2} ms   max {:6.2} ms",
                at(0.5),
                at(0.95),
                at(1.0)
            )
        };
        let mut intervals: Vec<f32> = self
            .interval
            .iter()
            .skip(Self::IGNORE)
            .map(|v| v * 1000.0)
            .collect();
        // Buckets of whole 120 Hz refreshes: 1, 2, 3, 4-5, 6+ (the last are the hitches).
        let mut buckets = [0_usize; 5];
        for ms in &intervals {
            let refreshes = (ms / Self::REFRESH_MS).round();
            let bucket = match refreshes {
                r if r <= 1.0 => 0,
                r if r <= 2.0 => 1,
                r if r <= 3.0 => 2,
                r if r <= 5.0 => 3,
                _ => 4,
            };
            buckets[bucket] += 1;
        }
        let hitches: Vec<String> = self
            .interval
            .iter()
            .zip(&self.at)
            .enumerate()
            .skip(Self::IGNORE)
            .filter(|(_, (dt, _))| **dt * 1000.0 > Self::HITCH_MS)
            .take(12)
            .map(|(i, (dt, t))| format!("#{i}@{t:.2}s={:.0}ms", dt * 1000.0))
            .collect();
        intervals.sort_by(f32::total_cmp);
        let median = intervals.get(intervals.len() / 2).copied().unwrap_or(0.0);
        let max_ms = intervals.last().copied().unwrap_or(0.0);
        // A window the compositor isn't showing is neither vsync-paced nor representative.
        let verdict = if intervals.is_empty() {
            "INVALID: no frames recorded"
        } else if max_ms > 1000.0 || median < 0.8 * Self::REFRESH_MS {
            "INVALID: the window was probably hidden or occluded; rerun with it visible"
        } else {
            "valid"
        };
        format!(
            "{}\n{}\n{}\n refreshes: 1:{} 2:{} 3:{} 4-5:{} 6+:{}  (frames by interval, in 120 Hz refreshes)\n   hitches: {}\n   verdict: {verdict}",
            describe("interval", &self.interval),
            describe("ui() cpu", &self.ui_cpu),
            describe("frame cpu", &self.frame_cpu),
            buckets[0],
            buckets[1],
            buckets[2],
            buckets[3],
            buckets[4],
            if hitches.is_empty() {
                "none".to_owned()
            } else {
                hitches.join(" ")
            },
        )
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "q is in 0..=1 and len is a frame count far below 2^24"
)]
fn percentile_index(len: usize, q: f32) -> usize {
    (((len - 1) as f32) * q.clamp(0.0, 1.0)).round() as usize
}

/// A clickable gradient strip previewing a palette from slow (left) to fast (right).
fn palette_swatch(ui: &mut egui::Ui, current: &mut Palette, palette: Palette) {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(38.0, 16.0), egui::Sense::click());
    let steps = 12_u8;
    let width = rect.width() / f32::from(steps);
    for i in 0..steps {
        let [r, g, b] = palette.sample(0.05 + 0.85 * f32::from(i) / f32::from(steps - 1));
        let x = rect.left() + width * f32::from(i);
        let cell = egui::Rect::from_min_max(
            egui::pos2(x, rect.top()),
            egui::pos2(x + width + 0.5, rect.bottom()),
        );
        ui.painter()
            .rect_filled(cell, 0.0, egui::Rgba::from_rgb(r, g, b));
    }
    let stroke = if *current == palette {
        egui::Stroke::new(2.0_f32, Color32::WHITE)
    } else {
        egui::Stroke::new(1.0_f32, Color32::from_gray(60))
    };
    ui.painter()
        .rect_stroke(rect, 3.0, stroke, egui::StrokeKind::Outside);
    if response.on_hover_text(palette.name()).clicked() {
        *current = palette;
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "rounded, clamped at zero, and window sizes are far below u32::MAX"
)]
fn to_px(v: f32) -> u32 {
    v.round().max(0.0) as u32
}
