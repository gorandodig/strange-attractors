//! The strange attractors the GPU integrates, and the constants that frame each one.
//!
//! The shader's `kind` index and coefficient order (`deriv()` in `shaders/attractor.wgsl`)
//! must match this file. Centre, scale and `speed_ref` were measured by integrating 4 000
//! random trajectories for 40 time units, then taking the 0.5-99.5th percentile bounding box
//! and the median speed on the attractor.

/// One of the built-in chaotic systems.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Attractor {
    Lorenz,
    #[default]
    Aizawa,
    Thomas,
    Halvorsen,
    Dadras,
    Rossler,
}

/// Display text and framing constants for an [`Attractor`].
#[derive(Debug)]
pub struct Spec {
    pub name: &'static str,
    pub equations: &'static str,
    /// Coefficients in the order the shader reads them: `coeffs0.xyzw`, then `coeffs1.xyzw`.
    pub coeffs: [f32; 8],
    /// Centre of the bounding box, in the attractor's own coordinates.
    pub center: [f32; 3],
    /// Maps the bounding box to roughly `[-1, 1]`.
    pub scale: f32,
    /// Simulated time units per wall-clock second at speed 1.0.
    pub rate: f32,
    /// Median `|dp/dt|` on the attractor; particles this fast sit mid-palette.
    pub speed_ref: f32,
    /// Where an ink drop is released, in the attractor's own coordinates.
    pub drop: [f32; 3],
}

