//! Cross-crate tests: anchored canvas resize with fill colour and the
//! active-layer transforms (rotate/flip).
//!
//! `resize_canvas_anchored_with_fill` is verified against an independent
//! reference for every anchor (grow/shrink/odd deltas), fill alpha values and
//! recursive group children. `rotate_active_layer`/`flip_active_layer_*` keep
//! the document size, use exact quarter-turn permutations at 90/180/270
//! (centred into the canvas) and inverse-bilinear sampling for other angles;
//! groups are rejected, the selection is preserved by these operations.

use vpaint_core::{CanvasAnchor, Document, History, Layer, Point, Rect, Rgba8, Selection, Surface};

fn pattern_surface(width: u32, height: u32, seed: u8) -> Surface {
    let mut surface = Surface::transparent(width, height);
    for y in 0..height {
        for x in 0..width {
            surface.set(
                Point::new(x as i32, y as i32),
                Rgba8::new(
                    (x as u8).wrapping_mul(31).wrapping_add(seed),
                    (y as u8).wrapping_mul(47).wrapping_add(seed),
                    ((x + y) as u8).wrapping_mul(19).wrapping_add(seed),
                    ((x * 23 + y * 41 + seed as u32) % 256) as u8,
                ),
            );
        }
    }
    surface
}

fn solid(width: u32, height: u32, color: Rgba8) -> Surface {
    Surface::new(width, height, color)
}

fn sample_at(surface: &Surface, x: i32, y: i32) -> Rgba8 {
    surface.get(Point::new(x, y)).expect("in bounds")
}

// ---------------------------------------------------------------------------
// Independent references
// ---------------------------------------------------------------------------

fn reference_offset(
    anchor: CanvasAnchor,
    old_width: u32,
    old_height: u32,
    new_width: u32,
    new_height: u32,
) -> Point {
    let dx = i64::from(new_width) - i64::from(old_width);
    let dy = i64::from(new_height) - i64::from(old_height);
    let horizontal = match anchor {
        CanvasAnchor::TopLeft | CanvasAnchor::Left | CanvasAnchor::BottomLeft => 0,
        CanvasAnchor::Top | CanvasAnchor::Center | CanvasAnchor::Bottom => dx.div_euclid(2),
        CanvasAnchor::TopRight | CanvasAnchor::Right | CanvasAnchor::BottomRight => dx,
    };
    let vertical = match anchor {
        CanvasAnchor::TopLeft | CanvasAnchor::Top | CanvasAnchor::TopRight => 0,
        CanvasAnchor::Left | CanvasAnchor::Center | CanvasAnchor::Right => dy.div_euclid(2),
        CanvasAnchor::BottomLeft | CanvasAnchor::Bottom | CanvasAnchor::BottomRight => dy,
    };
    Point::new(horizontal as i32, vertical as i32)
}

/// Fill the whole new surface with `fill`, then copy the old pixels at the
/// anchor offset on top (clipped).
fn reference_resize_with_fill(
    surface: &Surface,
    new_width: u32,
    new_height: u32,
    anchor: CanvasAnchor,
    fill: Rgba8,
) -> Surface {
    let offset = reference_offset(
        anchor,
        surface.width(),
        surface.height(),
        new_width,
        new_height,
    );
    let mut out = Surface::new(new_width, new_height, fill);
    for y in 0..surface.height() {
        for x in 0..surface.width() {
            out.set(
                Point::new(x as i32 + offset.x, y as i32 + offset.y),
                sample_at(surface, x as i32, y as i32),
            );
        }
    }
    out
}

/// Centre a surface into `width` x `height`, cropping/padding transparently
/// (Euclidean division for odd deltas).
fn reference_center_into(surface: Surface, width: u32, height: u32) -> Surface {
    if surface.width() == width && surface.height() == height {
        return surface;
    }
    let mut out = Surface::transparent(width, height);
    let offset_x = (i64::from(width) - i64::from(surface.width())).div_euclid(2) as i32;
    let offset_y = (i64::from(height) - i64::from(surface.height())).div_euclid(2) as i32;
    out.copy_from(&surface, Point::new(offset_x, offset_y));
    out
}

fn unorm(value: f32) -> u8 {
    if value.is_finite() {
        (value.clamp(0.0, 1.0) * 255.0).round() as u8
    } else {
        0
    }
}

