//! Gradient tool: seven gradient shapes painted with straight-alpha source-over
//! blending.
//!
//! With `v = to - from`, `len = |v|`, `d = p - from` (pixel centers) and
//! `conical = (atan2(dy, dx) - atan2(vy, vx)).rem_euclid(2*pi) / (2*pi)`,
//! `radial = |d| / len`:
//!
//! * Linear: `t = clamp(dot(d, v) / len^2, 0, 1)`.
//! * LinearReflected: `t = clamp(|dot(d, v)| / len^2, 0, 1)`.
//! * Diamond: `t = clamp((|dx| + |dy|) / len, 0, 1)`.
//! * Radial: `t = clamp(|d| / len, 0, 1)`.
//! * Conical: `t = clamp(conical, 0, 1)`.
//! * SpiralClockwise: `t = clamp((conical + radial).rem_euclid(1), 0, 1)`.
//! * SpiralAnticlockwise: `t = clamp((conical - radial).rem_euclid(1), 0, 1)`.
//!
//! * Colors are interpolated per channel in straight RGBA space
//!   ([`Rgba8::lerp`]); `from == to` fills the surface with `start`.
//! * The optional selection coverage multiplies the source alpha, so partially
//!   selected pixels receive partially transparent gradient paint.
//! * Painting is clipped to the surface; zero-sized surfaces are no-ops.
//!
//! Pixel centers are `(x + 0.5, y + 0.5)`, matching the line/shape helpers; the
//! `from`/`to` points address pixel centers as well.

use serde::{Deserialize, Serialize};

use crate::{blend::BlendMode, color::Rgba8, geom::Point, selection::Selection, surface::Surface};

/// Gradient shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradientKind {
    /// Projection along the `from -> to` axis.
    #[default]
    Linear,
    /// Absolute projection along the `from -> to` axis (mirrored at the middle).
    LinearReflected,
    /// Manhattan distance from `from` in axes of the gradient direction.
    Diamond,
    /// Distance from `from`, normalized by `|to - from|`.
    Radial,
    /// Angle around `from`, rotated by the gradient direction.
    Conical,
    /// Conical angle plus radial distance (clockwise spiral).
    SpiralClockwise,
    /// Conical angle minus radial distance (anticlockwise spiral).
    SpiralAnticlockwise,
}

impl GradientKind {
    pub const ALL: [Self; 7] = [
        Self::Linear,
        Self::LinearReflected,
        Self::Diamond,
        Self::Radial,
        Self::Conical,
        Self::SpiralClockwise,
        Self::SpiralAnticlockwise,
    ];

    pub const COUNT: usize = Self::ALL.len();

    pub const fn label(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::LinearReflected => "Linear Reflected",
            Self::Diamond => "Diamond",
            Self::Radial => "Radial",
            Self::Conical => "Conical",
            Self::SpiralClockwise => "Spiral Clockwise",
            Self::SpiralAnticlockwise => "Spiral Anticlockwise",
        }
    }
}

impl std::fmt::Display for GradientKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

/// Gradient parameters: shape and the two endpoint colors.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GradientOptions {
    pub kind: GradientKind,
    pub start: Rgba8,
    pub end: Rgba8,
}

impl Default for GradientOptions {
    fn default() -> Self {
        Self {
            kind: GradientKind::Linear,
            start: Rgba8::BLACK,
            end: Rgba8::WHITE,
        }
    }
}

impl GradientOptions {
    pub const fn new(kind: GradientKind, start: Rgba8, end: Rgba8) -> Self {
        Self { kind, start, end }
    }
}

