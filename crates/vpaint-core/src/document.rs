use serde::{Deserialize, Serialize};

use crate::{
    blend::{BlendMode, blend_over},
    color::Rgba8,
    geom::{Point, Rect, Size},
    layer::{Layer, LayerId},
    selection::Selection,
    surface::{ResampleFilter, Surface},
};

/// Hard upper bound for document/image dimensions (`vpaint-io` enforces the
/// same value when loading and saving).
pub const MAX_IMAGE_DIMENSION: u32 = 16384;

/// Alignment of the existing canvas inside a new canvas size.
///
/// Used by [`Document::resize_canvas_anchored`]: the anchor decides where the old
/// pixels are kept when the canvas grows (transparent border on the other sides)
/// or which pixels are cropped when it shrinks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CanvasAnchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    #[default]
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl CanvasAnchor {
    /// Row-major order: top row, middle row, bottom row.
    pub const ALL: [Self; 9] = [
        Self::TopLeft,
        Self::Top,
        Self::TopRight,
        Self::Left,
        Self::Center,
        Self::Right,
        Self::BottomLeft,
        Self::Bottom,
        Self::BottomRight,
    ];

    pub const COUNT: usize = Self::ALL.len();

    pub const fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "Top Left",
            Self::Top => "Top",
            Self::TopRight => "Top Right",
            Self::Left => "Left",
            Self::Center => "Center",
            Self::Right => "Right",
            Self::BottomLeft => "Bottom Left",
            Self::Bottom => "Bottom",
            Self::BottomRight => "Bottom Right",
        }
    }

    /// Offset of the old pixel `(0, 0)` inside the new canvas.
    ///
    /// Growing pads with transparency on the opposite side; shrinking keeps the
    /// matching part. Center uses Euclidean division, i.e. an odd size delta
    /// keeps `floor` of it on the top/left side.
    pub fn offset(self, old_width: u32, old_height: u32, new_width: u32, new_height: u32) -> Point {
        let dx = i64::from(new_width) - i64::from(old_width);
        let dy = i64::from(new_height) - i64::from(old_height);
        let horizontal = match self {
            Self::TopLeft | Self::Left | Self::BottomLeft => 0,
            Self::Top | Self::Center | Self::Bottom => dx.div_euclid(2),
            Self::TopRight | Self::Right | Self::BottomRight => dx,
        };
        let vertical = match self {
            Self::TopLeft | Self::Top | Self::TopRight => 0,
            Self::Left | Self::Center | Self::Right => dy.div_euclid(2),
            Self::BottomLeft | Self::Bottom | Self::BottomRight => dy,
        };
        Point::new(horizontal as i32, vertical as i32)
    }
}

impl std::fmt::Display for CanvasAnchor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

/// Normalize an arbitrary rotation into `[0, 360)`; NaN and infinities become 0.
fn normalize_degrees(degrees: f32) -> f32 {
    if !degrees.is_finite() {
        return 0.0;
    }
    let mut normalized = degrees % 360.0;
    if normalized < 0.0 {
        normalized += 360.0;
    }
    normalized
}

/// Output canvas size for a free rotation, expanding to the rotated bounding box
/// and clamping to `[1, MAX_IMAGE_DIMENSION]`.
///
/// Multiples of 90 return the exact swapped/unchanged dimensions; every other
/// angle uses `ceil(|w cos| + |h sin|)` x `ceil(|w sin| + |h cos|)`.
pub fn rotated_canvas_size(width: u32, height: u32, degrees: f32) -> (u32, u32) {
    let degrees = normalize_degrees(degrees);
    let width = width.clamp(1, MAX_IMAGE_DIMENSION);
    let height = height.clamp(1, MAX_IMAGE_DIMENSION);
    if degrees == 90.0 || degrees == 270.0 {
        return (height, width);
    }
    if degrees == 0.0 || degrees == 180.0 {
        return (width, height);
    }
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (sin, cos) = (sin.abs(), cos.abs());
    let w = width as f32;
    let h = height as f32;
    let expanded_width = (w * cos + h * sin).ceil() as u32;
    let expanded_height = (w * sin + h * cos).ceil() as u32;
    (
        expanded_width.clamp(1, MAX_IMAGE_DIMENSION),
        expanded_height.clamp(1, MAX_IMAGE_DIMENSION),
    )
}

/// Bilinear sample of `source` at continuous pixel-index coordinates, returning
/// transparent for samples outside the surface.
fn sample_bilinear_transparent(source: &Surface, x: f32, y: f32) -> Rgba8 {
    let x0 = x.floor();
    let y0 = y.floor();
    let tx = x - x0;
    let ty = y - y0;
    let x0 = x0 as i64;
    let y0 = y0 as i64;
    let width = i64::from(source.width());
    let height = i64::from(source.height());
    let fetch = |px: i64, py: i64| -> [f32; 4] {
        if px < 0 || py < 0 || px >= width || py >= height {
            [0.0; 4]
        } else {
            source
                .get(Point::new(px as i32, py as i32))
                .expect("in-bounds sample")
                .to_premultiplied()
        }
    };
    let p00 = fetch(x0, y0);
    let p10 = fetch(x0 + 1, y0);
    let p01 = fetch(x0, y0 + 1);
    let p11 = fetch(x0 + 1, y0 + 1);
    let mut mixed = [0.0f32; 4];
    for (channel, slot) in mixed.iter_mut().enumerate() {
        let top = p00[channel] + (p10[channel] - p00[channel]) * tx;
        let bottom = p01[channel] + (p11[channel] - p01[channel]) * tx;
        *slot = top + (bottom - top) * ty;
    }
    Rgba8::from_premultiplied(mixed)
}

/// Rotate a surface clockwise by `degrees` around its centre into a new
/// `out_width` x `out_height` surface (inverse mapping, premultiplied bilinear).
fn rotate_surface_bilinear(
    source: &Surface,
    degrees: f32,
    out_width: u32,
    out_height: u32,
) -> Surface {
    let mut out = Surface::transparent(out_width, out_height);
    if source.is_empty() || out_width == 0 || out_height == 0 {
        return out;
    }
    let (sin, cos) = degrees.to_radians().sin_cos();
    let source_center_x = source.width() as f32 / 2.0;
    let source_center_y = source.height() as f32 / 2.0;
    let target_center_x = out_width as f32 / 2.0;
    let target_center_y = out_height as f32 / 2.0;
    for y in 0..out_height {
        for x in 0..out_width {
            let u = x as f32 + 0.5 - target_center_x;
            let v = y as f32 + 0.5 - target_center_y;
            // Inverse of the clockwise rotation.
            let source_u = cos * u + sin * v;
            let source_v = -sin * u + cos * v;
            let sample_x = source_u + source_center_x - 0.5;
            let sample_y = source_v + source_center_y - 0.5;
            let pixel = sample_bilinear_transparent(source, sample_x, sample_y);
            let position = y as usize * out_width as usize + x as usize;
            out.pixels_mut()[position] = pixel;
        }
    }
    out
}

/// A layered image document. The CPU copy is the source of truth for undo/redo
/// and saving; the GPU compositor only consumes it.
///
/// All layers are expected to match the document size. The compositor is
/// nevertheless defensive: a layer whose surface has a different size is
/// zipped against the document surface instead of panicking.
#[derive(Clone, Debug)]
pub struct Document {
    width: u32,
    height: u32,
    layers: Vec<Layer>,
    active_layer: usize,
    selection: Option<Selection>,
    next_layer_id: LayerId,
    pub name: String,
}

/// Immutable deep copy of a [`Document`]. The history stack stores these; layer
/// surfaces are cloned, so snapshots are independent of later edits.
#[derive(Clone, Debug)]
pub struct DocumentSnapshot {
    pub width: u32,
    pub height: u32,
    pub layers: Vec<Layer>,
    pub active_layer: usize,
    pub selection: Option<Selection>,
    pub next_layer_id: LayerId,
    pub name: String,
}

impl Document {
    pub fn new(width: u32, height: u32) -> Self {
        let width = width.max(1);
        let height = height.max(1);
        let background = Layer::new(1, "Background", Surface::new(width, height, Rgba8::WHITE));
        Self {
            width,
            height,
            layers: vec![background],
            active_layer: 0,
            selection: None,
            next_layer_id: 2,
            name: "Untitled".into(),
        }
    }

    pub fn from_surface(surface: Surface, name: impl Into<String>) -> Self {
        let width = surface.width();
        let height = surface.height();
        let layer = Layer::new(1, "Background", surface);
        Self {
            width,
            height,
            layers: vec![layer],
            active_layer: 0,
            selection: None,
            next_layer_id: 2,
            name: name.into(),
        }
    }

