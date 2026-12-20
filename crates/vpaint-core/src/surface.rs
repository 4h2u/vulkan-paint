use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{
    blend::{BlendMode, blend_over},
    color::Rgba8,
    geom::{Point, Rect, Size},
};

/// Resampling filter used by [`Surface::resampled`] and
/// [`crate::Document::resize_image`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResampleFilter {
    /// Copy the nearest source pixel (pixel-center mapping).
    #[default]
    Nearest,
    /// Bilinear interpolation in premultiplied-alpha space (no dark fringes).
    Bilinear,
}

impl ResampleFilter {
    pub const ALL: [Self; 2] = [Self::Nearest, Self::Bilinear];

    pub const COUNT: usize = Self::ALL.len();

    pub const fn label(self) -> &'static str {
        match self {
            Self::Nearest => "Nearest Neighbour",
            Self::Bilinear => "Bilinear",
        }
    }
}

impl std::fmt::Display for ResampleFilter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

static NEXT_SURFACE_IDENTITY: AtomicU64 = AtomicU64::new(1);

/// Exact cache revision for one pixel state: identity catches surface
/// replacement/reload; generation catches every public mutable pixel access.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SurfaceRevision {
    pub identity: u64,
    pub generation: u64,
}

/// A CPU RGBA8 pixel buffer with straight-alpha sRGB colors.
///
/// Zero-sized surfaces are valid (they simply contain no pixels) and every
/// operation is bounds-checked or clipped, so callers never have to special-case
/// degenerate documents.
#[derive(Clone, Debug)]
pub struct Surface {
    width: u32,
    height: u32,
    pixels: Arc<Vec<Rgba8>>,
    identity: u64,
    generation: u64,
}

impl PartialEq for Surface {
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width && self.height == other.height && self.pixels == other.pixels
    }
}

impl Eq for Surface {}

impl Surface {
    pub fn new(width: u32, height: u32, fill: Rgba8) -> Self {
        let len = (width as usize).saturating_mul(height as usize);
        Self {
            width,
            height,
            pixels: Arc::new(vec![fill; len]),
            identity: NEXT_SURFACE_IDENTITY.fetch_add(1, Ordering::Relaxed),
            generation: 0,
        }
    }

    pub fn transparent(width: u32, height: u32) -> Self {
        Self::new(width, height, Rgba8::TRANSPARENT)
    }

    pub fn from_pixels(width: u32, height: u32, pixels: Vec<Rgba8>) -> Option<Self> {
        let expected = (width as usize).checked_mul(height as usize)?;
        if pixels.len() != expected {
            return None;
        }
        Some(Self {
            width,
            height,
            pixels: Arc::new(pixels),
            identity: NEXT_SURFACE_IDENTITY.fetch_add(1, Ordering::Relaxed),
            generation: 0,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn size(&self) -> Size {
        Size::new(self.width, self.height)
    }

    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.width, self.height)
    }

    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub fn pixel_count(&self) -> usize {
        self.pixels.len()
    }

    pub fn revision(&self) -> SurfaceRevision {
        SurfaceRevision {
            identity: self.identity,
            generation: self.generation,
        }
    }

    fn mark_mutated(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    fn pixels_for_mutation(&mut self) -> &mut Vec<Rgba8> {
        if Arc::strong_count(&self.pixels) > 1 {
            self.identity = NEXT_SURFACE_IDENTITY.fetch_add(1, Ordering::Relaxed);
        }
        Arc::make_mut(&mut self.pixels)
    }

    pub fn shares_pixels_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.pixels, &other.pixels)
    }

    pub fn pixels(&self) -> &[Rgba8] {
        &self.pixels
    }

    pub fn pixels_mut(&mut self) -> &mut [Rgba8] {
        self.pixels_for_mutation();
        self.mark_mutated();
        Arc::make_mut(&mut self.pixels).as_mut_slice()
    }

    pub fn as_bytes(&self) -> &[u8] {
        // Rgba8 is repr(C) with four u8 fields, so this is a safe byte view.
        unsafe { std::slice::from_raw_parts(self.pixels.as_ptr().cast(), self.pixels.len() * 4) }
    }

    pub fn as_bytes_mut(&mut self) -> &mut [u8] {
        let len = self.pixels.len();
        let pointer = self.pixels_for_mutation().as_mut_ptr();
        self.mark_mutated();
        unsafe { std::slice::from_raw_parts_mut(pointer.cast(), len * 4) }
    }