/// Gradient parameter `t` for one pixel, following the contract formulas.
///
/// `len_sq = vx^2 + vy^2` (already checked `> f32::EPSILON`), `len = sqrt(len_sq)`.
fn gradient_t(kind: GradientKind, dx: f32, dy: f32, vx: f32, vy: f32, len_sq: f32) -> f32 {
    let raw = match kind {
        GradientKind::Linear => (dx * vx + dy * vy) / len_sq,
        GradientKind::LinearReflected => (dx * vx + dy * vy).abs() / len_sq,
        GradientKind::Diamond => (dx.abs() + dy.abs()) / len_sq.sqrt(),
        GradientKind::Radial => (dx * dx + dy * dy).sqrt() / len_sq.sqrt(),
        GradientKind::Conical => {
            (dy.atan2(dx) - vy.atan2(vx)).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU
        }
        GradientKind::SpiralClockwise | GradientKind::SpiralAnticlockwise => {
            let radial = (dx * dx + dy * dy).sqrt() / len_sq.sqrt();
            let conical = (dy.atan2(dx) - vy.atan2(vx)).rem_euclid(std::f32::consts::TAU)
                / std::f32::consts::TAU;
            match kind {
                GradientKind::SpiralClockwise => (conical + radial).rem_euclid(1.0),
                GradientKind::SpiralAnticlockwise => (conical - radial).rem_euclid(1.0),
                _ => unreachable!(),
            }
        }
    };
    raw.clamp(0.0, 1.0)
}