    /// Build a document from already composited layer surfaces. All layers must
    /// match the document size; returns `None` otherwise.
    pub fn from_layers(
        width: u32,
        height: u32,
        name: impl Into<String>,
        layers: Vec<Layer>,
    ) -> Option<Self> {
        if width == 0 || height == 0 || layers.is_empty() {
            return None;
        }
        if layers
            .iter()
            .any(|l| l.surface.width() != width || l.surface.height() != height)
        {
            return None;
        }
        let next_layer_id = layers.iter().map(|l| l.id).max().unwrap_or(0) + 1;
        let active_layer = layers.len() - 1;
        Some(Self {
            width,
            height,
            layers,
            active_layer,
            selection: None,
            next_layer_id,
            name: name.into(),
        })
    }

    pub fn replace_layers(&mut self, layers: Vec<Layer>) -> bool {
        if layers.is_empty()
            || layers
                .iter()
                .any(|l| l.surface.width() != self.width || l.surface.height() != self.height)
        {
            return false;
        }
        self.layers = layers;
        self.active_layer = self.layers.len() - 1;
        self.next_layer_id = self.layers.iter().map(|l| l.id).max().unwrap_or(0) + 1;
        self.selection = None;
        true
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

    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    pub fn layers_mut(&mut self) -> &mut [Layer] {
        &mut self.layers
    }

    pub fn layer_count(&self) -> usize {
        self.layers.len()
    }

    pub fn layer(&self, index: usize) -> Option<&Layer> {
        self.layers.get(index)
    }

    pub fn layer_mut(&mut self, index: usize) -> Option<&mut Layer> {
        self.layers.get_mut(index)
    }

    pub fn active_index(&self) -> usize {
        self.active_layer
    }

    pub fn set_active_index(&mut self, index: usize) {
        if index < self.layers.len() {
            self.active_layer = index;
        }
    }

    pub fn active_layer(&self) -> &Layer {
        &self.layers[self.active_layer]
    }

    pub fn active_layer_mut(&mut self) -> &mut Layer {
        &mut self.layers[self.active_layer]
    }

    pub fn selection(&self) -> Option<&Selection> {
        self.selection.as_ref()
    }

    pub fn has_selection(&self) -> bool {
        self.selection.is_some()
    }

    pub fn set_selection(&mut self, selection: Option<Selection>) {
        self.selection = selection;
    }

    pub fn clear_selection(&mut self) {
        self.selection = None;
    }

    /// Select the whole document.
    pub fn select_all(&mut self) {
        self.selection = Some(Selection::full(self.width, self.height));
    }

    /// Clear the selection (there is no separate "empty mask" state).
    pub fn select_none(&mut self) {
        self.selection = None;
    }

    pub fn select_rect(&mut self, rect: Rect) {
        self.selection = Some(Selection::rectangle(self.width, self.height, rect));
    }

    pub fn select_ellipse(&mut self, rect: Rect) {
        self.selection = Some(Selection::ellipse(self.width, self.height, rect));
    }

    /// Lasso selection from a polygon in document coordinates.
    pub fn select_polygon(&mut self, points: &[Point]) {
        self.selection = Some(Selection::from_polygon(self.width, self.height, points));
    }

    pub fn add_layer(&mut self, name: impl Into<String>) -> usize {
        let id = self.next_layer_id;
        self.next_layer_id += 1;
        self.layers.push(Layer::new(
            id,
            name,
            Surface::transparent(self.width, self.height),
        ));
        self.active_layer = self.layers.len() - 1;
        self.active_layer
    }

    pub fn remove_layer(&mut self, index: usize) -> bool {
        if self.layers.len() <= 1 || index >= self.layers.len() {
            return false;
        }
        self.layers.remove(index);
        self.active_layer = self.active_layer.min(self.layers.len() - 1);
        true
    }

    pub fn move_layer(&mut self, from: usize, to: usize) -> bool {
        if from >= self.layers.len() || to >= self.layers.len() || from == to {
            return false;
        }
        let layer = self.layers.remove(from);
        self.layers.insert(to, layer);
        self.active_layer = to;
        true
    }

    /// Insert a deep copy of `index` directly above it. The active layer is left
    /// unchanged; callers that want to edit the copy should call
    /// [`Self::set_active_index`] with the returned index.
    pub fn duplicate_layer(&mut self, index: usize) -> Option<usize> {
        let mut layer = self.layers.get(index)?.clone();
        layer.id = self.next_layer_id;
        self.next_layer_id += 1;
        layer.name = format!("{} copy", layer.name);
        self.layers.insert(index + 1, layer);
        Some(index + 1)
    }

    /// Flatten all visible layers into a single `Rgba8` surface using the CPU
    /// blend reference. Hidden layers are ignored, exactly as in [`Self::composite`].
    pub fn composite(&self) -> Surface {
        let mut out = Surface::transparent(self.width, self.height);
        let destination = out.pixels_mut();
        for layer in &self.layers {
            if !layer.visible || layer.opacity <= 0.0 {
                continue;
            }
            // `zip` truncates if a layer surface has an unexpected size, so a
            // malformed layer can never panic the compositor.
            for (dst, src) in destination.iter_mut().zip(layer.surface.pixels()) {
                *dst = blend_over(*dst, *src, layer.blend_mode, layer.opacity);
            }
        }
        out
    }

    /// Replace all layers with a single flattened background layer.
    pub fn flatten(&mut self) {
        let composite = self.composite();
        self.layers = vec![Layer::new(1, "Background", composite)];
        self.active_layer = 0;
        self.next_layer_id = 2;
    }

    /// Fill `rect` on the active layer, clipped to the active selection.
    ///
    /// Paint always composites with [`BlendMode::Normal`]; the layer's blend
    /// mode only applies when the layer is composited into the document, not
    /// when pixels are painted into it.
    pub fn fill_area(&mut self, rect: Rect, color: Rgba8) -> bool {
        let Some(layer) = self.layers.get_mut(self.active_layer) else {
            return false;
        };
        let Some(r) = rect.intersect(layer.surface.bounds()) else {
            return false;
        };
        match self.selection.as_ref() {
            None => layer.surface.fill_rect(r, color),
            Some(sel) => {
                for y in r.y..r.bottom() {
                    for x in r.x..r.right() {
                        let coverage = f32::from(sel.coverage(Point::new(x, y))) / 255.0;
                        if coverage <= 0.0 {
                            continue;
                        }
                        let _ = layer.surface.blend_pixel(
                            Point::new(x, y),
                            color,
                            BlendMode::Normal,
                            coverage,
                        );
                    }
                }
            }
        }
        true
    }

    /// Paint the active layer with a brush stroke, clipped by the active
    /// selection. Returns the dirty rectangle if anything changed.
    pub fn paint_stroke(
        &mut self,
        color: Rgba8,
        settings: &crate::brush::BrushSettings,
        kind: crate::brush::BrushKind,
        from: Point,
        to: Point,
    ) -> Option<Rect> {
        let selection = self.selection.as_ref();
        let layer = self.layers.get_mut(self.active_layer)?;
        crate::brush::paint_line_dirty(
            &mut layer.surface,
            selection,
            color,
            settings,
            kind,
            from,
            to,
        )
    }

    pub fn snapshot(&self) -> DocumentSnapshot {
        DocumentSnapshot {
            width: self.width,
            height: self.height,
            layers: self.layers.clone(),
            active_layer: self.active_layer,
            selection: self.selection.clone(),
            next_layer_id: self.next_layer_id,
            name: self.name.clone(),
        }
    }

    /// Restore a snapshot. Invalid snapshots (no layers, stale active index) are
    /// repaired instead of panicking.
    pub fn restore(&mut self, snapshot: DocumentSnapshot) {
        self.width = snapshot.width;
        self.height = snapshot.height;
        self.layers = snapshot.layers;
        if self.layers.is_empty() {
            self.layers.push(Layer::new(
                1,
                "Background",
                Surface::new(self.width.max(1), self.height.max(1), Rgba8::WHITE),
            ));
        }
        self.active_layer = snapshot.active_layer.min(self.layers.len() - 1);
        self.selection = snapshot.selection;
        self.next_layer_id = snapshot.next_layer_id.max(1);
        self.name = snapshot.name;
    }

    pub fn layer_meta(&self) -> Vec<crate::layer::LayerMeta> {
        self.layers
            .iter()
            .map(|l| crate::layer::LayerMeta {
                id: l.id,
                name: l.name.clone(),
                visible: l.visible,
                opacity: l.opacity,
                blend_mode: l.blend_mode,
            })
            .collect()
    }

    pub fn set_blend_mode(&mut self, index: usize, mode: BlendMode) {
        if let Some(layer) = self.layers.get_mut(index) {
            layer.blend_mode = mode;
        }
    }

    /// Set layer opacity, clamped to `[0, 1]`. NaN is ignored.
    pub fn set_layer_opacity(&mut self, index: usize, opacity: f32) {
        if !opacity.is_finite() {
            return;
        }
        if let Some(layer) = self.layers.get_mut(index) {
            layer.opacity = opacity.clamp(0.0, 1.0);
        }
    }

    /// Next free layer id (used by `vpaint-io` when rebuilding a document).
    pub fn next_layer_id(&self) -> LayerId {
        self.next_layer_id
    }

    pub fn set_layer_visible(&mut self, index: usize, visible: bool) {
        if let Some(layer) = self.layers.get_mut(index) {
            layer.visible = visible;
        }
    }

    /// Merge layer `index` (upper) down onto layer `index - 1` (lower).
    ///
    /// The upper layer is composited over the lower layer with the upper
    /// layer's blend mode and opacity. The lower layer's opacity is baked into
    /// the result alpha so setting the merged layer to opacity 1 keeps its
    /// contribution; the lower layer's blend mode is not applied (it only
    /// matters relative to layers below, which cannot be baked in). The merged
    /// layer keeps the lower layer's id and name and becomes `Normal` with
    /// opacity 1; the upper layer is removed.
    ///
    /// `index` is the upper layer: merging the bottom layer (`index == 0`) or an
    /// out-of-range layer returns `false` and changes nothing. The active index
    /// follows the merged content.
    ///
    /// Merging across different visibility is rejected (`false`, no change):
    /// the merged layer has a single visibility flag, so a hidden upper layer
    /// merged into a visible one would make hidden pixels appear (or a visible
    /// upper merged into a hidden lower would make them vanish). Layers with the
    /// same visibility merge normally; two hidden layers keep the merged layer
    /// hidden, so the visible composite is unchanged either way.
    pub fn merge_down(&mut self, index: usize) -> bool {
        if index == 0 || index >= self.layers.len() {
            return false;
        }
        // WYSIWYG guard: a single merged layer cannot represent two different
        // visibility states without changing what the composite shows.
        if self.layers[index].visible != self.layers[index - 1].visible {
            return false;
        }
        let upper = self.layers[index].clone();
        let mut merged = Surface::transparent(self.width, self.height);
        {
            let lower = &mut self.layers[index - 1];
            for (position, slot) in merged.pixels_mut().iter_mut().enumerate() {
                let Some(lower_pixel) = lower.surface.pixels().get(position).copied() else {
                    break;
                };
                let Some(upper_pixel) = upper.surface.pixels().get(position).copied() else {
                    break;
                };
                let base = lower_pixel.scaled_alpha(lower.opacity);
                *slot = blend_over(base, upper_pixel, upper.blend_mode, upper.opacity);
            }
            lower.surface = merged;
            lower.blend_mode = BlendMode::Normal;
            lower.opacity = 1.0;
        }
        self.layers.remove(index);
        if self.active_layer >= index {
            self.active_layer -= 1;
        }
        true
    }

    /// Crop every layer to `rect`, clipped to the document bounds.
    ///
    /// Updates width/height, clears the selection (its mask no longer matches)
    /// and returns `true`. Returns `false` (no change) when `rect` does not
    /// intersect the document.
    pub fn crop(&mut self, rect: Rect) -> bool {
        let Some(clip) = rect.intersect(self.bounds()) else {
            return false;
        };
        let Some(cropped): Option<Vec<Surface>> = self
            .layers
            .iter()
            .map(|layer| layer.surface.cropped(clip))
            .collect()
        else {
            return false;
        };
        for (layer, surface) in self.layers.iter_mut().zip(cropped) {
            layer.surface = surface;
        }
        self.width = clip.width;
        self.height = clip.height;
        self.selection = None;
        true
    }

    /// Crop to the bounding box of the current selection.
    ///
    /// Returns `false` when there is no selection or the mask is empty.
    pub fn crop_to_selection(&mut self) -> bool {
        let Some(bounds) = self.selection.as_ref().and_then(Selection::bounds) else {
            return false;
        };
        self.crop(bounds)
    }

    /// Rotate every layer 90 degrees clockwise; the document dimensions swap
    /// and the selection is cleared.
    pub fn rotate_90_cw(&mut self) -> bool {
        for layer in &mut self.layers {
            layer.surface = layer.surface.rotated_90_cw();
        }
        std::mem::swap(&mut self.width, &mut self.height);
        self.selection = None;
        true
    }

    /// Rotate every layer 90 degrees counter-clockwise; the document dimensions
    /// swap and the selection is cleared.
    pub fn rotate_90_ccw(&mut self) -> bool {
        for layer in &mut self.layers {
            layer.surface = layer.surface.rotated_90_ccw();
        }
        std::mem::swap(&mut self.width, &mut self.height);
        self.selection = None;
        true
    }

    /// Mirror every layer left/right; the selection is cleared.
    pub fn flip_horizontal(&mut self) -> bool {
        for layer in &mut self.layers {
            layer.surface = layer.surface.flipped_horizontal();
        }
        self.selection = None;
        true
    }

    /// Mirror every layer top/bottom; the selection is cleared.
    pub fn flip_vertical(&mut self) -> bool {
        for layer in &mut self.layers {
            layer.surface = layer.surface.flipped_vertical();
        }
        self.selection = None;
        true
    }

    /// Resize the whole image (all layers) with the given resampling filter.
    ///
    /// `width`/`height` are clamped to `[1, MAX_IMAGE_DIMENSION]`; the aspect
    /// ratio is not enforced. The selection is cleared. Returns `false` (no
    /// change) when the clamped size equals the current document size.
    pub fn resize_image(&mut self, width: u32, height: u32, filter: ResampleFilter) -> bool {
        let width = width.clamp(1, MAX_IMAGE_DIMENSION);
        let height = height.clamp(1, MAX_IMAGE_DIMENSION);
        if width == self.width && height == self.height {
            return false;
        }
        for layer in &mut self.layers {
            layer.surface = layer.surface.resampled(width, height, filter);
        }
        self.width = width;
        self.height = height;
        self.selection = None;
        true
    }

    /// Change the canvas size, keeping existing pixels aligned to `anchor`.
    ///
    /// `width`/`height` are clamped to `[1, MAX_IMAGE_DIMENSION]`; growing adds
    /// transparent area, shrinking crops. The selection is cleared. Returns
    /// `false` (no change) when the clamped size equals the current size.
    pub fn resize_canvas_anchored(
        &mut self,
        width: u32,
        height: u32,
        anchor: CanvasAnchor,
    ) -> bool {
        let width = width.clamp(1, MAX_IMAGE_DIMENSION);
        let height = height.clamp(1, MAX_IMAGE_DIMENSION);
        if width == self.width && height == self.height {
            return false;
        }
        let offset = anchor.offset(self.width, self.height, width, height);
        for layer in &mut self.layers {
            let mut surface = Surface::transparent(width, height);
            surface.copy_from(&layer.surface, offset);
            layer.surface = surface;
        }
        self.width = width;
        self.height = height;
        self.selection = None;
        true
    }

    /// Rotate every layer clockwise by `degrees` around the canvas centre.
    ///
    /// NaN and infinities are treated as `0`; the angle is normalized into
    /// `[0, 360)`. Multiples of 90 are exact pixel permutations (via
    /// [`Self::rotate_90_cw`]/[`Self::rotate_90_ccw`]); all other angles use an
    /// inverse bilinear rotation with premultiplied alpha, expand the canvas to
    /// [`rotated_canvas_size`] and leave the outside transparent. The selection
    /// is cleared. Returns `false` for a normalized angle of 0 (no-op).
    pub fn rotate(&mut self, degrees: f32) -> bool {
        let degrees = normalize_degrees(degrees);
        if degrees == 0.0 {
            return false;
        }
        if degrees == 90.0 {
            return self.rotate_90_cw();
        }
        if degrees == 180.0 {
            self.rotate_90_cw();
            self.rotate_90_cw();
            return true;
        }
        if degrees == 270.0 {
            return self.rotate_90_ccw();
        }
        let (width, height) = rotated_canvas_size(self.width, self.height, degrees);
        let rotated: Vec<Surface> = self
            .layers
            .iter()
            .map(|layer| rotate_surface_bilinear(&layer.surface, degrees, width, height))
            .collect();
        for (layer, surface) in self.layers.iter_mut().zip(rotated) {
            layer.surface = surface;
        }
        self.width = width;
        self.height = height;
        self.selection = None;
        true
    }

    /// Resize the canvas of every layer. `anchor` is the position of the old
    /// pixel `(0, 0)` inside the new canvas: `Point::ZERO` keeps the top-left
    /// content anchored, positive offsets shift existing content right/down.
    pub fn resize_canvas(&mut self, width: u32, height: u32, anchor: Point) {
        let width = width.max(1);
        let height = height.max(1);
        for layer in &mut self.layers {
            let mut new_surface = Surface::transparent(width, height);
            new_surface.copy_from(&layer.surface, anchor);
            layer.surface = new_surface;
        }
        self.width = width;
        self.height = height;
        // The mask dimensions no longer match the document.
        self.selection = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brush::{BrushKind, BrushSettings};

    fn pixel(doc: &Document, x: i32, y: i32) -> Rgba8 {
        doc.active_layer()
            .surface
            .get(Point::new(x, y))
            .expect("in bounds")
    }

    #[test]
    fn composite_visible_layers() {
        let mut doc = Document::new(2, 2);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        doc.add_layer("Red");
        doc.active_layer_mut()
            .surface
            .fill(Rgba8::opaque(255, 0, 0));
        let out = doc.composite();
        assert_eq!(out.get(Point::new(0, 0)), Some(Rgba8::opaque(255, 0, 0)));
        doc.active_layer_mut().visible = false;
        assert_eq!(doc.composite().get(Point::new(0, 0)), Some(Rgba8::BLACK));
    }

    #[test]
    fn composite_applies_opacity_and_blend_mode() {
        let mut doc = Document::new(1, 1);
        doc.active_layer_mut().surface.fill(Rgba8::WHITE);
        doc.add_layer("Paint");
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        doc.set_blend_mode(1, BlendMode::Normal);
        doc.set_layer_opacity(1, 0.5);
        let out = doc.composite();
        let p = out.get(Point::new(0, 0)).unwrap();
        assert!((126..=129).contains(&p.r), "got {p:?}");
        assert_eq!(p.a, 255);

        // Multiply black over white is black.
        doc.set_layer_opacity(1, 1.0);
        doc.set_blend_mode(1, BlendMode::Multiply);
        assert_eq!(doc.composite().get(Point::new(0, 0)), Some(Rgba8::BLACK));

        // Zero opacity hides the layer entirely.
        doc.set_layer_opacity(1, 0.0);
        assert_eq!(doc.composite().get(Point::new(0, 0)), Some(Rgba8::WHITE));
    }

    #[test]
    fn composite_survives_mismatched_layer_sizes() {
        let mut doc = Document::new(2, 2);
        doc.add_layer("Broken");
        doc.layers_mut()[1].surface = Surface::new(1, 1, Rgba8::BLACK);
        let out = doc.composite();
        assert_eq!(out.size(), Size::new(2, 2));
        // Only the overlapping pixel is composited; no panic.
        assert_eq!(out.get(Point::new(0, 0)), Some(Rgba8::BLACK));
        assert_eq!(out.get(Point::new(1, 1)), Some(Rgba8::WHITE));
    }

    #[test]
    fn duplicate_layer_is_a_deep_copy() {
        let mut doc = Document::new(2, 2);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        let index = doc.duplicate_layer(0).unwrap();
        assert_eq!(index, 1);
        assert_eq!(doc.layer_count(), 2);
        assert_ne!(doc.layers()[0].id, doc.layers()[1].id);
        assert_eq!(doc.layers()[1].name, "Background copy");
        doc.layers_mut()[1].surface.fill(Rgba8::WHITE);
        assert_eq!(
            doc.active_layer().surface.get(Point::new(0, 0)),
            Some(Rgba8::BLACK)
        );
        assert!(doc.duplicate_layer(99).is_none());
    }

    #[test]
    fn layer_order_operations() {
        let mut doc = Document::new(1, 1);
        assert!(!doc.remove_layer(0), "last layer must stay");
        doc.add_layer("A");
        doc.add_layer("B");
        assert_eq!(doc.layer_count(), 3);
        assert!(doc.move_layer(2, 0));
        assert_eq!(doc.layers()[0].name, "B");
        assert_eq!(doc.active_index(), 0);
        assert!(!doc.move_layer(0, 0));
        assert!(!doc.move_layer(0, 99));
        assert!(doc.remove_layer(0));
        assert_eq!(doc.layer_count(), 2);
        assert!(doc.active_index() < doc.layer_count());
        // Layer ids stay unique after removal.
        let ids: Vec<_> = doc.layers().iter().map(|l| l.id).collect();
        assert_eq!(
            ids.len(),
            ids.iter().collect::<std::collections::HashSet<_>>().len()
        );
    }

    #[test]
    fn from_layers_validates_dimensions() {
        let layers = vec![Layer::new(1, "A", Surface::new(2, 3, Rgba8::WHITE))];
        assert!(Document::from_layers(2, 3, "ok", layers.clone()).is_some());
        let bad = vec![Layer::new(1, "A", Surface::new(1, 1, Rgba8::WHITE))];
        assert!(Document::from_layers(2, 3, "bad", bad).is_none());
        assert!(Document::from_layers(2, 3, "empty", vec![]).is_none());
        assert!(Document::from_layers(0, 3, "zero", layers.clone()).is_none());
        let doc = Document::from_layers(2, 3, "ok", layers).unwrap();
        assert_eq!(doc.active_index(), 0);
        assert_eq!(doc.size(), Size::new(2, 3));
    }

    #[test]
    fn new_and_resize_clamp_zero_dimensions() {
        let doc = Document::new(0, 0);
        assert_eq!(doc.size(), Size::new(1, 1));
        let mut doc = Document::new(2, 2);
        doc.resize_canvas(0, 0, Point::ZERO);
        assert_eq!(doc.size(), Size::new(1, 1));
        // A zero-sized surface document must not panic anywhere.
        let doc = Document::from_surface(Surface::transparent(0, 0), "empty");
        let out = doc.composite();
        assert_eq!(out.size(), Size::new(0, 0));
        assert!(out.pixels().is_empty());
    }

    #[test]
    fn resize_canvas_anchors_content() {
        let mut doc = Document::new(2, 2);
        assert!(
            doc.active_layer_mut()
                .surface
                .set(Point::new(0, 0), Rgba8::RED)
        );
        doc.resize_canvas(4, 4, Point::new(1, 1));
        assert_eq!(doc.size(), Size::new(4, 4));
        assert_eq!(pixel(&doc, 1, 1), Rgba8::RED);
        assert_eq!(pixel(&doc, 0, 0), Rgba8::TRANSPARENT);

        // Crop: the old origin moves to (0,0) and the rest is clipped.
        doc.resize_canvas(1, 1, Point::ZERO);
        assert_eq!(pixel(&doc, 0, 0), Rgba8::TRANSPARENT);
        doc.resize_canvas(2, 2, Point::ZERO);
        assert_eq!(pixel(&doc, 0, 0), Rgba8::TRANSPARENT);
    }

    #[test]
    fn fill_area_uses_normal_paint_and_selection() {
        let mut doc = Document::new(5, 5);
        doc.fill_area(Rect::new(0, 0, 5, 5), Rgba8::BLACK);
        doc.set_selection(Some(Selection::rectangle(5, 5, Rect::new(0, 0, 2, 2))));
        assert!(doc.fill_area(Rect::new(0, 0, 5, 5), Rgba8::opaque(255, 0, 0)));
        assert_eq!(pixel(&doc, 0, 0), Rgba8::opaque(255, 0, 0));
        assert_eq!(pixel(&doc, 4, 4), Rgba8::BLACK);

        // A layer blend mode must not leak into painting.
        doc.clear_selection();
        doc.add_layer("MultiplyPaint");
        doc.active_layer_mut().surface.fill(Rgba8::WHITE);
        doc.set_blend_mode(1, BlendMode::Multiply);
        doc.fill_area(Rect::new(0, 0, 1, 1), Rgba8::opaque(255, 0, 0));
        assert_eq!(pixel(&doc, 0, 0), Rgba8::opaque(255, 0, 0));

        assert!(!doc.fill_area(Rect::new(100, 100, 2, 2), Rgba8::BLACK));
    }

    #[test]
    fn paint_stroke_is_clipped_by_selection() {
        let mut doc = Document::new(8, 8);
        doc.active_layer_mut().surface.clear();
        doc.select_rect(Rect::new(0, 0, 4, 8));
        let settings = BrushSettings {
            radius: 1.0,
            hardness: 1.0,
            opacity: 1.0,
            spacing: 0.5,
        };
        let dirty = doc
            .paint_stroke(
                Rgba8::WHITE,
                &settings,
                BrushKind::Paint,
                Point::new(0, 4),
                Point::new(7, 4),
            )
            .expect("stroke painted");
        assert!(dirty.right() <= 4, "stroke must not leave the selection");
        assert!(pixel(&doc, 2, 4).a > 0);
        assert_eq!(pixel(&doc, 5, 4).a, 0);
    }

    #[test]
    fn selection_helpers_and_snapshot_roundtrip() {
        let mut doc = Document::new(6, 6);
        doc.select_rect(Rect::new(1, 1, 2, 2));
        assert!(doc.has_selection());
        assert_eq!(doc.selection().unwrap().coverage(Point::new(1, 1)), 255);
        doc.select_ellipse(Rect::new(0, 0, 6, 6));
        assert!(doc.selection().unwrap().coverage(Point::new(3, 3)) > 0);
        doc.select_polygon(&[Point::new(0, 0), Point::new(6, 0), Point::new(0, 6)]);
        assert!(doc.selection().unwrap().coverage(Point::new(1, 1)) > 0);
        doc.select_all();
        assert_eq!(doc.selection().unwrap().coverage(Point::new(5, 5)), 255);
        doc.select_none();
        assert!(!doc.has_selection());

        doc.select_rect(Rect::new(1, 1, 2, 2));
        let snap = doc.snapshot();
        doc.clear_selection();
        assert!(!doc.has_selection());
        doc.restore(snap);
        assert!(doc.has_selection());
    }

    #[test]
    fn snapshot_roundtrip() {
        let mut doc = Document::new(4, 4);
        let before = doc.snapshot();
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        let after = doc.snapshot();
        doc.restore(before);
        assert_eq!(pixel(&doc, 0, 0), Rgba8::WHITE);
        doc.restore(after);
        assert_eq!(pixel(&doc, 0, 0), Rgba8::BLACK);
    }

    #[test]
    fn restore_repairs_degenerate_snapshots() {
        let mut doc = Document::new(2, 2);
        let mut snap = doc.snapshot();
        snap.layers.clear();
        snap.active_layer = 99;
        snap.next_layer_id = 0;
        doc.restore(snap);
        assert_eq!(doc.layer_count(), 1);
        assert_eq!(doc.active_index(), 0);
        assert!(doc.next_layer_id() >= 1);
    }

    #[test]
    fn flatten_produces_single_background_layer() {
        let mut doc = Document::new(2, 2);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        doc.add_layer("Red");
        doc.active_layer_mut().surface.fill(Rgba8::RED);
        doc.flatten();
        assert_eq!(doc.layer_count(), 1);
        assert_eq!(doc.active_index(), 0);
        assert_eq!(doc.layers()[0].name, "Background");
        assert_eq!(pixel(&doc, 0, 0), Rgba8::RED);
        assert_eq!(doc.composite().get(Point::new(1, 1)), Some(Rgba8::RED));
    }

    #[test]
    fn layer_metadata_and_visibility_setters() {
        let mut doc = Document::new(1, 1);
        doc.add_layer("Top");
        doc.set_layer_opacity(1, 5.0);
        assert_eq!(doc.layers()[1].opacity, 1.0);
        doc.set_layer_opacity(1, f32::NAN);
        assert_eq!(doc.layers()[1].opacity, 1.0);
        doc.set_layer_visible(1, false);
        assert!(!doc.layers()[1].visible);
        let meta = doc.layer_meta();
        assert_eq!(meta.len(), 2);
        assert_eq!(meta[1].name, "Top");
        assert!(!meta[1].visible);

        // Layer mutation is visible through the snapshot, so undo works.
        let before = doc.snapshot();
        doc.set_layer_opacity(1, 0.25);
        doc.restore(before);
        assert_eq!(doc.layers()[1].opacity, 1.0);
    }
    // -----------------------------------------------------------------------
    // Merge down, crop, rotate, flip, resize
    // -----------------------------------------------------------------------

    use crate::{history::History, surface::ResampleFilter};

    fn approx(actual: u8, expected: f32) -> bool {
        (f32::from(actual) - expected).abs() <= 1.0
    }

    #[test]
    fn merge_down_blends_with_upper_mode_and_opacity() {
        // Normal, 50 % upper opacity over opaque lower.
        let mut doc = Document::new(2, 2);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        doc.add_layer("Top");
        doc.active_layer_mut().surface.fill(Rgba8::RED);
        doc.layers_mut()[1].opacity = 0.5;
        assert!(doc.merge_down(1));
        assert_eq!(doc.layer_count(), 1);
        let merged = pixel(&doc, 0, 0);
        assert!(approx(merged.r, 127.5), "got {merged:?}");
        assert_eq!((merged.g, merged.b, merged.a), (0, 0, 255));
        assert_eq!(doc.layers()[0].name, "Background");
        assert_eq!(doc.layers()[0].blend_mode, BlendMode::Normal);
        assert_eq!(doc.layers()[0].opacity, 1.0);
        assert!(doc.layers()[0].visible);

        // Multiply blend mode, full opacity.
        let mut doc = Document::new(1, 1);
        doc.active_layer_mut()
            .surface
            .fill(Rgba8::opaque(200, 100, 50));
        doc.add_layer("Multiply");
        doc.active_layer_mut()
            .surface
            .fill(Rgba8::opaque(100, 200, 250));
        doc.set_blend_mode(1, BlendMode::Multiply);
        assert!(doc.merge_down(1));
        let merged = pixel(&doc, 0, 0);
        assert!(approx(merged.r, 78.43), "got {merged:?}");
        assert!(approx(merged.g, 78.43), "got {merged:?}");
        assert!(approx(merged.b, 49.02), "got {merged:?}");
        assert_eq!(merged.a, 255);
    }

    #[test]
    fn merge_down_bakes_lower_opacity_into_alpha() {
        let mut doc = Document::new(1, 1);
        doc.active_layer_mut().surface.fill(Rgba8::WHITE);
        doc.layers_mut()[0].opacity = 0.5;
        doc.add_layer("Empty");
        assert!(doc.merge_down(1));
        let merged = pixel(&doc, 0, 0);
        assert_eq!((merged.r, merged.g, merged.b), (255, 255, 255));
        assert!(
            approx(merged.a, 127.5),
            "lower opacity must be baked: {merged:?}"
        );
        assert_eq!(doc.layers()[0].opacity, 1.0);
    }

    #[test]
    fn merge_down_guards_the_bottom_and_follows_the_active_layer() {
        let mut doc = Document::new(1, 1);
        doc.add_layer("A");
        doc.add_layer("B");
        let before = doc.snapshot();
        assert!(!doc.merge_down(0), "bottom layer cannot merge down");
        assert!(!doc.merge_down(3), "out-of-range layer cannot merge down");
        assert_eq!(doc.layer_count(), 3);
        assert_eq!(doc.snapshot().layers, before.layers);

        // Active layer is the upper one: after merging it should point at the
        // merged lower layer.
        doc.set_active_index(2);
        assert!(doc.merge_down(2));
        assert_eq!(doc.active_index(), 1);
        assert_eq!(doc.layer_count(), 2);

        // Active layer below the merge point keeps pointing at the same layer.
        doc.set_active_index(0);
        assert!(doc.merge_down(1));
        assert_eq!(doc.active_index(), 0);
        assert_eq!(doc.layer_count(), 1);
    }

    #[test]
    fn crop_clips_all_layers_and_clears_selection() {
        let mut doc = Document::new(4, 4);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        let top = doc.add_layer("Top");
        doc.layers_mut()[top]
            .surface
            .set(Point::new(2, 1), Rgba8::RED);
        doc.set_selection(Some(Selection::rectangle(4, 4, Rect::new(0, 0, 2, 2))));

        // Crop (1,1,2,2): old (2,1) becomes new (1,0).
        assert!(doc.crop(Rect::new(1, 1, 2, 2)));
        assert_eq!(doc.size(), Size::new(2, 2));
        assert_eq!(doc.layer_count(), 2);
        assert!(doc.selection().is_none(), "crop must clear the selection");
        for layer in doc.layers() {
            assert_eq!(layer.surface.size(), Size::new(2, 2));
        }
        // Bottom layer keeps its black pixels; the active (top) layer holds RED.
        assert_eq!(
            doc.layers()[0].surface.get(Point::new(0, 0)),
            Some(Rgba8::BLACK)
        );
        assert_eq!(
            doc.layers()[1].surface.get(Point::new(1, 0)),
            Some(Rgba8::RED)
        );
    }

    #[test]
    fn crop_larger_than_document_clips_and_misses_are_rejected() {
        let mut doc = Document::new(3, 2);
        let before = doc.snapshot();
        assert!(!doc.crop(Rect::new(100, 100, 4, 4)));
        assert_eq!(doc.size(), Size::new(3, 2));
        assert_eq!(doc.snapshot().layers, before.layers);

        doc.select_all();
        // Covers the whole document: clips to the document, still succeeds.
        assert!(doc.crop(Rect::new(-5, -5, 100, 100)));
        assert_eq!(doc.size(), Size::new(3, 2));
        assert!(doc.selection().is_none());
        assert!(!doc.crop(Rect::new(0, 0, 0, 5)), "empty rect is rejected");
    }

    #[test]
    fn crop_to_selection_uses_the_mask_bounds() {
        let mut doc = Document::new(6, 5);
        assert!(!doc.crop_to_selection(), "no selection means no crop");
        assert!(!doc.crop_to_selection());

        doc.set_selection(Some(Selection::rectangle(6, 5, Rect::new(1, 1, 2, 3))));
        assert!(doc.crop_to_selection());
        assert_eq!(doc.size(), Size::new(2, 3));
        assert!(doc.selection().is_none());

        // An empty mask has no bounds -> false.
        doc.set_selection(Some(Selection::empty(2, 3)));
        assert!(!doc.crop_to_selection());
        assert_eq!(doc.size(), Size::new(2, 3));
    }

    #[test]
    fn rotate_90_maps_every_layer_and_swaps_dimensions() {
        let mut doc = Document::new(2, 3);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::RED);
        let top = doc.add_layer("Top");
        doc.layers_mut()[top]
            .surface
            .set(Point::new(1, 2), Rgba8::GREEN);
        doc.set_selection(Some(Selection::full(2, 3)));

        assert!(doc.rotate_90_cw());
        assert_eq!(doc.size(), Size::new(3, 2));
        assert!(doc.selection().is_none());
        assert_eq!(doc.layers()[0].surface.size(), Size::new(3, 2));
        // old (0,0) -> new (h-1, 0) = (2,0); old (1,2) -> new (0,1).
        assert_eq!(
            doc.layers()[0].surface.get(Point::new(2, 0)),
            Some(Rgba8::RED)
        );
        assert_eq!(
            doc.layers()[1].surface.get(Point::new(0, 1)),
            Some(Rgba8::GREEN)
        );

        assert!(doc.rotate_90_ccw());
        assert_eq!(doc.size(), Size::new(2, 3));
        assert_eq!(
            doc.layers()[0].surface.get(Point::new(0, 0)),
            Some(Rgba8::RED)
        );
        assert_eq!(
            doc.layers()[1].surface.get(Point::new(1, 2)),
            Some(Rgba8::GREEN)
        );

        // 4x clockwise is the identity.
        let before = doc.snapshot();
        for _ in 0..4 {
            assert!(doc.rotate_90_cw());
        }
        assert_eq!(doc.size(), Size::new(2, 3));
        assert_eq!(doc.snapshot().layers, before.layers);
    }

    #[test]
    fn flips_mirror_every_layer_and_clear_selection() {
        let mut doc = Document::new(2, 3);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 1), Rgba8::RED);
        doc.set_selection(Some(Selection::full(2, 3)));