    pub fn index(&self, p: Point) -> Option<usize> {
        if p.x < 0 || p.y < 0 || p.x >= self.width as i32 || p.y >= self.height as i32 {
            return None;
        }
        Some(p.y as usize * self.width as usize + p.x as usize)
    }

    pub fn get(&self, p: Point) -> Option<Rgba8> {
        self.index(p).map(|i| self.pixels[i])
    }

    pub fn set(&mut self, p: Point, color: Rgba8) -> bool {
        let Some(i) = self.index(p) else {
            return false;
        };
        self.pixels_for_mutation()[i] = color;
        self.mark_mutated();
        true
    }

    /// Replace every pixel (also clears a zero-sized surface to nothing).
    pub fn fill(&mut self, color: Rgba8) {
        self.pixels_for_mutation().fill(color);
        self.mark_mutated();
    }

    /// Clear to transparent.
    pub fn clear(&mut self) {
        self.pixels_for_mutation().fill(Rgba8::TRANSPARENT);
        self.mark_mutated();
    }

    pub fn fill_rect(&mut self, rect: Rect, color: Rgba8) {
        let Some(r) = rect.intersect(self.bounds()) else {
            return;
        };
        self.pixels_for_mutation();
        let width = self.width as usize;
        let pixels = Arc::make_mut(&mut self.pixels);
        for y in r.y..r.bottom() {
            for x in r.x..r.right() {
                pixels[y as usize * width + x as usize] = color;
            }
        }
        self.mark_mutated();
    }

    /// Source-over fill of `rect` with a blend mode and opacity, clipped to the
    /// surface bounds.
    pub fn fill_rect_blend(&mut self, rect: Rect, color: Rgba8, mode: BlendMode, opacity: f32) {
        let Some(r) = rect.intersect(self.bounds()) else {
            return;
        };
        for y in r.y..r.bottom() {
            for x in r.x..r.right() {
                let _ = self.blend_pixel(Point::new(x, y), color, mode, opacity);
            }
        }
    }

    pub fn blend_pixel(&mut self, p: Point, src: Rgba8, mode: BlendMode, opacity: f32) -> bool {
        let Some(i) = self.index(p) else {
            return false;
        };
        let old = self.pixels[i];
        self.pixels_for_mutation()[i] = blend_over(old, src, mode, opacity);
        self.mark_mutated();
        true
    }

    /// Copy `src` onto this surface at `at`, clipped to both surfaces. Unlike
    /// [`Self::blit`] this overwrites destination pixels instead of compositing.
    /// Returns the clipped destination rectangle, or `None` if nothing overlaps.
    pub fn copy_from(&mut self, src: &Surface, at: Point) -> Option<Rect> {
        let clip = Self::clip_destination(src, at, self.bounds())?;
        self.pixels_for_mutation();
        let width = self.width as usize;
        let destination = Arc::make_mut(&mut self.pixels);
        for y in clip.y..clip.bottom() {
            for x in clip.x..clip.right() {
                let src_p = Point::new(x.wrapping_sub(at.x), y.wrapping_sub(at.y));
                if let Some(si) = src.index(src_p) {
                    let di = y as usize * width + x as usize;
                    destination[di] = src.pixels[si];
                }
            }
        }
        self.mark_mutated();
        Some(clip)
    }

    /// Composite `src` onto this surface at `at` using `mode`/`opacity`, clipped
    /// to both surfaces. Returns the clipped destination rectangle.
    pub fn blit(
        &mut self,
        src: &Surface,
        at: Point,
        mode: BlendMode,
        opacity: f32,
    ) -> Option<Rect> {
        let clip = Self::clip_destination(src, at, self.bounds())?;
        self.pixels_for_mutation();
        let width = self.width as usize;
        let destination = Arc::make_mut(&mut self.pixels);
        for y in clip.y..clip.bottom() {
            for x in clip.x..clip.right() {
                let src_p = Point::new(x.wrapping_sub(at.x), y.wrapping_sub(at.y));
                if let Some(si) = src.index(src_p) {
                    let di = y as usize * width + x as usize;
                    destination[di] = blend_over(destination[di], src.pixels[si], mode, opacity);
                }
            }
        }
        self.mark_mutated();
        Some(clip)
    }