const LORENZ: Spec = Spec {
    name: "Lorenz",
    equations: "dx = s(y - x)\ndy = x(r - z) - y\ndz = xy - bz\n\ns = 10, r = 28, b = 8/3",
    coeffs: [10.0, 28.0, 8.0 / 3.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    center: [0.0, 0.0, 24.3],
    scale: 1.0 / 21.1,
    rate: 0.5,
    speed_ref: 77.6,
    drop: [0.0, 0.5, 20.0],
};

const AIZAWA: Spec = Spec {
    name: "Aizawa",
    equations: "dx = (z - b)x - dy\ndy = dx + (z - b)y\ndz = c + az - z^3/3\n     - (x^2 + y^2)(1 + ez) + fzx^3\n\na = .95, b = .7, c = .6\nd = 3.5, e = .25, f = .1",
    coeffs: [0.95, 0.7, 0.6, 3.5, 0.25, 0.1, 0.0, 0.0],
    center: [0.03, 0.0, 0.74],
    scale: 1.0 / 1.42,
    rate: 0.9,
    speed_ref: 2.0,
    drop: [0.1, 0.0, 0.0],
};

const THOMAS: Spec = Spec {
    name: "Thomas",
    equations: "dx = sin(y) - bx\ndy = sin(z) - by\ndz = sin(x) - bz\n\nb = 0.208186",
    coeffs: [0.208_186, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    center: [0.0, 0.0, 0.0],
    scale: 1.0 / 3.76,
    rate: 5.0,
    speed_ref: 0.74,
    drop: [1.0, 0.5, 0.0],
};

const HALVORSEN: Spec = Spec {
    name: "Halvorsen",
    equations: "dx = -ax - 4y - 4z - y^2\ndy = -ay - 4z - 4x - z^2\ndz = -az - 4x - 4y - x^2\n\na = 1.89",
    coeffs: [1.89, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    center: [-2.9, -2.9, -2.9],
    scale: 1.0 / 9.21,
    rate: 0.6,
    speed_ref: 30.7,
    drop: [-1.0, 0.0, 0.0],
};

const DADRAS: Spec = Spec {
    name: "Dadras",
    equations: "dx = y - ax + byz\ndy = cy - xz + z\ndz = dxy - ez\n\na = 3, b = 2.7, c = 1.7\nd = 2, e = 9",
    coeffs: [3.0, 2.7, 1.7, 2.0, 9.0, 0.0, 0.0, 0.0],
    center: [0.59, -0.91, 0.31],
    scale: 1.0 / 10.09,
    rate: 1.5,
    speed_ref: 5.7,
    drop: [1.0, 1.0, 0.0],
};

// The measured box is centred at z = 9.6, but almost all of the flow lies in the disc near
// z = 0 and only the brief fold reaches z = 20, so the frame is centred lower.
const ROSSLER: Spec = Spec {
    name: "Rössler",
    equations: "dx = -y - z\ndy = x + ay\ndz = b + z(x - c)\n\na = 0.2, b = 0.2, c = 5.7",
    coeffs: [0.2, 0.2, 5.7, 0.0, 0.0, 0.0, 0.0, 0.0],
    center: [1.1, -1.45, 8.0],
    scale: 1.0 / 13.0,
    rate: 3.0,
    speed_ref: 7.2,
    drop: [1.0, 1.0, 0.0],
};

impl Attractor {
    /// All attractors, in shader `kind` order.
    pub const ALL: [Self; 6] = [
        Self::Lorenz,
        Self::Aizawa,
        Self::Thomas,
        Self::Halvorsen,
        Self::Dadras,
        Self::Rossler,
    ];

    pub const fn spec(self) -> &'static Spec {
        match self {
            Self::Lorenz => &LORENZ,
            Self::Aizawa => &AIZAWA,
            Self::Thomas => &THOMAS,
            Self::Halvorsen => &HALVORSEN,
            Self::Dadras => &DADRAS,
            Self::Rossler => &ROSSLER,
        }
    }

    /// The `switch` case in the shader's `deriv()`.
    pub const fn kind(self) -> u32 {
        match self {
            Self::Lorenz => 0,
            Self::Aizawa => 1,
            Self::Thomas => 2,
            Self::Halvorsen => 3,
            Self::Dadras => 4,
            Self::Rossler => 5,
        }
    }

    /// Case-insensitive lookup by name; `rossler` also matches `Rössler`.
    pub fn from_name(name: &str) -> Option<Self> {
        let wanted = slug(name);
        Self::ALL.into_iter().find(|a| a.slug() == wanted)
    }

    pub fn names() -> String {
        Self::ALL.map(Self::slug).join(", ")
    }

    /// The name as typed on the command line.
    pub fn slug(self) -> String {
        slug(self.spec().name)
    }
}

fn slug(name: &str) -> String {
    name.to_lowercase().replace('ö', "o")
}

#[cfg(test)]
impl Attractor {
    /// CPU copy of the shader's `deriv()`, in f64, so tests can check the constants.
    fn derivative(self, [x, y, z]: [f64; 3]) -> [f64; 3] {
        let c = self.spec().coeffs.map(f64::from);
        match self {
            Self::Lorenz => [c[0] * (y - x), x * (c[1] - z) - y, x * y - c[2] * z],
            Self::Aizawa => {
                let zb = z - c[1];
                [
                    zb * x - c[3] * y,
                    c[3] * x + zb * y,
                    c[2] + c[0] * z - z.powi(3) / 3.0 - (x * x + y * y) * (1.0 + c[4] * z)
                        + c[5] * z * x.powi(3),
                ]
            }
            Self::Thomas => [y.sin() - c[0] * x, z.sin() - c[0] * y, x.sin() - c[0] * z],
            Self::Halvorsen => [
                -c[0] * x - 4.0 * y - 4.0 * z - y * y,
                -c[0] * y - 4.0 * z - 4.0 * x - z * z,
                -c[0] * z - 4.0 * x - 4.0 * y - x * x,
            ],
            Self::Dadras => [
                y - c[0] * x + c[1] * y * z,
                c[2] * y - x * z + z,
                c[3] * x * y - c[4] * z,
            ],
            Self::Rossler => [-y - z, x + c[0] * y, c[1] + z * (x - c[2])],
        }
    }

    fn rk4(self, p: [f64; 3], h: f64) -> [f64; 3] {
        let add =
            |a: [f64; 3], b: [f64; 3], s: f64| [a[0] + b[0] * s, a[1] + b[1] * s, a[2] + b[2] * s];
        let k1 = self.derivative(p);
        let k2 = self.derivative(add(p, k1, h / 2.0));
        let k3 = self.derivative(add(p, k2, h / 2.0));
        let k4 = self.derivative(add(p, k3, h));
        let mut out = p;
        for i in 0..3 {
            out[i] += h / 6.0 * (k1[i] + 2.0 * k2[i] + 2.0 * k3[i] + k4[i]);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Integrates at the window's step size (60 fps, 4 substeps), from off-centre and from the
    /// ink-drop point, and checks that each attractor stays finite, inside the camera's framing, and does not collapse to a point.
    #[test]
    fn every_attractor_stays_in_frame() {
        for attractor in Attractor::ALL {
            let spec = attractor.spec();
            let h = f64::from(spec.rate) / 240.0;
            let centre = spec.center.map(f64::from);
            let off_centre = [
                centre[0] + 0.3 / f64::from(spec.scale),
                centre[1],
                centre[2],
            ];
            for start in [off_centre, spec.drop.map(f64::from)] {
                let mut p = start;
                let mut max_radius: f64 = 0.0;
                for step in 0..60_000 {
                    p = attractor.rk4(p, h);
                    assert!(p.iter().all(|v| v.is_finite()), "{} diverged", spec.name);
                    if step > 5_000 {
                        let r = (0..3)
                            .map(|i| ((p[i] - centre[i]) * f64::from(spec.scale)).powi(2))
                            .sum::<f64>()
                            .sqrt();
                        max_radius = max_radius.max(r);
                    }
                }
                // The shader respawns anything past radius 6; real orbits must stay well inside it.
                assert!(
                    max_radius < 3.0,
                    "{} would be culled: r = {max_radius:.2}",
                    spec.name
                );
                assert!(
                    max_radius > 0.5,
                    "{} collapsed: r = {max_radius:.2}",
                    spec.name
                );
            }
        }
    }

    /// `speed_ref` is the median speed on the attractor, measured over many trajectories. One
    /// long trajectory should agree roughly.
    #[test]
    fn speed_ref_is_near_the_median_speed() {
        for attractor in Attractor::ALL {
            let spec = attractor.spec();
            let h = f64::from(spec.rate) / 240.0;
            let mut p = spec.drop.map(f64::from);
            let mut speeds = Vec::new();
            for step in 0..200_000 {
                p = attractor.rk4(p, h);
                if step > 5_000 {
                    speeds.push(
                        attractor
                            .derivative(p)
                            .iter()
                            .map(|v| v * v)
                            .sum::<f64>()
                            .sqrt(),
                    );
                }
            }
            speeds.sort_by(f64::total_cmp);
            let ratio = speeds[speeds.len() / 2] / f64::from(spec.speed_ref);
            assert!(
                (0.85..1.15).contains(&ratio),
                "{}: ratio {ratio:.3}",
                spec.name
            );
        }
    }

    /// Aizawa has a stable equilibrium at (0, 0, -1.105) beside its chaotic attractor. Particles
    /// that start in its basin stop dead on one point; the shader recycles anything slower than
    /// `SETTLED_SPEED` (1e-3) times the median speed, so this must fall below that.
    #[test]
    fn aizawa_has_a_stable_point_the_shader_must_recycle() {
        let attractor = Attractor::Aizawa;
        let h = f64::from(attractor.spec().rate) / 240.0;
        let mut p = [0.05, -0.05, -1.2];
        for _ in 0..20_000 {
            p = attractor.rk4(p, h);
        }
        let [dx, dy, dz] = attractor.derivative(p);
        let speed = (dx * dx + dy * dy + dz * dz).sqrt();
        assert!(
            (p[2] + 1.105).abs() < 0.01 && p[0].abs() < 1e-3 && p[1].abs() < 1e-3,
            "ended at {p:?}"
        );
        assert!(
            speed < 1e-3 * f64::from(attractor.spec().speed_ref),
            "speed {speed}"
        );
    }

    #[test]
    fn kinds_follow_declaration_order() {
        for (i, attractor) in Attractor::ALL.into_iter().enumerate() {
            assert_eq!(attractor.kind() as usize, i);
        }
    }

    #[test]
    fn names_round_trip() {
        for attractor in Attractor::ALL {
            assert_eq!(Attractor::from_name(attractor.spec().name), Some(attractor));
        }
        assert_eq!(Attractor::from_name("ROSSLER"), Some(Attractor::Rossler));
        assert_eq!(Attractor::from_name("nope"), None);
    }
}
