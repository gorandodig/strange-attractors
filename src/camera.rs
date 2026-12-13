//! An orbit camera around the origin, where every attractor is centred after normalisation.

use glam::{Mat4, Vec3};

const MIN_DISTANCE: f32 = 0.8;
const MAX_DISTANCE: f32 = 12.0;
const PITCH_LIMIT: f32 = 1.45;
const RADIANS_PER_POINT: f32 = 0.008;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrbitCamera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub fov_y: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            yaw: 0.6,
            pitch: 0.32,
            distance: 3.6,
            fov_y: 40_f32.to_radians(),
        }
    }
}

impl OrbitCamera {
    /// Rotates by a pointer drag, in points.
    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * RADIANS_PER_POINT;
        self.pitch = (self.pitch + dy * RADIANS_PER_POINT).clamp(-PITCH_LIMIT, PITCH_LIMIT);
    }

    /// Multiplies the distance; `factor > 1` moves closer, as with a pinch-out.
    pub fn zoom(&mut self, factor: f32) {
        if factor.is_finite() && factor > 0.0 {
            self.distance = (self.distance / factor).clamp(MIN_DISTANCE, MAX_DISTANCE);
        }
    }

    pub fn eye(&self) -> Vec3 {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        Vec3::new(cos_pitch * sin_yaw, sin_pitch, cos_pitch * cos_yaw) * self.distance
    }

    /// Right-handed, depth 0..1 (wgpu's clip space).
    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        let proj = Mat4::perspective_rh(self.fov_y, aspect.max(0.01), 0.01, 100.0);
        let view = Mat4::look_at_rh(self.eye(), Vec3::ZERO, Vec3::Y);
        proj * view
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_projects_to_screen_centre() {
        let camera = OrbitCamera::default();
        let clip = camera.view_proj(16.0 / 9.0) * glam::Vec4::new(0.0, 0.0, 0.0, 1.0);
        let ndc = clip / clip.w;
        assert!(ndc.x.abs() < 1e-5 && ndc.y.abs() < 1e-5);
        assert!((0.0..1.0).contains(&ndc.z));
    }

    /// Attractors are scaled to roughly unit radius; the unit sphere must be fully in view.
    #[test]
    fn the_unit_sphere_fits_in_the_default_view() {
        let camera = OrbitCamera::default();
        let vp = camera.view_proj(16.0 / 10.0);
        for i in 0..26 {
            let axis = |n: i32| f32::from(i8::try_from(n % 3).unwrap_or(0) - 1);
            let dir = glam::Vec3::new(axis(i), axis(i / 3), axis(i / 9));
            if dir == glam::Vec3::ZERO {
                continue;
            }
            let clip = vp * dir.normalize().extend(1.0);
            let ndc = clip / clip.w;
            assert!(
                ndc.x.abs() < 1.0 && ndc.y.abs() < 1.0,
                "direction {dir} off screen: {ndc}"
            );
        }
    }

    #[test]
    fn zoom_and_pitch_are_clamped() {
        let mut camera = OrbitCamera::default();
        camera.zoom(1000.0);
        assert!((camera.distance - MIN_DISTANCE).abs() < f32::EPSILON);
        camera.zoom(f32::NAN);
        assert!((camera.distance - MIN_DISTANCE).abs() < f32::EPSILON);
        camera.orbit(0.0, 1e6);
        assert!((camera.pitch - PITCH_LIMIT).abs() < f32::EPSILON);
    }
}