    /// Intersection of `src` placed at `at` with `dst_bounds`, using saturating
    /// rectangle math so extreme offsets cannot overflow.
    fn clip_destination(src: &Surface, at: Point, dst_bounds: Rect) -> Option<Rect> {
        if src.is_empty() || dst_bounds.is_empty() {
            return None;
        }
        Rect::new(at.x, at.y, src.width, src.height).intersect(dst_bounds)
    }

    /// Copy the intersection of `rect` and this surface into a new surface.
    /// Returns `None` when the rectangle does not intersect.
    pub fn cropped(&self, rect: Rect) -> Option<Surface> {
        let r = rect.intersect(self.bounds())?;
        let mut out = Surface::transparent(r.width, r.height);
        for y in 0..r.height {
            for x in 0..r.width {
                let src_p = Point::new(r.x + x as i32, r.y + y as i32);
                if let Some(i) = self.index(src_p) {
                    // Safe: index math is in bounds for the clipped rect.
                    if let Some(o) = out.index(Point::new(x as i32, y as i32)) {
                        Arc::make_mut(&mut out.pixels)[o] = self.pixels[i];
                    }
                }
            }
        }
        Some(out)
    }

    /// Nearest-neighbour scale to `width` x `height`. Zero dimensions produce a
    /// zero-sized surface; scaling up duplicates pixels deterministically.
    pub fn resized(&self, width: u32, height: u32) -> Surface {
        let mut out = Surface::transparent(width, height);
        if width == 0 || height == 0 || self.is_empty() {
            return out;
        }
        for y in 0..height {
            let sy = ((u64::from(y) * u64::from(self.height)) / u64::from(height))
                .min(u64::from(self.height - 1)) as u32;
            for x in 0..width {
                let sx = ((u64::from(x) * u64::from(self.width)) / u64::from(width))
                    .min(u64::from(self.width - 1)) as u32;
                let si = sy as usize * self.width as usize + sx as usize;
                let di = y as usize * width as usize + x as usize;
                Arc::make_mut(&mut out.pixels)[di] = self.pixels[si];
            }
        }
        out
    }

