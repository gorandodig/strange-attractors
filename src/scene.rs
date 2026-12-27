//! User-facing settings, and their translation into one frame's GPU inputs.
//!
//! Both the window and the headless screenshot go through [`frame_inputs`], so a PNG shows
//! what the window shows after the same number of frames.

use crate::attractor::Attractor;
use crate::camera::OrbitCamera;
use crate::gpu::{FrameInputs, Params};
use crate::palette::Palette;

pub const PARTICLE_CHOICES: [u32; 5] = [1 << 18, 1 << 19, 1 << 20, 1 << 21, 1 << 22];
pub const MIN_PARTICLES: u32 = 1 << 10;
pub const MAX_PARTICLES: u32 = 1 << 22;
pub const AUTO_ROTATE_RAD_PER_SEC: f32 = 0.12;
/// Longest frame integrated in one go; slower frames play in slow motion instead of blowing up.
pub const MAX_FRAME_DT: f32 = 1.0 / 20.0;
/// Highest trail setting. Rgba16Float cannot resolve the small per-frame additions above it.
pub const MAX_TRAIL: f32 = 0.95;

/// Splat brightness at the reference particle count and resolution.
const BASE_INTENSITY: f32 = 0.14;
/// Faintest splat, at brightness 1, that Rgba16Float still adds accurately onto a bright pixel.
const MIN_SPLAT: f32 = 0.008;
const REFERENCE_PARTICLES: f32 = 1_048_576.0;
const REFERENCE_PIXELS: f32 = 1920.0 * 1080.0;
/// Faint linear-light glow behind the attractor.
const BACKGROUND: [f32; 4] = [0.006, 0.008, 0.02, 0.0];
/// Spawn cube half-widths, in normalised (roughly unit-radius) units.
const DROP_RADIUS: f32 = 0.015;
const CLOUD_RADIUS: f32 = 1.2;

/// Where particles start, and where re-injected ones appear.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Spawn {
    /// A tiny cube at one point: chaos stretches it into filaments across the attractor.
    #[default]
    Drop,
    /// A cube around the whole attractor: everything collapses onto it.
    Cloud,
}

impl Spawn {
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "drop" => Some(Self::Drop),
            "cloud" => Some(Self::Cloud),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub attractor: Attractor,
    pub palette: Palette,
    pub spawn: Spawn,
    pub particle_count: u32,
    /// Multiplier on the attractor's own time rate.
    pub speed: f32,
    /// Share of last frame's light kept, 0 (no trails) to [`MAX_TRAIL`].
    pub trail: f32,
    pub brightness: f32,
    pub exposure: f32,
    /// Share of particles re-injected at the spawn point per frame.
    pub inject: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            attractor: Attractor::default(),
            palette: Palette::default(),
            spawn: Spawn::default(),
            particle_count: 1 << 20,
            speed: 1.0,
            trail: 0.85,
            brightness: 1.0,
            exposure: 1.0,
            inject: 0.0003,
        }
    }
}

/// Per-frame state that lives outside [`Settings`].
#[derive(Clone, Copy, Debug)]
pub struct FrameState {
    pub size_px: [u32; 2],
    /// Seconds since the previous frame.
    pub dt: f32,
    pub frame: u32,
    pub simulate: bool,
    /// Bumped to request a fresh scatter of particles.
    pub reset_generation: u64,
}