        assert!(doc.flip_horizontal());
        assert_eq!(doc.size(), Size::new(2, 3));
        assert!(doc.selection().is_none());
        assert_eq!(pixel(&doc, 1, 1), Rgba8::RED);
        assert!(doc.flip_horizontal());
        assert_eq!(pixel(&doc, 0, 1), Rgba8::RED);

        doc.set_selection(Some(Selection::full(2, 3)));
        assert!(doc.flip_vertical());
        assert!(doc.selection().is_none());
        assert_eq!(pixel(&doc, 0, 1), Rgba8::RED);
        assert!(doc.flip_vertical());
        assert_eq!(pixel(&doc, 0, 1), Rgba8::RED);
        assert_eq!(doc.size(), Size::new(2, 3));
    }

    #[test]
    fn resize_image_supports_nearest_and_bilinear() {
        // Nearest: 2 -> 4 duplicates each pixel.
        let mut doc = Document::new(2, 1);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 0), Rgba8::WHITE);
        assert!(doc.resize_image(4, 1, ResampleFilter::Nearest));
        assert_eq!(doc.size(), Size::new(4, 1));
        let values: Vec<u8> = doc
            .active_layer()
            .surface
            .pixels()
            .iter()
            .map(|p| p.r)
            .collect();
        assert_eq!(values, vec![0, 0, 255, 255]);

        // Bilinear: 2 -> 4 produces the expected gradient.
        let mut doc = Document::new(2, 1);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 0), Rgba8::WHITE);
        assert!(doc.resize_image(4, 1, ResampleFilter::Bilinear));
        let values: Vec<u8> = doc
            .active_layer()
            .surface
            .pixels()
            .iter()
            .map(|p| p.r)
            .collect();
        assert_eq!(values, vec![0, 64, 191, 255]);

        // Same size is a no-op -> false, pixels untouched.
        let before = doc.snapshot();
        assert!(!doc.resize_image(4, 1, ResampleFilter::Nearest));
        assert_eq!(doc.snapshot().layers, before.layers);
    }

    #[test]
    fn resize_image_resizes_all_layers_and_clears_selection() {
        let mut doc = Document::new(4, 4);
        doc.add_layer("Top");
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::RED);
        doc.set_selection(Some(Selection::full(4, 4)));
        assert!(doc.resize_image(2, 2, ResampleFilter::Nearest));
        assert_eq!(doc.size(), Size::new(2, 2));
        assert!(doc.selection().is_none());
        for layer in doc.layers() {
            assert_eq!(layer.surface.size(), Size::new(2, 2));
        }
    }

    #[test]
    fn resize_image_clamps_zero_and_oversized_dimensions() {
        let mut doc = Document::new(2, 2);
        assert!(doc.resize_image(0, 0, ResampleFilter::Bilinear));
        assert_eq!(doc.size(), Size::new(1, 1));
        assert!(
            !doc.resize_image(0, 0, ResampleFilter::Bilinear),
            "clamped size is current size"
        );

        assert!(doc.resize_image(MAX_IMAGE_DIMENSION + 100, 1, ResampleFilter::Nearest));
        assert_eq!(doc.size(), Size::new(MAX_IMAGE_DIMENSION, 1));
        assert!(!doc.resize_image(MAX_IMAGE_DIMENSION + 100, 1, ResampleFilter::Nearest));
    }

    #[test]
    fn zero_sized_documents_survive_canvas_operations() {
        let mut doc = Document::from_surface(Surface::transparent(0, 0), "empty");
        assert!(!doc.crop(Rect::new(0, 0, 1, 1)));
        assert!(doc.rotate_90_cw());
        assert_eq!(doc.size(), Size::new(0, 0));
        assert!(doc.resize_image(1, 1, ResampleFilter::Bilinear));
        assert_eq!(doc.size(), Size::new(1, 1));
        assert_eq!(pixel(&doc, 0, 0), Rgba8::TRANSPARENT);
        assert!(doc.flip_vertical());
        assert!(!doc.merge_down(0));
    }

    #[test]
    fn canvas_operations_roundtrip_through_history() {
        let mut doc = Document::new(4, 3);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        doc.add_layer("Top");
        doc.active_layer_mut().surface.fill(Rgba8::RED);
        let mut history = History::new(16);

        history.record(doc.snapshot());
        assert!(doc.rotate_90_cw());
        history.record(doc.snapshot());
        assert!(doc.crop(Rect::new(0, 0, 2, 2)));
        history.record(doc.snapshot());
        assert!(doc.resize_image(6, 4, ResampleFilter::Bilinear));
        history.record(doc.snapshot());
        assert!(doc.merge_down(1));
        history.record(doc.snapshot());
        assert!(doc.flip_horizontal());

        // Undo everything back to the original document.
        for _ in 0..5 {
            let snapshot = history.undo(&doc).expect("undo step");
            doc.restore(snapshot);
        }
        assert_eq!(doc.size(), Size::new(4, 3));
        assert_eq!(doc.layer_count(), 2);
        assert_eq!(
            doc.layers()[0].surface.get(Point::new(0, 0)),
            Some(Rgba8::BLACK)
        );
        assert_eq!(
            doc.layers()[1].surface.get(Point::new(0, 0)),
            Some(Rgba8::RED)
        );

        // Redo replays the exact canvas state chain.
        for _ in 0..5 {
            let snapshot = history.redo(&doc).expect("redo step");
            doc.restore(snapshot);
        }
        assert_eq!(doc.layer_count(), 1);
        assert_eq!(doc.size(), Size::new(6, 4));
    }
    #[test]
    fn merge_down_rejects_mixed_visibility() {
        // Hidden upper layer: merging would make its pixels suddenly visible.
        let mut doc = Document::new(2, 2);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        doc.add_layer("Hidden");
        doc.active_layer_mut().surface.fill(Rgba8::RED);
        doc.layers_mut()[1].visible = false;
        let composite_before = doc.composite();
        let before = doc.snapshot();
        assert!(
            !doc.merge_down(1),
            "hidden upper layer must not be merged in"
        );
        assert_eq!(doc.layer_count(), 2);
        assert_eq!(
            doc.composite(),
            composite_before,
            "visible image must not change"
        );
        assert_eq!(doc.snapshot().layers, before.layers);

        // Visible upper layer over a hidden lower one: merging would hide it.
        let mut doc = Document::new(2, 2);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        doc.layers_mut()[0].visible = false;
        doc.add_layer("Visible");
        doc.active_layer_mut().surface.fill(Rgba8::RED);
        let composite_before = doc.composite();
        assert!(
            !doc.merge_down(1),
            "merging a visible upper into a hidden lower would hide it"
        );
        assert_eq!(doc.layer_count(), 2);
        assert_eq!(doc.composite(), composite_before);
    }

    #[test]
    fn merge_down_allows_two_hidden_layers_and_keeps_them_hidden() {
        let mut doc = Document::new(1, 1);
        doc.active_layer_mut().surface.fill(Rgba8::BLUE);
        doc.add_layer("Upper");
        doc.active_layer_mut().surface.fill(Rgba8::RED);
        doc.layers_mut()[0].visible = false;
        doc.layers_mut()[1].visible = false;
        let composite_before = doc.composite();
        assert!(doc.merge_down(1));
        assert_eq!(doc.layer_count(), 1);
        assert!(!doc.layers()[0].visible, "merged layer stays hidden");
        assert_eq!(doc.composite(), composite_before);
        // Content is preserved: upper (red) composited over lower (blue).
        let merged = doc.layers()[0].surface.get(Point::new(0, 0)).unwrap();
        assert_eq!((merged.r, merged.g, merged.b), (255, 0, 0));
    }
    // -----------------------------------------------------------------------
    // Canvas anchor / canvas resize
    // -----------------------------------------------------------------------

    use crate::document::{CanvasAnchor, rotated_canvas_size};

    fn cleared_doc(width: u32, height: u32) -> Document {
        let mut doc = Document::new(width, height);
        doc.active_layer_mut().surface.clear();
        doc
    }

    #[test]
    fn canvas_anchor_metadata_and_serde() {
        assert_eq!(CanvasAnchor::COUNT, CanvasAnchor::ALL.len());
        assert_eq!(CanvasAnchor::COUNT, 9);
        assert_eq!(CanvasAnchor::default(), CanvasAnchor::Center);
        let mut labels: Vec<&str> = CanvasAnchor::ALL.iter().map(|a| a.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), 9, "anchor labels must be unique");
        assert_eq!(format!("{}", CanvasAnchor::TopLeft), "Top Left");
        for anchor in CanvasAnchor::ALL {
            let json = serde_json::to_string(&anchor).unwrap();
            assert_eq!(serde_json::from_str::<CanvasAnchor>(&json).unwrap(), anchor);
        }
        assert_eq!(
            serde_json::to_string(&CanvasAnchor::BottomRight).unwrap(),
            "\"bottom_right\""
        );
        assert_eq!(
            serde_json::to_string(&CanvasAnchor::Top).unwrap(),
            "\"top\""
        );
    }

    #[test]
    fn canvas_anchor_offsets_for_grow_shrink_and_odd_deltas() {
        // Grow 4x3 -> 8x7.
        let grow = [
            (CanvasAnchor::TopLeft, Point::new(0, 0)),
            (CanvasAnchor::Top, Point::new(2, 0)),
            (CanvasAnchor::TopRight, Point::new(4, 0)),
            (CanvasAnchor::Left, Point::new(0, 2)),
            (CanvasAnchor::Center, Point::new(2, 2)),
            (CanvasAnchor::Right, Point::new(4, 2)),
            (CanvasAnchor::BottomLeft, Point::new(0, 4)),
            (CanvasAnchor::Bottom, Point::new(2, 4)),
            (CanvasAnchor::BottomRight, Point::new(4, 4)),
        ];
        for (anchor, expected) in grow {
            assert_eq!(anchor.offset(4, 3, 8, 7), expected, "{anchor:?} grow");
        }

        // Shrink 9x7 -> 4x3 (negative offsets crop from top/left).
        let shrink = [
            (CanvasAnchor::TopLeft, Point::new(0, 0)),
            (CanvasAnchor::Center, Point::new(-3, -2)),
            (CanvasAnchor::BottomRight, Point::new(-5, -4)),
            (CanvasAnchor::Right, Point::new(-5, -2)),
            (CanvasAnchor::Bottom, Point::new(-3, -4)),
        ];
        for (anchor, expected) in shrink {
            assert_eq!(anchor.offset(9, 7, 4, 3), expected, "{anchor:?} shrink");
        }

        // Odd delta uses floor division for the centred anchors.
        assert_eq!(CanvasAnchor::Center.offset(5, 5, 6, 6), Point::new(0, 0));
        assert_eq!(CanvasAnchor::Center.offset(6, 6, 5, 5), Point::new(-1, -1));
    }

    #[test]
    fn resize_canvas_anchored_grows_with_transparent_border() {
        let mut doc = cleared_doc(2, 2);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::RED);
        doc.set_selection(Some(Selection::full(2, 2)));

        assert!(doc.resize_canvas_anchored(4, 4, CanvasAnchor::Center));
        assert_eq!(doc.size(), Size::new(4, 4));
        assert!(doc.selection().is_none());
        // Offset (1,1): the old origin moved to (1,1).
        assert_eq!(pixel(&doc, 1, 1), Rgba8::RED);
        assert_eq!(pixel(&doc, 0, 0), Rgba8::TRANSPARENT);
        assert_eq!(pixel(&doc, 3, 3), Rgba8::TRANSPARENT);
        for layer in doc.layers() {
            assert_eq!(layer.surface.size(), Size::new(4, 4));
        }
    }

    #[test]
    fn resize_canvas_anchored_places_content_at_every_anchor() {
        for anchor in CanvasAnchor::ALL {
            let mut doc = cleared_doc(2, 2);
            doc.active_layer_mut()
                .surface
                .set(Point::new(0, 0), Rgba8::RED);
            assert!(doc.resize_canvas_anchored(5, 5, anchor), "{anchor:?}");
            let offset = anchor.offset(2, 2, 5, 5);
            assert_eq!(
                doc.active_layer().surface.get(offset),
                Some(Rgba8::RED),
                "{anchor:?} offset {offset:?}"
            );
            // Everything else is transparent.
            let red_count = doc
                .active_layer()
                .surface
                .pixels()
                .iter()
                .filter(|p| **p == Rgba8::RED)
                .count();
            assert_eq!(red_count, 1, "{anchor:?}");
        }
    }

    #[test]
    fn resize_canvas_anchored_shrinks_towards_the_anchor() {
        // 4x4 pattern with markers at the corners.
        let mut top_left = cleared_doc(4, 4);
        let mut bottom_right = cleared_doc(4, 4);
        let mut centred = cleared_doc(4, 4);
        top_left
            .active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::RED);
        bottom_right
            .active_layer_mut()
            .surface
            .set(Point::new(3, 3), Rgba8::GREEN);
        centred
            .active_layer_mut()
            .surface
            .set(Point::new(1, 1), Rgba8::BLUE);
        assert!(top_left.resize_canvas_anchored(2, 2, CanvasAnchor::TopLeft));
        assert!(bottom_right.resize_canvas_anchored(2, 2, CanvasAnchor::BottomRight));
        assert!(centred.resize_canvas_anchored(2, 2, CanvasAnchor::Center));
        assert_eq!(top_left.size(), Size::new(2, 2));
        assert_eq!(pixel(&top_left, 0, 0), Rgba8::RED);
        assert_eq!(pixel(&bottom_right, 1, 1), Rgba8::GREEN);
        // Center offset is (-1,-1): old (1,1) becomes new (0,0).
        assert_eq!(pixel(&centred, 0, 0), Rgba8::BLUE);
    }

    #[test]
    fn resize_canvas_anchored_same_size_is_noop_and_limits_clamp() {
        let mut doc = cleared_doc(2, 2);
        doc.set_selection(Some(Selection::full(2, 2)));
        let before = doc.snapshot();
        assert!(!doc.resize_canvas_anchored(2, 2, CanvasAnchor::BottomRight));
        assert!(doc.selection().is_some(), "no-op must keep the selection");
        assert_eq!(doc.snapshot().layers, before.layers);

        assert!(doc.resize_canvas_anchored(0, 0, CanvasAnchor::Center));
        assert_eq!(doc.size(), Size::new(1, 1));
        assert!(!doc.resize_canvas_anchored(0, 0, CanvasAnchor::Center));
        assert!(doc.resize_canvas_anchored(MAX_IMAGE_DIMENSION + 500, 1, CanvasAnchor::TopLeft));
        assert_eq!(doc.size(), Size::new(MAX_IMAGE_DIMENSION, 1));
        assert!(!doc.resize_canvas_anchored(MAX_IMAGE_DIMENSION + 500, 1, CanvasAnchor::TopLeft));
    }

    // -----------------------------------------------------------------------
    // Free rotation
    // -----------------------------------------------------------------------

    #[test]
    fn rotate_multiples_of_90_are_exact_pixel_permutations() {
        let mut doc = cleared_doc(2, 3);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::RED);
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 2), Rgba8::BLUE);
        doc.set_selection(Some(Selection::full(2, 3)));

        let mut cw_expected = doc.clone();
        cw_expected.rotate_90_cw();
        let mut cw = doc.clone();
        assert!(cw.rotate(90.0));
        assert_eq!(cw.size(), cw_expected.size());
        assert_eq!(cw.layers(), cw_expected.layers());
        assert!(cw.selection().is_none());
        assert_eq!(pixel(&cw, 2, 0), Rgba8::RED);

        let mut ccw_expected = doc.clone();
        ccw_expected.rotate_90_ccw();
        let mut ccw = doc.clone();
        assert!(ccw.rotate(270.0));
        assert_eq!(ccw.layers(), ccw_expected.layers());

        let mut cw2_expected = doc.clone();
        cw2_expected.rotate_90_cw();
        cw2_expected.rotate_90_cw();
        let mut half = doc.clone();
        assert!(half.rotate(180.0));
        assert_eq!(half.size(), cw2_expected.size());
        assert_eq!(half.layers(), cw2_expected.layers());
        assert_eq!(pixel(&half, 1, 2), Rgba8::RED);

        // Negative and wrapped angles resolve to the same permutation.
        for (angle, expected) in [(-90.0f32, 270.0f32), (450.0, 90.0), (-270.0, 90.0)] {
            let mut rotated = doc.clone();
            let mut reference = doc.clone();
            assert_eq!(
                rotated.rotate(angle),
                reference.rotate(expected),
                "angle {angle}"
            );
            assert_eq!(rotated.layers(), reference.layers(), "angle {angle}");
        }
    }

    #[test]
    fn rotate_noop_angles_leave_the_document_untouched() {
        let mut doc = cleared_doc(3, 2);
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 1), Rgba8::RED);
        doc.set_selection(Some(Selection::full(3, 2)));
        let before = doc.snapshot();
        for angle in [
            0.0f32,
            360.0,
            -360.0,
            720.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            assert!(!doc.rotate(angle), "angle {angle} must be a no-op");
            assert_eq!(doc.size(), Size::new(3, 2));
            assert_eq!(doc.snapshot().layers, before.layers);
            assert!(doc.selection().is_some(), "no-op keeps the selection");
        }
    }

    #[test]
    fn rotate_45_centres_content_and_leaves_the_corners_transparent() {
        let mut doc = cleared_doc(9, 9);
        // Single white pixel exactly at the image centre.
        doc.active_layer_mut()
            .surface
            .set(Point::new(4, 4), Rgba8::WHITE);

        assert!(doc.rotate(45.0));
        // ceil(9 * sqrt(2)) = 13.
        assert_eq!(doc.size(), Size::new(13, 13));
        assert!(doc.selection().is_none());
        let centre = pixel(&doc, 6, 6);
        assert!(centre.r >= 250, "centre must stay white: {centre:?}");
        assert_eq!(centre.a, 255);
        // Corners fall outside the rotated source image.
        assert_eq!(pixel(&doc, 0, 0), Rgba8::TRANSPARENT);
        assert_eq!(pixel(&doc, 12, 12), Rgba8::TRANSPARENT);
        assert_eq!(pixel(&doc, 12, 0), Rgba8::TRANSPARENT);
        // The rotated single pixel only covers a small centre area.
        let opaque = doc
            .active_layer()
            .surface
            .pixels()
            .iter()
            .filter(|p| p.a > 0)
            .count();
        assert!(
            (1..=9).contains(&opaque),
            "rotated impulse covers {opaque} pixels"
        );
    }

    #[test]
    fn rotate_45_rotates_every_layer_and_keeps_alpha_premultiplied() {
        let mut doc = cleared_doc(9, 9);
        doc.active_layer_mut()
            .surface
            .set(Point::new(4, 4), Rgba8::new(255, 0, 0, 128));
        let top = doc.add_layer("Top");
        doc.layers_mut()[top]
            .surface
            .set(Point::new(4, 4), Rgba8::BLUE);

        assert!(doc.rotate(45.0));
        assert_eq!(doc.size(), Size::new(13, 13));
        for layer in doc.layers() {
            assert_eq!(layer.surface.size(), Size::new(13, 13));
        }
        let semi = doc.layers()[0].surface.get(Point::new(6, 6)).unwrap();
        assert!(
            semi.r >= 240 && semi.g <= 6 && semi.b <= 6,
            "semi red {semi:?}"
        );
        assert!((127..=128).contains(&semi.a), "alpha preserved: {semi:?}");
        let top_centre = doc.layers()[1].surface.get(Point::new(6, 6)).unwrap();
        assert!(top_centre.b >= 250, "blue layer centre {top_centre:?}");
    }

    #[test]
    fn rotate_45_twice_is_not_exact_but_keeps_the_centre() {
        let mut doc = cleared_doc(9, 9);
        doc.active_layer_mut()
            .surface
            .set(Point::new(4, 4), Rgba8::WHITE);
        let original = doc.snapshot();
        assert!(doc.rotate(45.0));
        assert!(doc.rotate(45.0));
        // 13 -> ceil(13 * sqrt(2)) = 19.
        assert_eq!(doc.size(), Size::new(19, 19));
        assert_ne!(doc.layers()[0].surface, original.layers[0].surface);
        let centre = pixel(&doc, 9, 9);
        assert!(centre.r >= 200, "centre after two rotations: {centre:?}");
    }

    #[test]
    fn rotated_canvas_size_matches_the_expansion_formula_and_clamps() {
        assert_eq!(rotated_canvas_size(4, 6, 0.0), (4, 6));
        assert_eq!(rotated_canvas_size(4, 6, 90.0), (6, 4));
        assert_eq!(rotated_canvas_size(4, 6, 270.0), (6, 4));
        assert_eq!(rotated_canvas_size(4, 6, 180.0), (4, 6));
        assert_eq!(rotated_canvas_size(4, 6, f32::NAN), (4, 6));
        assert_eq!(rotated_canvas_size(100, 50, 45.0), (107, 107));
        assert_eq!(
            rotated_canvas_size(MAX_IMAGE_DIMENSION, MAX_IMAGE_DIMENSION, 45.0),
            (MAX_IMAGE_DIMENSION, MAX_IMAGE_DIMENSION),
            "expanded size is clamped to the maximum dimension"
        );
        assert_eq!(
            rotated_canvas_size(0, 0, 45.0),
            (2, 2),
            "inputs clamp to at least 1"
        );
    }

    #[test]
    fn rotate_handles_empty_documents_without_panicking() {
        let mut doc = Document::from_surface(Surface::transparent(0, 0), "empty");
        assert!(doc.rotate(45.0));
        // Empty layers stay empty and transparent.
        assert!(doc.layers()[0].surface.pixels().iter().all(|p| p.a == 0));
        assert!(doc.selection().is_none());
    }

    #[test]
    fn canvas_ops_roundtrip_through_history_with_anchor_and_rotation() {
        let mut doc = cleared_doc(4, 3);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::RED);
        doc.add_layer("Top");
        doc.active_layer_mut()
            .surface
            .set(Point::new(3, 2), Rgba8::BLUE);
        let mut history = History::new(8);

        history.record(doc.snapshot());
        assert!(doc.resize_canvas_anchored(7, 6, CanvasAnchor::BottomRight));
        history.record(doc.snapshot());
        assert!(doc.rotate(45.0));
        history.record(doc.snapshot());
        assert!(doc.rotate(180.0));

        for _ in 0..3 {
            let snapshot = history.undo(&doc).expect("undo step");
            doc.restore(snapshot);
        }
        assert_eq!(doc.size(), Size::new(4, 3));
        assert_eq!(doc.layer_count(), 2);
        assert_eq!(
            doc.layers()[0].surface.get(Point::new(0, 0)),
            Some(Rgba8::RED)
        );
        assert_eq!(
            doc.layers()[1].surface.get(Point::new(3, 2)),
            Some(Rgba8::BLUE)
        );

        for _ in 0..3 {
            let snapshot = history.redo(&doc).expect("redo step");
            doc.restore(snapshot);
        }
        assert_eq!(doc.layer_count(), 2);
        assert_eq!(doc.width(), doc.height());
    }
}