    /// In-place nearest-neighbour resize.
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == self.width && height == self.height {
            return;
        }
        *self = self.resized(width, height);
    }

    /// Resample to `width` x `height` with the selected filter.
    ///
    /// * `Nearest`: output pixel `(x, y)` copies source
    ///   `(floor((x + 0.5) * src_w / dst_w), floor((y + 0.5) * src_h / dst_h))`,
    ///   clamped to the source bounds (pixel-center mapping).
    /// * `Bilinear`: sample position `(x + 0.5) * src_w / dst_w - 0.5` (same for
    ///   y), clamped to `[0, src-1]`, then blend the four surrounding pixels.
    ///   Interpolation happens in **premultiplied alpha** space and the result is
    ///   converted back to straight alpha, so transparent pixels do not bleed
    ///   dark fringes.
    ///
    /// Same-size resampling is a byte-exact clone. Zero destination dimensions
    /// yield a zero-sized surface; an empty source yields transparent output.
    pub fn resampled(&self, width: u32, height: u32, filter: ResampleFilter) -> Surface {
        if width == self.width && height == self.height {
            return self.clone();
        }
        let mut out = Surface::transparent(width, height);
        if width == 0 || height == 0 || self.is_empty() {
            return out;
        }
        let scale_x = f64::from(self.width) / f64::from(width);
        let scale_y = f64::from(self.height) / f64::from(height);
        match filter {
            ResampleFilter::Nearest => {
                let x_map: Vec<usize> = (0..width)
                    .map(|x| {
                        ((((f64::from(x) + 0.5) * scale_x).floor() as u32).min(self.width - 1))
                            as usize
                    })
                    .collect();
                let destination = Arc::make_mut(&mut out.pixels);
                for y in 0..height {
                    let sy = (((f64::from(y) + 0.5) * scale_y).floor() as u32).min(self.height - 1);
                    let source = &self.pixels[sy as usize * self.width as usize
                        ..(sy as usize + 1) * self.width as usize];
                    let start = y as usize * width as usize;
                    for (x, slot) in destination[start..start + width as usize]
                        .iter_mut()
                        .enumerate()
                    {
                        *slot = source[x_map[x]];
                    }
                }
            }
            ResampleFilter::Bilinear => {
                for y in 0..height {
                    let (y0, y1, ty) = bilinear_weights(y, scale_y, self.height);
                    for x in 0..width {
                        let (x0, x1, tx) = bilinear_weights(x, scale_x, self.width);
                        let p00 = self.pixel_at(x0, y0).to_premultiplied();
                        let p10 = self.pixel_at(x1, y0).to_premultiplied();
                        let p01 = self.pixel_at(x0, y1).to_premultiplied();
                        let p11 = self.pixel_at(x1, y1).to_premultiplied();
                        let mut mixed = [0.0f32; 4];
                        for (channel, slot) in mixed.iter_mut().enumerate() {
                            let top = p00[channel] + (p10[channel] - p00[channel]) * tx;
                            let bottom = p01[channel] + (p11[channel] - p01[channel]) * tx;
                            *slot = top + (bottom - top) * ty;
                        }
                        let di = y as usize * width as usize + x as usize;
                        Arc::make_mut(&mut out.pixels)[di] = Rgba8::from_premultiplied(mixed);
                    }
                }
            }
        }
        out
    }

    /// Raw pixel at in-bounds integer coordinates; caller guarantees bounds.
    #[inline]
    fn pixel_at(&self, x: u32, y: u32) -> Rgba8 {
        self.pixels[y as usize * self.width as usize + x as usize]
    }

    /// Rotate 90 degrees clockwise (dimensions swap).
    pub fn rotated_90_cw(&self) -> Surface {
        let mut out = Surface::transparent(self.height, self.width);
        for nx in 0..self.height {
            for ny in 0..self.width {
                let si = (self.height - 1 - nx) as usize * self.width as usize + ny as usize;
                Arc::make_mut(&mut out.pixels)[ny as usize * self.height as usize + nx as usize] =
                    self.pixels[si];
            }
        }
        out
    }

    /// Rotate 90 degrees counter-clockwise (dimensions swap).
    pub fn rotated_90_ccw(&self) -> Surface {
        let mut out = Surface::transparent(self.height, self.width);
        for nx in 0..self.height {
            for ny in 0..self.width {
                let si = nx as usize * self.width as usize + (self.width - 1 - ny) as usize;
                Arc::make_mut(&mut out.pixels)[ny as usize * self.height as usize + nx as usize] =
                    self.pixels[si];
            }
        }
        out
    }

    /// Mirror left/right (dimensions unchanged).
    pub fn flipped_horizontal(&self) -> Surface {
        let mut out = Surface::transparent(self.width, self.height);
        for y in 0..self.height {
            for x in 0..self.width {
                let si = y as usize * self.width as usize + (self.width - 1 - x) as usize;
                Arc::make_mut(&mut out.pixels)[y as usize * self.width as usize + x as usize] =
                    self.pixels[si];
            }
        }
        out
    }

    /// Mirror top/bottom (dimensions unchanged).
    pub fn flipped_vertical(&self) -> Surface {
        let mut out = Surface::transparent(self.width, self.height);
        for y in 0..self.height {
            for x in 0..self.width {
                let si = (self.height - 1 - y) as usize * self.width as usize + x as usize;
                Arc::make_mut(&mut out.pixels)[y as usize * self.width as usize + x as usize] =
                    self.pixels[si];
            }
        }
        out
    }

    pub fn to_rgba_bytes(&self) -> Vec<u8> {
        self.as_bytes().to_vec()
    }
}