pub fn frame_inputs(settings: &Settings, camera: &OrbitCamera, state: &FrameState) -> FrameInputs {
    let spec = settings.attractor.spec();
    let [width, height] = state.size_px;
    let count = settings.particle_count.clamp(MIN_PARTICLES, MAX_PARTICLES);
    let trail = settings.trail.clamp(0.0, MAX_TRAIL);
    let aspect = to_f32(width) / to_f32(height.max(1));
    let pixels = to_f32(width) * to_f32(height);

    let substeps = substeps_for(settings.speed);
    let sim_time = spec.rate * settings.speed.max(0.0) * state.dt.clamp(0.0, MAX_FRAME_DT);
    // Keep the image equally bright whatever the particle count, resolution and trail length.
    let per_particle = BASE_INTENSITY
        * (REFERENCE_PARTICLES / to_f32(count))
        * (pixels / REFERENCE_PIXELS)
        * (1.0 - trail);
    let (splat, draw_share) = splat_for(per_particle);
    let intensity = splat * settings.brightness;

    let [a, b, c, d] = settings.palette.coeffs();
    let rgb = |v: [f32; 3]| [v[0], v[1], v[2], 0.0];
    let k = spec.coeffs;
    let params = Params {
        view_proj: camera.view_proj(aspect).to_cols_array_2d(),
        coeffs0: [k[0], k[1], k[2], k[3]],
        coeffs1: [k[4], k[5], k[6], k[7]],
        center_scale: [spec.center[0], spec.center[1], spec.center[2], spec.scale],
        pal_a: rgb(a),
        pal_b: rgb(b),
        pal_c: rgb(c),
        pal_d: rgb(d),
        background: BACKGROUND,
        spawn: match settings.spawn {
            Spawn::Drop => [
                spec.drop[0],
                spec.drop[1],
                spec.drop[2],
                DROP_RADIUS / spec.scale,
            ],
            Spawn::Cloud => [
                spec.center[0],
                spec.center[1],
                spec.center[2],
                CLOUD_RADIUS / spec.scale,
            ],
        },
        step_h: sim_time / to_f32(substeps),
        substeps,
        kind: settings.attractor.kind(),
        count,
        seed: state.frame,
        inject: settings.inject.clamp(0.0, 1.0),
        intensity,
        speed_ref: spec.speed_ref,
        exposure: settings.exposure,
        // Filled in by `GpuSim`, which knows the target format.
        encode_srgb: 0,
        draw_share,
        pad0: 0,
    };
    FrameInputs {
        size_px: state.size_px,
        params,
        trail,
        reset_generation: state.reset_generation,
        simulate: state.simulate,
    }
}

/// Splat intensity, and the share of particles to draw each frame. Many particles on a small
/// target would make each splat too faint for Rgba16Float to add onto a bright pixel, dimming
/// the highlights; drawing a random share of them, each brighter, gives the same average light.
fn splat_for(per_particle: f32) -> (f32, f32) {
    let splat = per_particle.max(MIN_SPLAT);
    (splat, per_particle / splat)
}

/// RK4 substeps per frame: four at normal speed, more when sped up, so the step stays small.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is clamped to 1..=16 before the cast"
)]
fn substeps_for(speed: f32) -> u32 {
    (speed * 4.0).ceil().clamp(1.0, 16.0) as u32
}

#[expect(
    clippy::cast_precision_loss,
    reason = "used for pixel sizes and particle counts, all below 2^24, which f32 holds exactly"
)]
pub fn to_f32(v: u32) -> f32 {
    v as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> FrameState {
        FrameState {
            size_px: [1920, 1080],
            dt: 1.0 / 60.0,
            frame: 7,
            simulate: true,
            reset_generation: 0,
        }
    }

    #[test]
    fn substeps_cover_the_frame_time() {
        let settings = Settings {
            speed: 2.5,
            ..Settings::default()
        };
        let p = frame_inputs(&settings, &OrbitCamera::default(), &state()).params;
        let expected = settings.attractor.spec().rate * 2.5 / 60.0;
        assert_eq!(p.substeps, 10);
        assert!((p.step_h * to_f32(p.substeps) - expected).abs() < 1e-6);
    }

    #[test]
    fn brightness_is_independent_of_particle_count() {
        let camera = OrbitCamera::default();
        let light = |settings: &Settings| {
            let p = frame_inputs(settings, &camera, &state()).params;
            p.intensity * p.draw_share
        };
        let one = light(&Settings::default());
        let doubled = Settings {
            particle_count: 1 << 21,
            ..Settings::default()
        };
        let two = light(&doubled);
        assert!((one - 2.0 * two).abs() < 1e-6);
    }

    #[test]
    fn faint_splats_are_drawn_brighter_and_less_often() {
        let (splat, share) = splat_for(MIN_SPLAT / 4.0);
        assert!((splat - MIN_SPLAT).abs() < 1e-9);
        assert!((share - 0.25).abs() < 1e-6);
        assert_eq!(splat_for(MIN_SPLAT * 2.0), (MIN_SPLAT * 2.0, 1.0));
    }

    #[test]
    fn long_frames_are_capped() {
        let slow = FrameState { dt: 2.0, ..state() };
        let p = frame_inputs(&Settings::default(), &OrbitCamera::default(), &slow).params;
        let cap = Settings::default().attractor.spec().rate * MAX_FRAME_DT;
        assert!((p.step_h * to_f32(p.substeps) - cap).abs() < 1e-6);
    }
}