fn to_premultiplied(color: Rgba8) -> [f32; 4] {
    let [r, g, b, a] = color.to_f32();
    [r * a, g * a, b * a, a]
}

fn from_premultiplied(value: [f32; 4]) -> Rgba8 {
    let alpha = if value[3].is_finite() {
        value[3].clamp(0.0, 1.0)
    } else {
        0.0
    };
    if alpha <= 0.0 {
        return Rgba8::TRANSPARENT;
    }
    Rgba8::new(
        unorm(value[0] / alpha),
        unorm(value[1] / alpha),
        unorm(value[2] / alpha),
        unorm(alpha),
    )
}

fn sample_bilinear_transparent(surface: &Surface, x: f32, y: f32) -> Rgba8 {
    let x0 = x.floor();
    let y0 = y.floor();
    let tx = x - x0;
    let ty = y - y0;
    let x0 = x0 as i64;
    let y0 = y0 as i64;
    let fetch = |px: i64, py: i64| -> [f32; 4] {
        if px < 0 || py < 0 || px >= i64::from(surface.width()) || py >= i64::from(surface.height())
        {
            [0.0; 4]
        } else {
            to_premultiplied(sample_at(surface, px as i32, py as i32))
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
    from_premultiplied(mixed)
}

/// Inverse-bilinear rotation into an existing `out_width` x `out_height` canvas.
fn reference_rotate_into(
    source: &Surface,
    degrees: f32,
    out_width: u32,
    out_height: u32,
) -> Surface {
    let mut out = Surface::transparent(out_width, out_height);
    let (sin, cos) = degrees.to_radians().sin_cos();
    let source_center_x = source.width() as f32 / 2.0;
    let source_center_y = source.height() as f32 / 2.0;
    let target_center_x = out_width as f32 / 2.0;
    let target_center_y = out_height as f32 / 2.0;
    for y in 0..out_height {
        for x in 0..out_width {
            let u = x as f32 + 0.5 - target_center_x;
            let v = y as f32 + 0.5 - target_center_y;
            let source_u = cos * u + sin * v;
            let source_v = -sin * u + cos * v;
            let sample_x = source_u + source_center_x - 0.5;
            let sample_y = source_v + source_center_y - 0.5;
            out.set(
                Point::new(x as i32, y as i32),
                sample_bilinear_transparent(source, sample_x, sample_y),
            );
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Canvas resize with fill colour
// ---------------------------------------------------------------------------

fn fill_document(width: u32, height: u32) -> Document {
    Document::from_layers(
        width,
        height,
        "fill",
        vec![
            Layer::new(1, "base", pattern_surface(width, height, 3)),
            Layer::group(
                2,
                "group",
                width,
                height,
                vec![Layer::new(10, "child", pattern_surface(width, height, 7))],
            ),
            Layer::new(3, "top", pattern_surface(width, height, 11)),
        ],
    )
    .expect("document")
}

#[test]
fn canvas_fill_matches_the_independent_reference_at_all_anchors() {
    let fill_colors = [
        Rgba8::opaque(200, 30, 90),
        Rgba8::new(10, 20, 30, 128),
        Rgba8::new(0, 0, 0, 0),
    ];
    for (old_width, old_height, new_width, new_height) in [
        (4u32, 3u32, 7u32, 6u32), // grow
        (4, 3, 2, 2),             // shrink
        (4, 3, 5, 4),             // odd deltas
    ] {
        for anchor in CanvasAnchor::ALL {
            for fill in fill_colors {
                let doc = fill_document(old_width, old_height);
                let originals: Vec<Surface> = doc
                    .layers()
                    .iter()
                    .map(|layer| layer.surface.clone())
                    .collect();
                let child_original = doc.layers()[1].children[0].surface.clone();
                let mut doc = doc;
                doc.set_selection(Some(Selection::rectangle(
                    old_width,
                    old_height,
                    Rect::new(0, 0, 1, 1),
                )));
                assert!(doc.resize_canvas_anchored_with_fill(new_width, new_height, anchor, fill));
                assert_eq!((doc.width(), doc.height()), (new_width, new_height));
                assert!(
                    doc.selection().is_none(),
                    "canvas resize clears the selection"
                );

                for (layer, original) in doc.layers().iter().zip(&originals) {
                    if layer.is_group() {
                        // The group placeholder is reframed/filled as well.
                        assert_eq!(
                            layer.surface,
                            reference_resize_with_fill(
                                original, new_width, new_height, anchor, fill
                            ),
                            "{anchor:?} fill {fill:?}: group placeholder placeholder"
                        );
                        assert_eq!(
                            layer.children[0].surface,
                            reference_resize_with_fill(
                                &child_original,
                                new_width,
                                new_height,
                                anchor,
                                fill
                            ),
                            "{anchor:?} fill {fill:?}: group child"
                        );
                    } else {
                        assert_eq!(
                            layer.surface,
                            reference_resize_with_fill(
                                original, new_width, new_height, anchor, fill
                            ),
                            "{anchor:?} fill {fill:?}: layer '{}'",
                            layer.name
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn canvas_fill_keeps_fill_alpha_and_existing_alpha() {
    let mut doc = Document::new(2, 2);
    doc.active_layer_mut().surface = pattern_surface(2, 2, 5);
    let original = doc.layers()[0].surface.clone();
    let fill = Rgba8::new(255, 0, 0, 128);
    assert!(doc.resize_canvas_anchored_with_fill(4, 4, CanvasAnchor::TopLeft, fill));

    // Existing pixels are copied unchanged (including their alpha).
    for y in 0..2 {
        for x in 0..2 {
            assert_eq!(
                doc.layers()[0].surface.get(Point::new(x, y)),
                Some(sample_at(&original, x, y))
            );
        }
    }
    // New canvas area carries the fill colour with its alpha.
    for point in [Point::new(3, 0), Point::new(0, 3), Point::new(3, 3)] {
        assert_eq!(
            doc.layers()[0].surface.get(point),
            Some(fill),
            "fill must keep its alpha at {point:?}"
        );
    }

    // Transparent fill equals the plain anchored resize.
    let mut with_fill = Document::new(3, 2);
    with_fill.active_layer_mut().surface = pattern_surface(3, 2, 9);
    with_fill.add_layer("second");
    with_fill.active_layer_mut().surface = pattern_surface(3, 2, 2);
    let mut with_transparent = with_fill.clone();
    assert!(with_fill.resize_canvas_anchored_with_fill(
        5,
        4,
        CanvasAnchor::BottomRight,
        Rgba8::TRANSPARENT
    ));
    assert!(with_transparent.resize_canvas_anchored(5, 4, CanvasAnchor::BottomRight));
    for (a, b) in with_fill.layers().iter().zip(with_transparent.layers()) {
        assert_eq!(a.surface, b.surface);
    }
}

#[test]
fn canvas_fill_noop_clamps_and_undo() {
    let mut doc = fill_document(3, 2);
    let before = doc.snapshot();
    assert!(
        !doc.resize_canvas_anchored_with_fill(3, 2, CanvasAnchor::Center, Rgba8::WHITE),
        "same size is a no-op"
    );
    assert_eq!(doc.snapshot().layers, before.layers);

    // Clamps to 1x1; shrinking hides the fill, so only the size is asserted.
    assert!(doc.resize_canvas_anchored_with_fill(0, 0, CanvasAnchor::Center, Rgba8::WHITE));
    assert_eq!((doc.width(), doc.height()), (1, 1));

    // Growing exposes the fill on the new border.
    let mut grow = fill_document(2, 2);
    assert!(grow.resize_canvas_anchored_with_fill(4, 4, CanvasAnchor::TopLeft, Rgba8::WHITE));
    assert_eq!(
        grow.layers()[0].surface.get(Point::new(3, 3)),
        Some(Rgba8::WHITE)
    );

    // Undo restores dimensions, all surfaces (incl. children) and the selection.
    let mut doc = fill_document(4, 3);
    doc.set_selection(Some(Selection::rectangle(4, 3, Rect::new(1, 1, 2, 2))));
    let mut history = History::new(4);
    let original = doc.snapshot();
    history.record(original.clone());
    let fill = Rgba8::opaque(7, 8, 9);
    assert!(doc.resize_canvas_anchored_with_fill(6, 5, CanvasAnchor::Top, fill));
    let previous = history.undo(&doc).expect("undo canvas fill");
    doc.restore(previous);
    assert_eq!((doc.width(), doc.height()), (4, 3));
    assert_eq!(doc.snapshot().layers, original.layers);
    assert_eq!(doc.selection(), original.selection.as_ref());
}

#[test]
fn canvas_fill_ui_dialog_contract_is_mirrored() {
    // The UI Canvas-Size dialog applies only when the clamped size differs and
    // passes the chosen fill (incl. alpha) through to the document.
    for (request_width, request_height) in [(4u32, 3u32), (0, 0), (1, 1), (6, 2)] {
        let mut doc = fill_document(4, 3);
        let clamped_width = request_width.clamp(1, vpaint_core::MAX_IMAGE_DIMENSION);
        let clamped_height = request_height.clamp(1, vpaint_core::MAX_IMAGE_DIMENSION);
        let ui_may_apply = clamped_width != doc.width() || clamped_height != doc.height();
        let fill = Rgba8::new(1, 2, 3, 200);
        assert_eq!(
            doc.resize_canvas_anchored_with_fill(
                request_width,
                request_height,
                CanvasAnchor::Center,
                fill
            ),
            ui_may_apply,
            "request {request_width}x{request_height}"
        );
        // Only growing exposes the fill; shrinking just crops existing pixels.
        if ui_may_apply && (clamped_width > 4 || clamped_height > 3) {
            assert!(
                doc.layers()
                    .iter()
                    .any(|layer| layer.surface.pixels().contains(&fill)),
                "chosen fill colour with alpha must appear on the new border"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Active-layer rotation
// ---------------------------------------------------------------------------

fn layer_document(width: u32, height: u32) -> Document {
    let doc = Document::from_layers(
        width,
        height,
        "layers",
        vec![
            Layer::new(1, "base", solid(width, height, Rgba8::BLACK)),
            Layer::new(2, "active", pattern_surface(width, height, 5)),
            Layer::new(3, "top", solid(width, height, px(1, 2, 3, 200))),
        ],
    )
    .expect("document");
    let mut doc = doc;
    doc.set_active_index(1);
    doc
}

fn px(r: u8, g: u8, b: u8, a: u8) -> Rgba8 {
    Rgba8::new(r, g, b, a)
}

#[test]
fn rotate_active_layer_quarter_turns_are_exact_and_keep_document_size() {
    for (degrees, clockwise) in [
        (90.0f32, true),
        (270.0, false),
        (-90.0, false),
        (450.0, true),
    ] {
        let mut doc = layer_document(4, 3);
        let original = doc.active_layer().surface.clone();
        let rotated = if clockwise {
            original.rotated_90_cw()
        } else {
            original.rotated_90_ccw()
        };
        let expected = reference_center_into(rotated, 4, 3);
        assert!(doc.rotate_active_layer(degrees), "{degrees}");
        assert_eq!((doc.width(), doc.height()), (4, 3), "document size stays");
        assert_eq!(doc.active_layer().surface, expected, "{degrees}° rotation");
        // Non-active layers are untouched.
        assert_eq!(doc.layers()[0].surface, solid(4, 3, Rgba8::BLACK));
        assert_eq!(doc.layers()[2].surface, solid(4, 3, px(1, 2, 3, 200)));
    }

    // 180° equals two 90° rotations (centred twice == centred once).
    let mut doc = layer_document(4, 3);
    let original = doc.active_layer().surface.clone();
    let expected = reference_center_into(original.rotated_90_cw().rotated_90_cw(), 4, 3);
    assert!(doc.rotate_active_layer(180.0));
    assert_eq!(doc.active_layer().surface, expected);
}

#[test]
fn rotate_active_layer_square_90_is_a_byte_exact_permutation() {
    let mut doc = layer_document(6, 6);
    let original = doc.active_layer().surface.clone();
    assert!(doc.rotate_active_layer(90.0));
    assert_eq!(
        doc.active_layer().surface,
        original.rotated_90_cw(),
        "square canvas needs no centring"
    );
    // Alpha is preserved byte-identically by the permutation (same multiset).
    let mut source_alphas: Vec<u8> = original.pixels().iter().map(|pixel| pixel.a).collect();
    let mut result_alphas: Vec<u8> = doc
        .active_layer()
        .surface
        .pixels()
        .iter()
        .map(|pixel| pixel.a)
        .collect();
    source_alphas.sort_unstable();
    result_alphas.sort_unstable();
    assert_eq!(source_alphas, result_alphas);
}

#[test]
fn rotate_active_layer_free_angles_use_bilinear_into_the_same_canvas() {
    for degrees in [30.0f32, 45.0, 135.0, 200.0, 300.0] {
        let mut doc = layer_document(7, 5);
        let original = doc.active_layer().surface.clone();
        let expected = reference_rotate_into(&original, degrees, 7, 5);
        assert!(doc.rotate_active_layer(degrees), "{degrees}");
        assert_eq!((doc.width(), doc.height()), (7, 5));
        assert_eq!(
            doc.active_layer().surface,
            expected,
            "free rotation {degrees}°"
        );
    }

    // 45° on a uniform square keeps the centre and leaves the corners
    // transparent (no dark fringes thanks to premultiplied sampling).
    let mut doc = Document::new(8, 8);
    doc.active_layer_mut()
        .surface
        .fill(Rgba8::opaque(120, 140, 160));
    assert!(doc.rotate_active_layer(45.0));
    let surface = &doc.active_layer().surface;
    assert_eq!(surface.size(), vpaint_core::Size::new(8, 8));
    assert_eq!(surface.get(Point::new(4, 4)).unwrap().a, 255);
    for corner in [
        Point::new(0, 0),
        Point::new(7, 0),
        Point::new(0, 7),
        Point::new(7, 7),
    ] {
        assert_eq!(surface.get(corner).unwrap().a, 0, "corner {corner:?}");
    }
}

#[test]
fn rotate_active_layer_guards_and_angle_normalization() {
    for degrees in [0.0f32, 360.0, -360.0, f32::NAN, f32::INFINITY] {
        let mut doc = layer_document(3, 2);
        let before = doc.snapshot();
        assert!(!doc.rotate_active_layer(degrees), "angle {degrees}");
        assert_eq!(doc.snapshot().layers, before.layers);
    }

    // Groups cannot be rotated as one bitmap (top-level group active)...
    let mut grouped = fill_document(3, 2);
    grouped.set_active_index(1);
    assert!(grouped.layers()[1].is_group());
    let before = grouped.snapshot();
    assert!(!grouped.rotate_active_layer(90.0));
    assert_eq!(grouped.snapshot().layers, before.layers);

    // ...but a bitmap child inside a group can.
    let mut child_doc = fill_document(4, 3);
    assert!(child_doc.set_active_path(&[1, 0]));
    let child_before = child_doc.layers()[1].children[0].surface.clone();
    assert!(child_doc.rotate_active_layer(90.0));
    assert_eq!(
        child_doc.layers()[1].children[0].surface,
        reference_center_into(child_before.rotated_90_cw(), 4, 3)
    );
    // The group placeholder and other layers stay untouched.
    assert!(
        child_doc.layers()[1]
            .surface
            .pixels()
            .iter()
            .all(|pixel| pixel.a == 0)
    );
}

#[test]
fn rotate_active_layer_preserves_selection_and_is_undoable() {
    let mut doc = layer_document(4, 4);
    doc.set_selection(Some(Selection::rectangle(4, 4, Rect::new(1, 1, 2, 2))));
    let selection = doc.selection().cloned();
    let mut history = History::new(4);
    let original = doc.snapshot();
    history.record(original.clone());

    assert!(doc.rotate_active_layer(90.0));
    assert_eq!(
        doc.selection(),
        selection.as_ref(),
        "layer rotation must keep the document selection"
    );
    assert_ne!(
        doc.snapshot().layers,
        original.layers,
        "active layer changed"
    );

    let previous = history.undo(&doc).expect("undo layer rotation");
    doc.restore(previous);
    assert_eq!(doc.snapshot().layers, original.layers);
    assert_eq!(doc.selection(), selection.as_ref());
}

// ---------------------------------------------------------------------------
// Active-layer flips
// ---------------------------------------------------------------------------

#[test]
fn flip_active_layer_mirrors_only_the_active_bitmap() {
    let mut doc = layer_document(5, 3);
    let original = doc.active_layer().surface.clone();
    let other_layers: Vec<Surface> = doc
        .layers()
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != 1)
        .map(|(_, layer)| layer.surface.clone())
        .collect();

    doc.set_selection(Some(Selection::rectangle(5, 3, Rect::new(0, 0, 2, 2))));
    let selection = doc.selection().cloned();
    assert!(doc.flip_active_layer_horizontal());
    assert_eq!(doc.active_layer().surface, original.flipped_horizontal());
    assert_eq!(
        doc.selection(),
        selection.as_ref(),
        "flip keeps the selection"
    );
    let others_after: Vec<Surface> = doc
        .layers()
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != 1)
        .map(|(_, layer)| layer.surface.clone())
        .collect();
    assert_eq!(others_after, other_layers);

    // A second flip restores the original; vertical works analogously.
    assert!(doc.flip_active_layer_horizontal());
    assert_eq!(doc.active_layer().surface, original);
    assert!(doc.flip_active_layer_vertical());
    assert_eq!(doc.active_layer().surface, original.flipped_vertical());
    assert_eq!((doc.width(), doc.height()), (5, 3), "document size stays");
}

#[test]
fn flip_active_layer_guards_groups_and_supports_group_children() {
    let mut grouped = fill_document(4, 3);
    grouped.set_active_index(1);
    let before = grouped.snapshot();
    assert!(!grouped.flip_active_layer_horizontal());
    assert!(!grouped.flip_active_layer_vertical());
    assert_eq!(grouped.snapshot().layers, before.layers);

    // A child bitmap can be flipped; the placeholder/siblings stay untouched.
    let mut child_doc = fill_document(4, 3);
    assert!(child_doc.set_active_path(&[1, 0]));
    let child_before = child_doc.layers()[1].children[0].surface.clone();
    assert!(child_doc.flip_active_layer_vertical());
    assert_eq!(
        child_doc.layers()[1].children[0].surface,
        child_before.flipped_vertical()
    );
    assert!(
        child_doc.layers()[1]
            .surface
            .pixels()
            .iter()
            .all(|pixel| pixel.a == 0)
    );
}

#[test]
fn flip_and_rotate_active_layer_are_undoable() {
    let mut doc = layer_document(4, 3);
    let mut history = History::new(8);
    let original = doc.snapshot();
    history.record(original.clone());
    assert!(doc.flip_active_layer_horizontal());
    history.record(doc.snapshot());
    assert!(doc.rotate_active_layer(90.0));

    let previous = history.undo(&doc).expect("undo rotation");
    doc.restore(previous);
    let previous = history.undo(&doc).expect("undo flip");
    doc.restore(previous);
    assert_eq!(doc.snapshot().layers, original.layers);
}

// ---------------------------------------------------------------------------
// Headless UI-contract equivalents
// ---------------------------------------------------------------------------

/// Headless mirror of the UI predicate `can_transform_layer`: a transform can
/// only target a bitmap node (top-level bitmap or bitmap child of a group).
fn ui_can_transform_layer(layers: &[Layer], path: &[usize]) -> bool {
    if path.is_empty() || path.len() > 2 || path[0] >= layers.len() {
        return false;
    }
    let top = &layers[path[0]];
    match path.get(1) {
        Some(child) => {
            top.is_group() && *child < top.children.len() && !top.children[*child].is_group()
        }
        None => !top.is_group(),
    }
}

#[test]
fn layer_transform_enable_rule_matches_the_core_guards() {
    let doc = fill_document(3, 2);
    let layers = doc.layers();

    // Valid bitmap paths: the core guard must accept exactly what the UI allows.
    for path in [&[0usize][..], &[2][..], &[1, 0][..]] {
        let mut current = doc.clone();
        assert!(current.set_active_path(path), "path {path:?} is valid");
        let ui_enabled = ui_can_transform_layer(layers, path);
        assert!(ui_enabled, "path {path:?} should be transformable");
        assert_eq!(current.rotate_active_layer(90.0), ui_enabled);
        let mut current = doc.clone();
        assert!(current.set_active_path(path));
        assert_eq!(current.flip_active_layer_horizontal(), ui_enabled);
    }

    // Group / invalid paths: the UI disables the action and the core guard
    // rejects them without a valid bitmap target.
    for path in [&[1usize][..], &[1, 9][..], &[9][..]] {
        let mut current = doc.clone();
        let valid = current.set_active_path(path);
        if valid {
            assert!(current.layers()[path[0]].is_group());
            assert!(!current.rotate_active_layer(90.0));
            assert!(!current.flip_active_layer_vertical());
        }
        assert!(
            !ui_can_transform_layer(layers, path),
            "UI must disable {path:?}"
        );
    }
}
