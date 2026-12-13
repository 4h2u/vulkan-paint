//! Gradient tool: linear and radial color gradients painted with straight-alpha
//! source-over blending.
//!
//! * Linear: `t = clamp(dot(p - from, to - from) / |to - from|^2, 0, 1)`.
//! * Radial: `t = clamp(|p - from| / |to - from|, 0, 1)`.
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
    /// Distance from `from`, normalized by `|to - from|`.
    Radial,
}

impl GradientKind {
    pub const ALL: [Self; 2] = [Self::Linear, Self::Radial];

    pub const COUNT: usize = Self::ALL.len();

    pub const fn label(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::Radial => "Radial",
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
                let raw = match options.kind {
                    GradientKind::Linear => (dx * vector_x + dy * vector_y) / length_sq,
                    GradientKind::Radial => (dx * dx + dy * dy).sqrt() / length_sq.sqrt(),
                };
                raw.clamp(0.0, 1.0)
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
        assert_eq!(GradientKind::COUNT, 2);
        assert_eq!(GradientKind::default(), GradientKind::Linear);
        assert_eq!(GradientKind::Linear.label(), "Linear");
        assert_eq!(format!("{}", GradientKind::Radial), "Radial");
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
}