/// Paint a gradient from `from` to `to` with `options`.
///
/// The gradient is composited with [`BlendMode::Normal`] (straight alpha) over
/// the existing surface content. Selection coverage scales the source alpha:
/// `coverage = 0` leaves the pixel untouched, `coverage = 255` paints the full
/// (possibly alpha-interpolated) gradient color.
pub fn paint_gradient(
    surface: &mut Surface,
    selection: Option<&Selection>,
    from: Point,
    to: Point,
    options: GradientOptions,
) {
    if surface.is_empty() {
        return;
    }
    // Cast before subtracting: `to.x - from.x` would overflow for extreme
    // coordinates (`i32::MIN..=i32::MAX`), panicking in debug builds.
    let vector_x = to.x as f32 - from.x as f32;
    let vector_y = to.y as f32 - from.y as f32;
    let length_sq = vector_x * vector_x + vector_y * vector_y;
    let width = surface.width();
    let height = surface.height();
    for y in 0..height {
        for x in 0..width {
            // Pixel centers: both the pixel and the point coordinates are
            // center-based, so the 0.5 offsets cancel out.
            let dx = x as f32 - from.x as f32;
            let dy = y as f32 - from.y as f32;
            let t = if length_sq <= f32::EPSILON {
                // `from == to`: fill with the start color.
                0.0
            } else {
                gradient_t(options.kind, dx, dy, vector_x, vector_y, length_sq)
            };
            let color = options.start.lerp(options.end, t);
            let coverage = selection.map_or(1.0, |mask| {
                f32::from(mask.coverage(Point::new(x as i32, y as i32))) / 255.0
            });
            if coverage <= 0.0 || color.a == 0 {
                continue;
            }
            let _ = surface.blend_pixel(
                Point::new(x as i32, y as i32),
                color.scaled_alpha(coverage),
                BlendMode::Normal,
                1.0,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Rect;

    fn gradient(start: Rgba8, end: Rgba8, kind: GradientKind) -> GradientOptions {
        GradientOptions::new(kind, start, end)
    }

    fn alpha_at(surface: &Surface, x: i32, y: i32) -> u8 {
        surface.get(Point::new(x, y)).map_or(0, |p| p.a)
    }

    #[test]
    fn gradient_metadata_and_serde() {
        assert_eq!(GradientKind::ALL.len(), GradientKind::COUNT);
        assert_eq!(GradientKind::COUNT, 7);
        assert_eq!(GradientKind::default(), GradientKind::Linear);
        // Stable order and labels.
        assert_eq!(
            GradientKind::ALL,
            [
                GradientKind::Linear,
                GradientKind::LinearReflected,
                GradientKind::Diamond,
                GradientKind::Radial,
                GradientKind::Conical,
                GradientKind::SpiralClockwise,
                GradientKind::SpiralAnticlockwise
            ]
        );
        let labels: Vec<&str> = GradientKind::ALL.iter().map(|kind| kind.label()).collect();
        assert_eq!(
            labels,
            vec![
                "Linear",
                "Linear Reflected",
                "Diamond",
                "Radial",
                "Conical",
                "Spiral Clockwise",
                "Spiral Anticlockwise"
            ]
        );
        assert_eq!(format!("{}", GradientKind::Radial), "Radial");
        // Serde names are stable and the old `linear`/`radial` values still parse.
        let expected_serde = [
            ("linear", GradientKind::Linear),
            ("linear_reflected", GradientKind::LinearReflected),
            ("diamond", GradientKind::Diamond),
            ("radial", GradientKind::Radial),
            ("conical", GradientKind::Conical),
            ("spiral_clockwise", GradientKind::SpiralClockwise),
            ("spiral_anticlockwise", GradientKind::SpiralAnticlockwise),
        ];
        for (name, kind) in expected_serde {
            assert_eq!(serde_json::to_string(&kind).unwrap(), format!("\"{name}\""));
            assert_eq!(
                serde_json::from_str::<GradientKind>(&format!("\"{name}\"")).unwrap(),
                kind
            );
        }
        for kind in GradientKind::ALL {
            let json = serde_json::to_string(&kind).unwrap();
            assert_eq!(serde_json::from_str::<GradientKind>(&json).unwrap(), kind);
        }
        assert_eq!(
            serde_json::to_string(&GradientOptions::default()).unwrap(),
            "{\"kind\":\"linear\",\"start\":{\"r\":0,\"g\":0,\"b\":0,\"a\":255},\
             \"end\":{\"r\":255,\"g\":255,\"b\":255,\"a\":255}}"
        );
        let options = GradientOptions::new(GradientKind::Radial, Rgba8::RED, Rgba8::BLUE);
        let json = serde_json::to_string(&options).unwrap();
        assert_eq!(
            serde_json::from_str::<GradientOptions>(&json).unwrap(),
            options
        );
    }

    #[test]
    fn linear_gradient_interpolates_along_the_axis() {
        let mut surface = Surface::transparent(5, 1);
        paint_gradient(
            &mut surface,
            None,
            Point::new(0, 0),
            Point::new(4, 0),
            gradient(Rgba8::BLACK, Rgba8::WHITE, GradientKind::Linear),
        );
        let values: Vec<u8> = surface.pixels().iter().map(|p| p.r).collect();
        assert_eq!(values, vec![0, 64, 128, 191, 255]);
        for pixel in surface.pixels() {
            assert_eq!(pixel.a, 255);
            assert_eq!((pixel.r, pixel.g, pixel.b), (pixel.r, pixel.r, pixel.r));
        }
    }

    #[test]
    fn linear_gradient_clamps_outside_the_endpoints() {
        let mut surface = Surface::transparent(5, 1);
        paint_gradient(
            &mut surface,
            None,
            Point::new(2, 0),
            Point::new(3, 0),
            gradient(
                Rgba8::opaque(10, 20, 30),
                Rgba8::opaque(200, 100, 50),
                GradientKind::Linear,
            ),
        );
        let values: Vec<[u8; 3]> = surface.pixels().iter().map(|p| [p.r, p.g, p.b]).collect();
        assert_eq!(values[0], [10, 20, 30], "left of `from` clamps to start");
        assert_eq!(values[1], [10, 20, 30]);
        assert_eq!(values[2], [10, 20, 30]);
        assert_eq!(values[3], [200, 100, 50], "at `to` is the end color");
        assert_eq!(values[4], [200, 100, 50], "right of `to` clamps to end");
    }

    #[test]
    fn linear_gradient_projects_diagonally() {
        let mut surface = Surface::transparent(5, 5);
        paint_gradient(
            &mut surface,
            None,
            Point::new(0, 0),
            Point::new(4, 4),
            gradient(Rgba8::BLACK, Rgba8::WHITE, GradientKind::Linear),
        );
        assert_eq!(surface.get(Point::new(0, 0)).unwrap().r, 0);
        assert_eq!(alpha_at(&surface, 4, 4), 255);
        let mid = surface.get(Point::new(2, 2)).unwrap();
        assert!((127..=128).contains(&mid.r), "diagonal midpoint {mid:?}");
        // Pixels on the same perpendicular line share the value.
        assert_eq!(
            surface.get(Point::new(1, 3)).unwrap().r,
            surface.get(Point::new(3, 1)).unwrap().r
        );
    }

    #[test]
    fn radial_gradient_uses_distance_from_the_start() {
        let mut surface = Surface::transparent(5, 1);
        paint_gradient(
            &mut surface,
            None,
            Point::new(2, 0),
            Point::new(4, 0),
            gradient(Rgba8::BLACK, Rgba8::WHITE, GradientKind::Radial),
        );
        let values: Vec<u8> = surface.pixels().iter().map(|p| p.r).collect();
        // |x - 2| / 2: 1, 0.5, 0, 0.5, 1 -> end, mid, start, mid, end.
        assert_eq!(values, vec![255, 128, 0, 128, 255]);
        assert_eq!(alpha_at(&surface, 4, 0), 255);

        // Beyond the end radius everything clamps to the end color.
        let mut surface = Surface::transparent(5, 5);
        paint_gradient(
            &mut surface,
            None,
            Point::new(2, 2),
            Point::new(3, 2),
            gradient(Rgba8::BLACK, Rgba8::WHITE, GradientKind::Radial),
        );
        assert_eq!(surface.get(Point::new(0, 0)).unwrap().r, 255);
        assert_eq!(surface.get(Point::new(2, 2)).unwrap().r, 0);
    }

    #[test]
    fn zero_length_gradient_fills_with_the_start_color() {
        let mut surface = Surface::transparent(3, 2);
        paint_gradient(
            &mut surface,
            None,
            Point::new(1, 1),
            Point::new(1, 1),
            gradient(
                Rgba8::opaque(12, 34, 56),
                Rgba8::WHITE,
                GradientKind::Linear,
            ),
        );
        for pixel in surface.pixels() {
            assert_eq!(*pixel, Rgba8::opaque(12, 34, 56));
        }
        // Radial behaves the same for a zero-length axis.
        let mut surface = Surface::transparent(2, 2);
        paint_gradient(
            &mut surface,
            None,
            Point::new(0, 0),
            Point::new(0, 0),
            gradient(Rgba8::RED, Rgba8::BLUE, GradientKind::Radial),
        );
        assert!(surface.pixels().iter().all(|p| *p == Rgba8::RED));
    }

    #[test]
    fn gradient_interpolates_alpha_linearly() {
        let mut surface = Surface::transparent(5, 1);
        paint_gradient(
            &mut surface,
            None,
            Point::new(0, 0),
            Point::new(4, 0),
            gradient(
                Rgba8::new(255, 0, 0, 0),
                Rgba8::new(255, 0, 0, 255),
                GradientKind::Linear,
            ),
        );
        let alphas: Vec<u8> = surface.pixels().iter().map(|p| p.a).collect();
        assert_eq!(alphas, vec![0, 64, 128, 191, 255]);
        // Pixels with alpha > 0 keep the interpolated RGB.
        for pixel in surface.pixels().iter().filter(|p| p.a > 0) {
            assert_eq!((pixel.r, pixel.g, pixel.b), (255, 0, 0));
        }
    }

    #[test]
    fn selection_coverage_multiplies_the_gradient_alpha() {
        let mut surface = Surface::transparent(4, 1);
        let selection = Selection::rectangle(4, 1, Rect::new(0, 0, 2, 1));
        paint_gradient(
            &mut surface,
            Some(&selection),
            Point::new(0, 0),
            Point::new(0, 0),
            gradient(Rgba8::WHITE, Rgba8::WHITE, GradientKind::Linear),
        );
        assert_eq!(alpha_at(&surface, 0, 0), 255);
        assert_eq!(alpha_at(&surface, 1, 0), 255);
        assert_eq!(alpha_at(&surface, 2, 0), 0, "outside selection untouched");
        assert_eq!(alpha_at(&surface, 3, 0), 0);

        // Fractional coverage scales the alpha (128/255 of opaque white).
        let mut surface = Surface::transparent(1, 1);
        let mut selection = Selection::empty(1, 1);
        assert!(selection.set_coverage(Point::new(0, 0), 128));
        paint_gradient(
            &mut surface,
            Some(&selection),
            Point::new(0, 0),
            Point::new(0, 0),
            gradient(Rgba8::WHITE, Rgba8::WHITE, GradientKind::Linear),
        );
        let alpha = alpha_at(&surface, 0, 0);
        assert!((127..=129).contains(&alpha), "coverage alpha {alpha}");
    }

    #[test]
    fn gradient_composites_over_existing_pixels_with_straight_alpha() {
        // Opaque gradient over an opaque destination replaces it.
        let mut surface = Surface::new(2, 1, Rgba8::RED);
        paint_gradient(
            &mut surface,
            None,
            Point::new(0, 0),
            Point::new(0, 0),
            gradient(Rgba8::BLUE, Rgba8::BLUE, GradientKind::Linear),
        );
        assert_eq!(surface.pixels(), &[Rgba8::BLUE, Rgba8::BLUE]);

        // Semi-transparent source blends source-over.
        let mut surface = Surface::new(1, 1, Rgba8::BLACK);
        paint_gradient(
            &mut surface,
            None,
            Point::new(0, 0),
            Point::new(0, 0),
            gradient(
                Rgba8::new(255, 255, 255, 128),
                Rgba8::new(255, 255, 255, 128),
                GradientKind::Linear,
            ),
        );
        let pixel = surface.get(Point::new(0, 0)).unwrap();
        assert!(
            (126..=129).contains(&pixel.r),
            "50 % white over black {pixel:?}"
        );
        assert_eq!(pixel.a, 255, "opaque destination stays opaque");
    }

    #[test]
    fn gradient_is_clipped_and_safe_on_empty_surfaces() {
        let mut empty = Surface::transparent(0, 0);
        paint_gradient(
            &mut empty,
            None,
            Point::new(0, 0),
            Point::new(2, 2),
            GradientOptions::default(),
        );
        assert!(empty.pixels().is_empty());

        // Both endpoints far outside the surface: everything clamps to one end.
        let mut surface = Surface::transparent(2, 2);
        paint_gradient(
            &mut surface,
            None,
            Point::new(-100, -100),
            Point::new(-50, -50),
            gradient(Rgba8::BLACK, Rgba8::WHITE, GradientKind::Linear),
        );
        assert!(surface.pixels().iter().all(|p| *p == Rgba8::WHITE));
    }
    #[test]
    fn gradient_handles_extreme_coordinates_without_overflow() {
        // Regression: the axis vector must be computed in f32, not via i32
        // subtraction (which overflows for i32::MIN..=i32::MAX).
        for kind in GradientKind::ALL {
            let mut surface = Surface::transparent(4, 4);
            paint_gradient(
                &mut surface,
                None,
                Point::new(i32::MIN, i32::MIN),
                Point::new(i32::MAX, i32::MAX),
                gradient(Rgba8::BLACK, Rgba8::WHITE, kind),
            );
            assert!(
                surface.pixels().iter().any(|pixel| pixel.a > 0),
                "{kind:?} must paint something instead of panicking"
            );
            // A single-axis extreme range works as well.
            let mut surface = Surface::transparent(4, 4);
            paint_gradient(
                &mut surface,
                None,
                Point::new(i32::MIN, 2),
                Point::new(i32::MAX, 2),
                gradient(Rgba8::BLACK, Rgba8::WHITE, kind),
            );
            assert!(surface.pixels().iter().any(|pixel| pixel.a > 0));
        }
    }

    // -----------------------------------------------------------------------
    // Seven gradient kinds
    // -----------------------------------------------------------------------

    /// `gradient_t` with `v = (4, 0)`, so `len = 4`, `len_sq = 16`.
    fn t_horizontal(kind: GradientKind, dx: f32, dy: f32) -> f32 {
        gradient_t(kind, dx, dy, 4.0, 0.0, 16.0)
    }

    #[test]
    fn gradient_t_formulas_at_reference_points() {
        let approx = |actual: f32, expected: f32| {
            assert!((actual - expected).abs() < 1e-6, "t {actual} != {expected}");
        };
        // Linear: projection, clamped.
        approx(t_horizontal(GradientKind::Linear, 2.0, 0.0), 0.5);
        approx(t_horizontal(GradientKind::Linear, 0.0, 3.0), 0.0);
        approx(t_horizontal(GradientKind::Linear, -1.0, 0.0), 0.0);
        approx(t_horizontal(GradientKind::Linear, 6.0, 0.0), 1.0);
        // LinearReflected: |projection|.
        approx(t_horizontal(GradientKind::LinearReflected, -2.0, 0.0), 0.5);
        approx(t_horizontal(GradientKind::LinearReflected, 2.0, 0.0), 0.5);
        approx(t_horizontal(GradientKind::LinearReflected, 6.0, 0.0), 1.0);
        // Diamond: (|dx| + |dy|) / len.
        approx(t_horizontal(GradientKind::Diamond, 1.0, 1.0), 0.5);
        approx(t_horizontal(GradientKind::Diamond, -1.0, 1.0), 0.5);
        approx(t_horizontal(GradientKind::Diamond, 2.0, 2.0), 1.0);
        // Radial: |d| / len, clamped.
        approx(t_horizontal(GradientKind::Radial, 2.0, 0.0), 0.5);
        approx(t_horizontal(GradientKind::Radial, 0.0, -2.0), 0.5);
        approx(t_horizontal(GradientKind::Radial, 3.0, 4.0), 1.0);
        // Conical: angle difference / 2pi (v points along +x = angle 0).
        approx(t_horizontal(GradientKind::Conical, 0.0, 1.0), 0.25);
        approx(t_horizontal(GradientKind::Conical, -1.0, 0.0), 0.5);
        approx(t_horizontal(GradientKind::Conical, 0.0, -1.0), 0.75);
        approx(t_horizontal(GradientKind::Conical, 1.0, 0.0), 0.0);
        // Spirals: (conical +/- radial) rem_euclid 1.
        approx(t_horizontal(GradientKind::SpiralClockwise, 0.0, 2.0), 0.75);
        approx(t_horizontal(GradientKind::SpiralClockwise, 2.0, 0.0), 0.5);
        approx(t_horizontal(GradientKind::SpiralClockwise, -2.0, 0.0), 0.0);
        approx(
            t_horizontal(GradientKind::SpiralAnticlockwise, 0.0, 2.0),
            0.75,
        );
        approx(
            t_horizontal(GradientKind::SpiralAnticlockwise, 2.0, 0.0),
            0.5,
        );
        approx(
            t_horizontal(GradientKind::SpiralAnticlockwise, -2.0, 0.0),
            0.0,
        );
        // Angled point: conical 0.125, radial sqrt(8)/4.
        let radial = 8.0f32.sqrt() / 4.0;
        approx(
            t_horizontal(GradientKind::SpiralClockwise, 2.0, 2.0),
            (0.125 + radial).rem_euclid(1.0),
        );
        approx(
            t_horizontal(GradientKind::SpiralAnticlockwise, 2.0, 2.0),
            (0.125 - radial).rem_euclid(1.0),
        );
        // All kinds clamp their output into 0..=1 for extreme offsets.
        for kind in GradientKind::ALL {
            for (dx, dy) in [(0.0, 0.0), (-1e6, 3.0), (1e6, -1e6)] {
                let t = t_horizontal(kind, dx, dy);
                assert!((0.0..=1.0).contains(&t), "{kind:?} t {t} at ({dx},{dy})");
            }
        }
    }

    #[test]
    fn gradient_t_symmetry_rotation_and_spiral_relation() {
        let approx = |actual: f32, expected: f32| {
            assert!((actual - expected).abs() < 1e-5, "t {actual} != {expected}");
        };
        // Reflected linear is symmetric around the midpoint.
        for (dx, dy) in [(0.0f32, 0.0f32), (1.5, 2.0), (-3.0, 0.5), (2.0, -4.0)] {
            approx(
                t_horizontal(GradientKind::LinearReflected, dx, dy),
                t_horizontal(GradientKind::LinearReflected, -dx, -dy),
            );
        }
        // Rotating the gradient direction by 90 degrees shifts the conical
        // parameter by -0.25 (atan2(0,4) = pi/2).
        let rotated =
            |kind: GradientKind, dx: f32, dy: f32| gradient_t(kind, dx, dy, 0.0, 4.0, 16.0);
        for (dx, dy) in [(1.0f32, 0.0f32), (0.0, 1.0), (-1.0, 1.0)] {
            approx(
                t_horizontal(GradientKind::Conical, dx, dy),
                (rotated(GradientKind::Conical, dx, dy) + 0.25).rem_euclid(1.0),
            );
        }
        // CW + CCW = 2 * conical (mod 1).
        for (dx, dy) in [(1.0f32, 2.0f32), (3.0, -1.0), (-2.0, -2.0)] {
            let cw = t_horizontal(GradientKind::SpiralClockwise, dx, dy);
            let ccw = t_horizontal(GradientKind::SpiralAnticlockwise, dx, dy);
            let conical = t_horizontal(GradientKind::Conical, dx, dy);
            approx((cw + ccw).rem_euclid(1.0), (2.0 * conical).rem_euclid(1.0));
            assert!((cw - ccw).abs() > 1e-6, "spirals differ at ({dx},{dy})");
        }
    }

    #[test]
    fn every_gradient_kind_paints_and_starts_at_the_start_color() {
        let from = Point::new(4, 4);
        let to = Point::new(8, 4);
        let mut distinct = std::collections::HashSet::new();
        for kind in GradientKind::ALL {
            let mut surface = Surface::transparent(9, 9);
            paint_gradient(
                &mut surface,
                None,
                from,
                to,
                gradient(Rgba8::BLACK, Rgba8::WHITE, kind),
            );
            // The `from` pixel has t=0 for every kind -> start color.
            assert_eq!(
                surface.get(from).unwrap(),
                Rgba8::BLACK,
                "{kind:?} starts at the start color"
            );
            // Opaque endpoints -> alpha 255 everywhere painted.
            assert!(
                surface.pixels().iter().filter(|p| p.a > 0).count() > 4,
                "{kind:?} paints"
            );
            assert!(surface.pixels().iter().all(|p| p.a == 0 || p.a == 255));
            distinct.insert(surface.pixels().iter().map(|p| p.r).collect::<Vec<u8>>());
        }
        // The kinds produce genuinely different gradients.
        assert_eq!(distinct.len(), GradientKind::COUNT);
        // LinearReflected depends on |dot|, so it is symmetric around `from`.
        let mut reflected = Surface::transparent(9, 9);
        paint_gradient(
            &mut reflected,
            None,
            from,
            to,
            gradient(Rgba8::BLACK, Rgba8::WHITE, GradientKind::LinearReflected),
        );
        for offset in 1..=3 {
            assert_eq!(
                reflected.get(Point::new(4 - offset, 4)),
                reflected.get(Point::new(4 + offset, 4)),
                "reflected symmetry offset {offset}"
            );
        }
        // Rotating the direction rotates the conical gradient.
        let mut rotated = Surface::transparent(9, 9);
        paint_gradient(
            &mut rotated,
            None,
            Point::new(4, 4),
            Point::new(4, 8),
            gradient(Rgba8::BLACK, Rgba8::WHITE, GradientKind::Conical),
        );
        let mut original = Surface::transparent(9, 9);
        paint_gradient(
            &mut original,
            None,
            from,
            to,
            gradient(Rgba8::BLACK, Rgba8::WHITE, GradientKind::Conical),
        );
        assert_ne!(rotated, original);
    }

    #[test]
    fn gradient_from_equals_to_fills_with_the_start_color() {
        for kind in GradientKind::ALL {
            let mut surface = Surface::transparent(4, 3);
            paint_gradient(
                &mut surface,
                None,
                Point::new(2, 1),
                Point::new(2, 1),
                gradient(Rgba8::opaque(10, 20, 30), Rgba8::opaque(200, 100, 50), kind),
            );
            for pixel in surface.pixels() {
                assert_eq!(*pixel, Rgba8::opaque(10, 20, 30), "{kind:?}");
            }
        }
    }

    #[test]
    fn gradient_selection_scales_alpha_and_zero_sizes_are_safe() {
        let mut surface = Surface::transparent(5, 1);
        let mut selection = Selection::empty(5, 1);
        assert!(selection.set_coverage(Point::new(1, 0), 128));
        assert!(selection.set_coverage(Point::new(2, 0), 255));
        paint_gradient(
            &mut surface,
            Some(&selection),
            Point::new(0, 0),
            Point::new(4, 0),
            gradient(Rgba8::WHITE, Rgba8::WHITE, GradientKind::Linear),
        );
        assert_eq!(alpha_at(&surface, 0, 0), 0, "unselected pixel untouched");
        assert_eq!(alpha_at(&surface, 1, 0), 128, "128 coverage scales alpha");
        assert_eq!(alpha_at(&surface, 2, 0), 255);
        // Zero-sized surfaces never panic for any kind.
        for kind in GradientKind::ALL {
            let mut empty = Surface::transparent(0, 0);
            paint_gradient(
                &mut empty,
                None,
                Point::new(0, 0),
                Point::new(1, 1),
                gradient(Rgba8::BLACK, Rgba8::WHITE, kind),
            );
            assert!(empty.pixels().is_empty());
        }
    }
}