/// Bilinear tap coordinates and interpolation weight for one axis.
///
/// Maps output index `x` to source coordinate `(x + 0.5) * scale - 0.5`,
/// clamped to `[0, src_len - 1]`, and returns the two neighbouring indices and
/// the weight of the upper neighbour.
#[inline]
fn bilinear_weights(x: u32, scale: f64, src_len: u32) -> (u32, u32, f32) {
    let position = (f64::from(x) + 0.5) * scale - 0.5;
    let position = position.clamp(0.0, f64::from(src_len - 1));
    let lower = position.floor() as u32;
    let upper = (lower + 1).min(src_len - 1);
    (lower, upper, (position - f64::from(lower)) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern() -> Surface {
        let mut s = Surface::transparent(2, 2);
        s.set(Point::new(0, 0), Rgba8::RED);
        s.set(Point::new(1, 0), Rgba8::GREEN);
        s.set(Point::new(0, 1), Rgba8::BLUE);
        s.set(Point::new(1, 1), Rgba8::WHITE);
        s
    }

    #[test]
    fn revisions_track_mutation_and_replacement_without_value_equality_changes() {
        let mut surface = Surface::new(1, 1, Rgba8::RED);
        let original = surface.revision();
        assert_eq!(surface, Surface::new(1, 1, Rgba8::RED));
        assert_eq!(surface.pixels()[0], Rgba8::RED);
        assert_eq!(surface.revision(), original);
        assert_eq!(surface.clone().revision(), original);
        surface.pixels_mut()[0] = Rgba8::BLUE;
        assert_eq!(surface.revision().identity, original.identity);
        assert_ne!(surface.revision().generation, original.generation);
        let replaced = Surface::new(1, 1, Rgba8::BLUE);
        assert_eq!(replaced, surface);
        assert_ne!(replaced.revision().identity, surface.revision().identity);
        let mut cow = Surface::new(1, 1, Rgba8::RED);
        let snapshot = cow.clone();
        assert!(cow.shares_pixels_with(&snapshot));
        cow.set(Point::ZERO, Rgba8::BLUE);
        assert!(!cow.shares_pixels_with(&snapshot));
        assert_eq!(snapshot.pixels()[0], Rgba8::RED);
        assert_ne!(cow.revision().identity, snapshot.revision().identity);
    }

    #[test]
    fn surface_roundtrip_and_fill() {
        let mut s = Surface::transparent(4, 3);
        s.fill(Rgba8::WHITE);
        assert_eq!(s.get(Point::new(0, 0)), Some(Rgba8::WHITE));
        assert_eq!(s.as_bytes().len(), 4 * 3 * 4);
        assert_eq!(
            s.cropped(Rect::new(1, 1, 2, 2)).unwrap().size(),
            Size::new(2, 2)
        );
        assert_eq!(s.pixel_count(), 12);
        s.clear();
        assert_eq!(s.get(Point::new(3, 2)), Some(Rgba8::TRANSPARENT));
    }

    #[test]
    fn zero_sized_surfaces_do_not_panic() {
        let mut empty = Surface::transparent(0, 0);
        assert!(empty.is_empty());
        assert_eq!(empty.pixel_count(), 0);
        assert!(empty.get(Point::new(0, 0)).is_none());
        assert!(!empty.set(Point::new(0, 0), Rgba8::WHITE));
        assert!(!empty.blend_pixel(Point::new(0, 0), Rgba8::WHITE, BlendMode::Normal, 1.0));
        empty.fill(Rgba8::WHITE);
        empty.clear();
        empty.fill_rect(Rect::new(-10, -10, 20, 20), Rgba8::BLACK);
        empty.fill_rect_blend(
            Rect::new(0, 0, 20, 20),
            Rgba8::BLACK,
            BlendMode::Normal,
            1.0,
        );
        assert!(empty.cropped(Rect::new(0, 0, 1, 1)).is_none());
        assert!(empty.resized(3, 3).get(Point::new(0, 0)).is_some());
        assert_eq!(
            Surface::from_pixels(0, 0, vec![]).map(|s| s.size()),
            Some(Size::new(0, 0))
        );
        assert!(Surface::from_pixels(0, 0, vec![Rgba8::WHITE]).is_none());
        assert!(Surface::from_pixels(2, 2, vec![Rgba8::WHITE; 3]).is_none());
        assert_eq!(Surface::new(0, 5, Rgba8::WHITE).pixel_count(), 0);
    }

    #[test]
    fn resize_uses_nearest_neighbour_and_preserves_colors() {
        let s = pattern();
        let big = s.resized(4, 4);
        assert_eq!(big.size(), Size::new(4, 4));
        assert_eq!(big.get(Point::new(0, 0)), Some(Rgba8::RED));
        assert_eq!(big.get(Point::new(1, 1)), Some(Rgba8::RED));
        assert_eq!(big.get(Point::new(2, 0)), Some(Rgba8::GREEN));
        assert_eq!(big.get(Point::new(3, 1)), Some(Rgba8::GREEN));
        assert_eq!(big.get(Point::new(0, 2)), Some(Rgba8::BLUE));
        assert_eq!(big.get(Point::new(3, 3)), Some(Rgba8::WHITE));

        let small = s.resized(1, 1);
        assert_eq!(small.get(Point::new(0, 0)), Some(Rgba8::RED));

        let mut in_place = pattern();
        in_place.resize(4, 4);
        assert_eq!(in_place, big);
        in_place.resize(0, 0);
        assert!(in_place.is_empty());
    }

    #[test]
    fn blit_clips_at_positive_and_negative_offsets() {
        let src = Surface::new(3, 3, Rgba8::WHITE);
        let mut dst = Surface::transparent(4, 4);
        let clip = dst.blit(&src, Point::new(2, 2), BlendMode::Normal, 1.0);
        assert_eq!(clip, Some(Rect::new(2, 2, 2, 2)));
        assert_eq!(dst.get(Point::new(2, 2)), Some(Rgba8::WHITE));
        assert_eq!(dst.get(Point::new(1, 1)), Some(Rgba8::TRANSPARENT));
        assert_eq!(dst.get(Point::new(0, 0)), Some(Rgba8::TRANSPARENT));

        let mut dst = Surface::transparent(4, 4);
        let clip = dst.blit(&src, Point::new(-1, -1), BlendMode::Normal, 1.0);
        assert_eq!(clip, Some(Rect::new(0, 0, 2, 2)));
        assert_eq!(dst.get(Point::new(0, 0)), Some(Rgba8::WHITE));

        // Fully outside: no work, no panic.
        assert!(
            dst.blit(&src, Point::new(100, 100), BlendMode::Normal, 1.0)
                .is_none()
        );
        assert!(
            dst.blit(
                &Surface::transparent(0, 0),
                Point::ZERO,
                BlendMode::Normal,
                1.0
            )
            .is_none()
        );
        assert!(dst.copy_from(&src, Point::new(-100, -100)).is_none());
    }

    #[test]
    fn blit_composites_while_copy_from_overwrites() {
        let src = Surface::new(2, 2, Rgba8::BLACK);
        let mut dst = Surface::new(2, 2, Rgba8::WHITE);
        dst.blit(&src, Point::ZERO, BlendMode::Normal, 0.5);
        // 50 % black over white -> mid grey.
        let mid = dst.get(Point::new(0, 0)).unwrap();
        assert!((127..=129).contains(&mid.r), "got {mid:?}");
        assert_eq!(mid.a, 255);

        dst.copy_from(&src, Point::ZERO);
        assert_eq!(dst.get(Point::new(0, 0)), Some(Rgba8::BLACK));
    }

    #[test]
    fn fill_rect_clips_and_blend_pixel_checks_bounds() {
        let mut s = Surface::transparent(4, 4);
        s.fill_rect(Rect::new(-2, -2, 4, 4), Rgba8::RED);
        assert_eq!(s.get(Point::new(0, 0)), Some(Rgba8::RED));
        assert_eq!(s.get(Point::new(1, 1)), Some(Rgba8::RED));
        assert_eq!(s.get(Point::new(2, 2)), Some(Rgba8::TRANSPARENT));

        s.fill_rect_blend(Rect::new(0, 0, 4, 4), Rgba8::WHITE, BlendMode::Normal, 1.0);
        assert_eq!(s.get(Point::new(0, 0)), Some(Rgba8::WHITE));
        // Empty rectangle is a no-op (and must not panic).
        s.fill_rect(Rect::new(0, 0, 0, 0), Rgba8::BLACK);
        s.fill_rect_blend(Rect::new(0, 0, 0, 0), Rgba8::BLACK, BlendMode::Normal, 1.0);
        assert!(!s.blend_pixel(Point::new(9, 9), Rgba8::BLACK, BlendMode::Normal, 1.0));
    }

    #[test]
    fn as_bytes_tracks_pixels() {
        let mut s = Surface::transparent(1, 1);
        s.set(Point::new(0, 0), Rgba8::new(1, 2, 3, 4));
        assert_eq!(s.as_bytes(), &[1, 2, 3, 4]);
        s.as_bytes_mut()[0] = 9;
        assert_eq!(s.get(Point::new(0, 0)), Some(Rgba8::new(9, 2, 3, 4)));
        assert_eq!(s.to_rgba_bytes(), vec![9, 2, 3, 4]);
    }
    // -----------------------------------------------------------------------
    // Resampling, rotation and flipping
    // -----------------------------------------------------------------------

    #[test]
    fn resample_same_size_is_byte_exact_for_every_filter() {
        let source = pattern();
        for filter in ResampleFilter::ALL {
            assert_eq!(source.resampled(2, 2, filter), source, "filter {filter:?}");
        }
        assert_eq!(ResampleFilter::default(), ResampleFilter::Nearest);
        assert_eq!(ResampleFilter::COUNT, 2);
        assert_eq!(format!("{}", ResampleFilter::Bilinear), "Bilinear");
    }

    #[test]
    fn nearest_resample_uses_pixel_center_mapping() {
        let source = pattern();
        let big = source.resampled(4, 4, ResampleFilter::Nearest);
        assert_eq!(big.size(), Size::new(4, 4));
        assert_eq!(big.get(Point::new(0, 0)), Some(Rgba8::RED));
        assert_eq!(big.get(Point::new(1, 1)), Some(Rgba8::RED));
        assert_eq!(big.get(Point::new(2, 0)), Some(Rgba8::GREEN));
        assert_eq!(big.get(Point::new(3, 1)), Some(Rgba8::GREEN));
        assert_eq!(big.get(Point::new(0, 2)), Some(Rgba8::BLUE));
        assert_eq!(big.get(Point::new(3, 3)), Some(Rgba8::WHITE));

        // 2 -> 4: [A, B] becomes [A, A, B, B].
        let row = Surface::from_pixels(2, 1, vec![Rgba8::RED, Rgba8::GREEN]).unwrap();
        let up = row.resampled(4, 1, ResampleFilter::Nearest);
        assert_eq!(
            up.pixels(),
            &[Rgba8::RED, Rgba8::RED, Rgba8::GREEN, Rgba8::GREEN]
        );

        // 4 -> 2 nearest picks the pixel centers (indices 1 and 3).
        let wide = Surface::from_pixels(
            4,
            1,
            vec![
                Rgba8::opaque(0, 0, 0),
                Rgba8::opaque(1, 0, 0),
                Rgba8::opaque(2, 0, 0),
                Rgba8::opaque(3, 0, 0),
            ],
        )
        .unwrap();
        let down = wide.resampled(2, 1, ResampleFilter::Nearest);
        assert_eq!(
            down.pixels(),
            &[Rgba8::opaque(1, 0, 0), Rgba8::opaque(3, 0, 0)]
        );
    }

    #[test]
    fn bilinear_resample_hits_expected_gradient_values() {
        // 2 -> 4 bilinear: sample positions -0.25, 0.25, 0.75, 1.25 (clamped).
        let row = Surface::from_pixels(2, 1, vec![Rgba8::BLACK, Rgba8::WHITE]).unwrap();
        let up = row.resampled(4, 1, ResampleFilter::Bilinear);
        let values: Vec<u8> = up.pixels().iter().map(|p| p.r).collect();
        assert_eq!(values, vec![0, 64, 191, 255]);
        for pixel in up.pixels() {
            assert_eq!(pixel.a, 255);
            assert_eq!((pixel.r, pixel.g, pixel.b), (pixel.r, pixel.r, pixel.r));
        }

        // Same mapping vertically.
        let column = Surface::from_pixels(1, 2, vec![Rgba8::BLACK, Rgba8::WHITE]).unwrap();
        let up = column.resampled(1, 4, ResampleFilter::Bilinear);
        let values: Vec<u8> = up.pixels().iter().map(|p| p.r).collect();
        assert_eq!(values, vec![0, 64, 191, 255]);
    }

    #[test]
    fn bilinear_resample_is_premultiplied_for_alpha() {
        // Transparent black next to opaque white: interpolating straight RGB
        // would darken the edge, premultiplied interpolation must not.
        let row = Surface::from_pixels(2, 1, vec![Rgba8::TRANSPARENT, Rgba8::WHITE]).unwrap();
        let up = row.resampled(4, 1, ResampleFilter::Bilinear);
        let alphas: Vec<u8> = up.pixels().iter().map(|p| p.a).collect();
        assert_eq!(alphas, vec![0, 64, 191, 255]);
        for pixel in up.pixels().iter().filter(|p| p.a > 0) {
            assert_eq!((pixel.r, pixel.g, pixel.b), (255, 255, 255));
        }
    }

    #[test]
    fn bilinear_resample_2d_blends_four_neighbours() {
        // 2x2 -> 4x4 samples at (1,1): position 0.25 on both axes.
        let big = pattern().resampled(4, 4, ResampleFilter::Bilinear);
        let centre = big.get(Point::new(1, 1)).unwrap();
        // Weights: RED .5625, GREEN .1875, BLUE .1875, WHITE .0625.
        assert!((159..=160).contains(&centre.r), "got {centre:?}");
        assert!((63..=64).contains(&centre.g), "got {centre:?}");
        assert!((63..=64).contains(&centre.b), "got {centre:?}");
        assert_eq!(centre.a, 255);
        // Edges replicate: the outermost output pixel equals the corner sample.
        assert_eq!(big.get(Point::new(0, 0)), Some(Rgba8::RED));
    }

    #[test]
    fn resample_zero_sizes_and_empty_sources() {
        let source = pattern();
        assert_eq!(
            source.resampled(0, 0, ResampleFilter::Nearest).size(),
            Size::new(0, 0)
        );
        assert_eq!(
            source
                .resampled(0, 5, ResampleFilter::Bilinear)
                .pixel_count(),
            0
        );
        let empty = Surface::transparent(0, 0);
        let out = empty.resampled(3, 3, ResampleFilter::Bilinear);
        assert_eq!(out.size(), Size::new(3, 3));
        assert!(out.pixels().iter().all(|p| p.a == 0));
        let empty_row = Surface::transparent(0, 4);
        assert_eq!(
            empty_row.resampled(2, 2, ResampleFilter::Nearest).size(),
            Size::new(2, 2)
        );
    }

    #[test]
    fn rotation_90_cw_maps_pixels_and_swaps_dimensions() {
        let mut source = Surface::transparent(2, 3);
        // Distinct, position-encoded colours.
        for y in 0..3 {
            for x in 0..2 {
                source.set(Point::new(x, y), Rgba8::opaque((x * 10 + y) as u8, 0, 0));
            }
        }
        let cw = source.rotated_90_cw();
        assert_eq!(cw.size(), Size::new(3, 2));
        // old (0,0) -> new (h-1, 0) = (2, 0); old (1,2) -> new (0, 1).
        assert_eq!(cw.get(Point::new(2, 0)), source.get(Point::new(0, 0)));
        assert_eq!(cw.get(Point::new(0, 1)), source.get(Point::new(1, 2)));
        assert_eq!(
            source
                .rotated_90_cw()
                .rotated_90_cw()
                .rotated_90_cw()
                .rotated_90_cw(),
            source,
            "4x CW is identity"
        );
        assert_eq!(cw.rotated_90_ccw(), source, "CCW undoes CW");
        assert_eq!(source.rotated_90_ccw().size(), Size::new(3, 2));
    }

    #[test]
    fn rotation_of_degenerate_surfaces_does_not_panic() {
        let empty = Surface::transparent(0, 0);
        assert_eq!(empty.rotated_90_cw().size(), Size::new(0, 0));
        let row = Surface::transparent(0, 4);
        assert_eq!(row.rotated_90_cw().size(), Size::new(4, 0));
        assert!(row.rotated_90_cw().pixels().is_empty());
        let single = Surface::new(1, 1, Rgba8::WHITE);
        assert_eq!(single.rotated_90_cw(), single);
        assert_eq!(single.rotated_90_ccw(), single);
    }

    #[test]
    fn flips_mirror_pixels_and_keep_dimensions() {
        let source = pattern();
        let h = source.flipped_horizontal();
        assert_eq!(h.size(), source.size());
        assert_eq!(h.get(Point::new(0, 0)), Some(Rgba8::GREEN));
        assert_eq!(h.get(Point::new(1, 0)), Some(Rgba8::RED));
        assert_eq!(h.get(Point::new(0, 1)), Some(Rgba8::WHITE));
        assert_eq!(h.get(Point::new(1, 1)), Some(Rgba8::BLUE));

        let v = source.flipped_vertical();
        assert_eq!(v.get(Point::new(0, 0)), Some(Rgba8::BLUE));
        assert_eq!(v.get(Point::new(1, 0)), Some(Rgba8::WHITE));
        assert_eq!(v.get(Point::new(0, 1)), Some(Rgba8::RED));
        assert_eq!(v.get(Point::new(1, 1)), Some(Rgba8::GREEN));

        assert_eq!(h.flipped_horizontal(), source);
        assert_eq!(v.flipped_vertical(), source);
        assert_eq!(
            source.flipped_horizontal().flipped_vertical(),
            source.rotated_90_cw().rotated_90_cw()
        );
    }
}
