//! Colour palettes: `a + b * cos(tau * (c * t + d))`, after Inigo Quilez's cosine palettes.
//! `t` is a particle's normalised speed, so slow regions and fast sweeps differ in colour.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Palette {
    /// Blue at rest, violet, then peach and gold at speed.
    #[default]
    Nebula,
    /// Black-body: deep red to orange to pale yellow.
    Ember,
    /// Violet at rest, through teal, to bright green.
    Aurora,
    /// Deep blue to white.
    Ice,
}

impl Palette {
    pub const ALL: [Self; 4] = [Self::Nebula, Self::Ember, Self::Aurora, Self::Ice];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Nebula => "Nebula",
            Self::Ember => "Ember",
            Self::Aurora => "Aurora",
            Self::Ice => "Ice",
        }
    }

    /// `[a, b, c, d]`, each an RGB triple.
    pub const fn coeffs(self) -> [[f32; 3]; 4] {
        match self {
            Self::Nebula => [
                [0.5, 0.3, 0.5],
                [0.5, 0.4, 0.5],
                [0.5, 0.5, 0.8],
                [0.5, 0.5, 0.76],
            ],
            Self::Ember => [
                [0.5, 0.4, 0.2],
                [0.5, 0.4, 0.25],
                [0.5, 0.5, 0.5],
                [0.6, 0.5, 0.5],
            ],
            Self::Aurora => [
                [0.35, 0.5, 0.6],
                [0.25, 0.5, 0.3],
                [0.5, 0.5, 0.6],
                [0.0, 0.5, 0.0],
            ],
            Self::Ice => [
                [0.45, 0.55, 0.75],
                [0.45, 0.45, 0.25],
                [0.5, 0.5, 0.5],
                [0.5, 0.5, 0.5],
            ],
        }
    }

    #[must_use]
    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|p| *p == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|p| p.name().eq_ignore_ascii_case(name))
    }

    pub fn names() -> String {
        Self::ALL.map(|p| p.name().to_lowercase()).join(", ")
    }

    /// The palette evaluated on the CPU, for the swatches in the control panel.
    pub fn sample(self, t: f32) -> [f32; 3] {
        let [a, b, c, d] = self.coeffs();
        std::array::from_fn(|i| {
            (a[i] + b[i] * (std::f32::consts::TAU * (c[i] * t + d[i])).cos()).clamp(0.0, 1.0)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luma([r, g, b]: [f32; 3]) -> f32 {
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// Fast particles should read brighter than slow ones in every palette.
    #[test]
    fn fast_end_is_brighter_than_slow_end() {
        for palette in Palette::ALL {
            assert!(
                luma(palette.sample(0.75)) > luma(palette.sample(0.1)),
                "{} gets darker with speed",
                palette.name()
            );
        }
    }

    #[test]
    fn next_cycles_through_all() {
        let mut p = Palette::default();
        for _ in 0..Palette::ALL.len() {
            p = p.next();
        }
        assert_eq!(p, Palette::default());
        assert_eq!(Palette::from_name("ember"), Some(Palette::Ember));
    }
}
