//! Cross-crate tests: PDN import/export through the `jflib-img-pdn` codec
//! (task-199). QA builds its own fixtures with `img_pdn::encode` (independent of
//! the editor's exporter) and validates the adapter semantics documented in
//! `vpaint-io/src/pdn.rs`:
//!
//! * import: all layers bottom-up, BGRA→RGBA, name (lossy UTF-8), opacity
//!   (u8/255), visibility, all 14 Paint.NET blend modes, DPI (inch/cm/pixel) and
//!   best-effort ICC→sRGB conversion;
//! * export: `DocRef` from `render_layers()` (groups rendered), metadata, DPI,
//!   sRGB ICC, atomic overwrite;
//! * `.pdn` routing through `load_image`/`load_project`/`save_project`,
//!   `save_image` still rejects PDN export;
//! * corrupt data → `PdnDecode` (negative jflib code), oversized files →
//!   `PdnTooLarge`, dimension limits on import.

mod common;

use std::fs;
use std::path::PathBuf;

use common::TempDir;
use gfx::{FMT_ARGB, Surface as GfxSurface};
use img_pdn::{
    DocRef, LayerRef, PDNB_ADDITIVE, PDNB_COLORBURN, PDNB_COLORDODGE, PDNB_DARKEN, PDNB_DIFFERENCE,
    PDNB_GLOW, PDNB_LIGHTEN, PDNB_MULTIPLY, PDNB_NEGATION, PDNB_NORMAL, PDNB_OVERLAY, PDNB_REFLECT,
    PDNB_SCREEN, PDNB_XOR, PDU_CM, PDU_INCH, PDU_PIXEL,
};
use vpaint_core::{BlendMode, Document, Layer, Point, Rgba8, Surface};
use vpaint_io::{
    IoError, MAX_IMAGE_DIMENSION, MAX_PROJECT_FILE_BYTES, load_image, load_pdn, load_project,
    save_image, save_pdn, save_project,
};

// ---------------------------------------------------------------------------
// Independent jflib fixtures
// ---------------------------------------------------------------------------

struct SyntheticLayer {
    name: String,
    /// Straight-alpha RGBA pixels (converted to BGRA for jflib).
    colors: Vec<[u8; 4]>,
    opacity: u8,
    visible: u8,
    blend: u8,
}

fn gfx_surface(width: u32, height: u32, colors: &[[u8; 4]]) -> GfxSurface {
    assert_eq!(colors.len(), (width * height) as usize);
    let mut surface = GfxSurface::new(width as i32, height as i32, FMT_ARGB);
    let stride = surface.stride as usize;
    for y in 0..height as usize {
        for x in 0..width as usize {
            let [r, g, b, a] = colors[y * width as usize + x];
            let offset = y * stride + x * 4;
            surface.px[offset..offset + 4].copy_from_slice(&[b, g, r, a]);
        }
    }
    surface
}

fn synthetic_pdn(
    width: u32,
    height: u32,
    unit: u32,
    dpux: f64,
    dpuy: f64,
    icc: &[u8],
    layers: &[SyntheticLayer],
) -> Vec<u8> {
    let surfaces: Vec<GfxSurface> = layers
        .iter()
        .map(|layer| gfx_surface(width, height, &layer.colors))
        .collect();
    let refs: Vec<LayerRef> = surfaces
        .iter()
        .zip(layers.iter())
        .enumerate()
        .map(|(index, (surface, layer))| LayerRef {
            sf: surface,
            name: layer.name.as_bytes(),
            opacity: layer.opacity,
            visible: layer.visible,
            blend: layer.blend,
            isbg: u8::from(index == 0),
            meta: &[],
        })
        .collect();
    let doc = DocRef {
        w: width,
        h: height,
        unit,
        dpux,
        dpuy,
        layers: refs,
        nvc: &[],
        icc,
    };
    img_pdn::encode(&doc, None).expect("encode synthetic PDN")
}

fn pattern(width: u32, height: u32, seed: u8) -> Vec<[u8; 4]> {
    let mut colors = Vec::new();
    for y in 0..height {
        for x in 0..width {
            colors.push([
                (x as u8).wrapping_mul(31).wrapping_add(seed),
                (y as u8).wrapping_mul(47).wrapping_add(seed),
                ((x + y) as u8).wrapping_mul(19).wrapping_add(seed),
                ((x * 23 + y * 41 + seed as u32) % 256) as u8,
            ]);
        }
    }
    colors
}

fn write(dir: &TempDir, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.file(name);
    fs::write(&path, bytes).expect("write pdn");
    path
}

fn io_error(error: anyhow::Error) -> IoError {
    error
        .downcast::<IoError>()
        .unwrap_or_else(|other| panic!("expected IoError, got {other:?}"))
}

fn assert_layer(
    doc: &Document,
    index: usize,
    width: u32,
    height: u32,
    name: &str,
    expected: &[[u8; 4]],
) {
    let layer = &doc.layers()[index];
    assert_eq!(layer.name, name, "layer {index} name");
    assert_eq!(
        (layer.surface.width(), layer.surface.height()),
        (width, height)
    );
    assert_eq!(layer.surface.pixels().len(), expected.len());
    for (pixel_index, (pixel, color)) in layer.surface.pixels().iter().zip(expected).enumerate() {
        assert_eq!(
            pixel.to_array(),
            *color,
            "layer {index} pixel {pixel_index} (BGRA→RGBA / straight alpha)"
        );
    }
}

// ---------------------------------------------------------------------------
// Import: metadata, order, pixels, DPI
// ---------------------------------------------------------------------------

#[test]
fn import_maps_layer_order_names_opacity_visibility_blends_dpi_and_pixels() {
    let dir = TempDir::new("pdn-import-metadata");
    let (width, height) = (3, 2);
    let bottom = pattern(width, height, 1);
    let middle = pattern(width, height, 7);
    let top = vec![[10u8, 20, 30, 0]; 6];
    let pdn = synthetic_pdn(
        width,
        height,
        PDU_INCH,
        300.0,
        150.0,
        &[],
        &[
            SyntheticLayer {
                name: "Background".to_owned(),
                colors: bottom.clone(),
                opacity: 255,
                visible: 1,
                blend: PDNB_NORMAL,
            },
            SyntheticLayer {
                name: "Mittel Ä".to_owned(),
                colors: middle.clone(),
                opacity: 128,
                visible: 0,
                blend: PDNB_MULTIPLY,
            },
            SyntheticLayer {
                name: "Top".to_owned(),
                colors: top.clone(),
                opacity: 0,
                visible: 1,
                blend: PDNB_COLORBURN,
            },
        ],
    );
    let path = write(&dir, "metadata.pdn", &pdn);
    let doc = load_pdn(&path).expect("load synthetic PDN");
    assert_eq!(doc.name, "metadata");
    assert_eq!(doc.layers().len(), 3);
    assert!((doc.dpi_x() - 300.0).abs() < 0.01, "dpi x {}", doc.dpi_x());
    assert!((doc.dpi_y() - 150.0).abs() < 0.01, "dpi y {}", doc.dpi_y());

    assert_layer(&doc, 0, width, height, "Background", &bottom);
    assert_layer(&doc, 1, width, height, "Mittel Ä", &middle);
    assert_layer(&doc, 2, width, height, "Top", &top);

    let layers = doc.layers();
    assert!(layers[0].visible);
    assert_eq!(layers[0].opacity, 1.0);
    assert_eq!(layers[0].blend_mode, BlendMode::Normal);
    assert!(!layers[1].visible);
    assert!((layers[1].opacity - 128.0 / 255.0).abs() < 1e-6);
    assert_eq!(layers[1].blend_mode, BlendMode::Multiply);
    assert!(layers[2].visible);
    assert_eq!(layers[2].opacity, 0.0);
    assert_eq!(layers[2].blend_mode, BlendMode::ColorBurn);
}

#[test]
fn import_maps_all_fourteen_paint_net_blend_modes() {
    let dir = TempDir::new("pdn-import-blends");
    let modes: [(u8, BlendMode); 14] = [
        (PDNB_NORMAL, BlendMode::Normal),
        (PDNB_MULTIPLY, BlendMode::Multiply),
        (PDNB_ADDITIVE, BlendMode::Add),
        (PDNB_COLORBURN, BlendMode::ColorBurn),
        (PDNB_COLORDODGE, BlendMode::ColorDodge),
        (PDNB_REFLECT, BlendMode::Reflect),
        (PDNB_GLOW, BlendMode::Glow),
        (PDNB_OVERLAY, BlendMode::Overlay),
        (PDNB_DIFFERENCE, BlendMode::Difference),
        (PDNB_NEGATION, BlendMode::Negation),
        (PDNB_LIGHTEN, BlendMode::Lighten),
        (PDNB_DARKEN, BlendMode::Darken),
        (PDNB_SCREEN, BlendMode::Screen),
        (PDNB_XOR, BlendMode::Xor),
    ];
    let layers: Vec<SyntheticLayer> = modes
        .iter()
        .enumerate()
        .map(|(index, (pdn_blend, mode))| SyntheticLayer {
            name: format!("Modus {} ({mode:?})", index + 1),
            colors: vec![[index as u8, 0, 0, 255]; 2],
            opacity: 255,
            visible: 1,
            blend: *pdn_blend,
        })
        .collect();
    let pdn = synthetic_pdn(2, 1, PDU_INCH, 96.0, 96.0, &[], &layers);
    let path = write(&dir, "blends.pdn", &pdn);
    let doc = load_pdn(&path).expect("load blend PDN");
    assert_eq!(doc.layers().len(), 14);
    for (index, (_, expected)) in modes.iter().enumerate() {
        assert_eq!(doc.layers()[index].blend_mode, *expected, "blend {index}");
        assert_eq!(doc.layers()[index].name, layers[index].name);
    }
}

#[test]
fn import_converts_inch_centimeter_and_pixel_units_to_dpi() {
    let dir = TempDir::new("pdn-import-units");
    let layer = SyntheticLayer {
        name: "L".to_owned(),
        colors: vec![[1u8, 2, 3, 255]; 1],
        opacity: 255,
        visible: 1,
        blend: PDNB_NORMAL,
    };
    for (name, unit, dpux, dpuy, expected) in [
        ("inch.pdn", PDU_INCH, 144.0, 72.0, (144.0f32, 72.0f32)),
        ("cm.pdn", PDU_CM, 100.0, 50.0, (254.0, 127.0)),
        ("pixel.pdn", PDU_PIXEL, 300.0, 400.0, (96.0, 96.0)),
    ] {
        let pdn = synthetic_pdn(1, 1, unit, dpux, dpuy, &[], std::slice::from_ref(&layer));
        let path = write(&dir, name, &pdn);
        let doc = load_pdn(&path).expect("load PDN");
        assert!(
            (doc.dpi_x() - expected.0).abs() < 0.1 && (doc.dpi_y() - expected.1).abs() < 0.1,
            "{name}: dpi {:?} expected {expected:?}",
            doc.dpi()
        );
    }
}

#[test]
fn import_converts_srgb_icc_identity_and_keeps_pixels_for_corrupt_profiles() {
    let dir = TempDir::new("pdn-import-icc");
    let colors = pattern(3, 2, 5);
    let layer = SyntheticLayer {
        name: "ICC".to_owned(),
        colors: colors.clone(),
        opacity: 255,
        visible: 1,
        blend: PDNB_NORMAL,
    };
    if !vpaint_color::available() {
        eprintln!("[pdn] skipping ICC checks: liblcms2 is not available");
        return;
    }
    let Some(profile) = vpaint_color::srgb_profile_bytes() else {
        eprintln!("[pdn] skipping ICC checks: lcms2 could not serialize sRGB");
        return;
    };
    // An sRGB profile is a near-identity transform (<=1 LSB RGB, alpha exact).
    let pdn = synthetic_pdn(
        3,
        2,
        PDU_INCH,
        96.0,
        96.0,
        &profile,
        std::slice::from_ref(&layer),
    );
    let path = write(&dir, "srgb.pdn", &pdn);
    let doc = load_pdn(&path).expect("load sRGB ICC PDN");
    let loaded = &doc.layers()[0].surface;
    for (index, (before, after)) in colors.iter().zip(loaded.pixels()).enumerate() {
        assert_eq!(before[3], after.a, "alpha at pixel {index}");
        let after = after.to_array();
        for (channel, source) in before.iter().take(3).enumerate() {
            assert!(
                source.abs_diff(after[channel]) <= 1,
                "sRGB ICC pixel {index} channel {channel}: {source} vs {}",
                after[channel]
            );
        }
    }

    // A corrupt ICC profile is ignored (best effort): pixels stay byte-exact.
    let pdn = synthetic_pdn(
        3,
        2,
        PDU_INCH,
        96.0,
        96.0,
        b"this is not an ICC profile",
        std::slice::from_ref(&layer),
    );
    let path = write(&dir, "corrupt-icc.pdn", &pdn);
    let doc = load_pdn(&path).expect("load corrupt ICC PDN");
    assert_layer(&doc, 0, 3, 2, "ICC", &colors);
}

// ---------------------------------------------------------------------------
// Export / roundtrip
// ---------------------------------------------------------------------------

fn document_with_layers(count: usize) -> Document {
    let layers: Vec<Layer> = (0..count)
        .map(|index| {
            let mut surface = Surface::transparent(4, 3);
            for (pixel_index, color) in pattern(4, 3, (index * 37) as u8).into_iter().enumerate() {
                surface.set(
                    Point::new((pixel_index % 4) as i32, (pixel_index / 4) as i32),
                    Rgba8::new(color[0], color[1], color[2], color[3]),
                );
            }
            let mut layer = Layer::new(index as u64 + 1, format!("layer {index} ä"), surface);
            layer.opacity = 0.25 + index as f32 * 0.25;
            layer.visible = index % 2 == 0;
            layer.blend_mode = BlendMode::ALL[index % BlendMode::COUNT];
            layer
        })
        .collect();
    let mut doc = Document::from_layers(4, 3, "Roundtrip", layers).expect("document");
    doc.set_dpi(300.0, 150.0);
    doc
}

#[test]
fn roundtrip_preserves_one_two_and_three_layers_metadata_and_pixels() {
    let dir = TempDir::new("pdn-roundtrip");
    for count in [1usize, 2, 3] {
        let path = dir.file(&format!("roundtrip-{count}.pdn"));
        let doc = document_with_layers(count);
        save_pdn(&doc, &path).expect("save PDN");
        let loaded = load_pdn(&path).expect("load PDN");
        assert_eq!(loaded.layers().len(), count);
        assert_eq!(loaded.name, format!("roundtrip-{count}"));
        assert!(
            (loaded.dpi_x() - 300.0).abs() < 0.05,
            "dpi x {}",
            loaded.dpi_x()
        );
        assert!(
            (loaded.dpi_y() - 150.0).abs() < 0.05,
            "dpi y {}",
            loaded.dpi_y()
        );
        for (index, (actual, expected)) in loaded.layers().iter().zip(doc.layers()).enumerate() {
            assert_eq!(actual.name, expected.name, "layer {index} name");
            assert_eq!(actual.visible, expected.visible, "layer {index} visible");
            assert_eq!(
                actual.blend_mode, expected.blend_mode,
                "layer {index} blend"
            );
            assert!(
                (actual.opacity - expected.opacity).abs() <= 1.0 / 255.0 + 1e-6,
                "layer {index} opacity {} vs {}",
                actual.opacity,
                expected.opacity
            );
            let actual_pixels = actual.surface.pixels();
            let expected_pixels = expected.surface.pixels();
            assert_eq!(actual_pixels.len(), expected_pixels.len());
            for (pixel_index, (actual, expected)) in
                actual_pixels.iter().zip(expected_pixels).enumerate()
            {
                assert_eq!(
                    actual.a, expected.a,
                    "layer {index} pixel {pixel_index} alpha"
                );
                for channel in 0..3 {
                    let (actual, expected) =
                        (actual.to_array()[channel], expected.to_array()[channel]);
                    // The embedded sRGB ICC roundtrip may shift by one LSB.
                    assert!(
                        actual.abs_diff(expected) <= 1,
                        "layer {index} pixel {pixel_index} channel {channel}: \
                         {actual} vs {expected}"
                    );
                }
            }
        }
    }
}

#[test]
fn export_renders_groups_and_preserves_rendered_layer_metadata() {
    let dir = TempDir::new("pdn-groups");
    let mut doc = Document::new(5, 4);
    doc.active_layer_mut().surface = Surface::new(5, 4, Rgba8::opaque(10, 20, 30));
    let group = doc.add_group("Group");
    assert!(doc.add_layer_to_group(group, "Child A").is_some());
    assert!(doc.add_layer_to_group(group, "Child B").is_some());
    doc.layers_mut()[group].children_mut()[0].surface =
        Surface::new(5, 4, Rgba8::opaque(200, 100, 50));
    doc.layers_mut()[group].children_mut()[1].surface =
        Surface::new(5, 4, Rgba8::new(1, 2, 3, 128));
    doc.layers_mut()[group].opacity = 0.5;
    doc.layers_mut()[group].visible = false;
    doc.layers_mut()[group].blend_mode = BlendMode::Screen;
    let rendered = doc.render_layers();
    assert_eq!(rendered.len(), 2, "background + synthetic group layer");

    let path = dir.file("groups.pdn");
    save_pdn(&doc, &path).expect("save grouped PDN");
    let loaded = load_pdn(&path).expect("load grouped PDN");
    assert_eq!(loaded.layers().len(), rendered.len());
    for (index, expected) in rendered.iter().enumerate() {
        let actual = &loaded.layers()[index];
        assert_eq!(actual.name, expected.name, "rendered layer {index} name");
        assert_eq!(actual.visible, expected.visible);
        assert_eq!(actual.blend_mode, expected.blend_mode);
        assert!((actual.opacity - expected.opacity).abs() <= 1.0 / 255.0 + 1e-6);
        for (pixel_index, (actual, expected)) in actual
            .surface
            .pixels()
            .iter()
            .zip(expected.surface.pixels())
            .enumerate()
        {
            assert_eq!(
                actual.a, expected.a,
                "layer {index} pixel {pixel_index} alpha"
            );
            for channel in 0..3 {
                assert!(
                    actual.to_array()[channel].abs_diff(expected.to_array()[channel]) <= 1,
                    "layer {index} pixel {pixel_index} channel {channel}"
                );
            }
        }
    }
}

#[test]
fn export_is_atomic_rejects_image_export_and_routes_project_save() {
    let dir = TempDir::new("pdn-export");
    let path = dir.file("doc.pdn");
    let doc = document_with_layers(2);
    save_pdn(&doc, &path).expect("first save");
    save_pdn(&doc, &path).expect("second save");
    let entries: Vec<_> = fs::read_dir(dir.path())
        .expect("read dir")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(entries.len(), 1, "no temp file may remain: {entries:?}");

    // `save_project` routes `.pdn` through the PDN exporter.
    let project_path = dir.file("project.pdn");
    save_project(&doc, &project_path).expect("save_project routes .pdn");
    let loaded = load_project(&project_path).expect("load_project routes .pdn");
    assert_eq!(loaded.layers().len(), 2);
    assert!((loaded.dpi_x() - 300.0).abs() < 0.05);

    // `save_image` must still reject PDN export and create no file.
    let image_path = dir.file("image-out.pdn");
    match io_error(save_image(&doc, &image_path).expect_err("save_image rejects pdn")) {
        IoError::UnsupportedExtension { .. } => {}
        other => panic!("unexpected error: {other:?}"),
    }
    assert!(!image_path.exists());

    // `load_image` routes existing PDN files too.
    let via_image = load_image(&path).expect("load_image routes .pdn");
    assert_eq!(via_image.layers().len(), 2);
    assert_eq!(via_image.name, "doc");
}

// ---------------------------------------------------------------------------
// Decode errors / limits / name handling
// ---------------------------------------------------------------------------

#[test]
fn corrupt_pdn_data_is_a_decode_error_and_oversized_files_are_rejected() {
    let dir = TempDir::new("pdn-errors");
    for (name, bytes) in [
        ("empty.pdn", Vec::new()),
        ("garbage.pdn", b"definitely not a pdn file".to_vec()),
    ] {
        let path = write(&dir, name, &bytes);
        match io_error(load_pdn(&path).expect_err(name)) {
            IoError::PdnDecode { code } => assert!(code < 0, "jflib code {code}"),
            other => panic!("{name}: unexpected error: {other:?}"),
        }
    }
    // Truncating a valid file is rejected without panicking.
    let valid = synthetic_pdn(
        4,
        3,
        PDU_INCH,
        96.0,
        96.0,
        &[],
        &[SyntheticLayer {
            name: "Layer".to_owned(),
            colors: vec![[1u8, 2, 3, 255]; 12],
            opacity: 255,
            visible: 1,
            blend: PDNB_NORMAL,
        }],
    );
    let truncated = write(&dir, "truncated.pdn", &valid[..valid.len() / 2]);
    assert!(matches!(
        io_error(load_pdn(&truncated).expect_err("truncated")),
        IoError::PdnDecode { .. }
    ));
    // Missing file is a read error.
    assert!(matches!(
        io_error(load_pdn(&dir.file("missing.pdn")).expect_err("missing")),
        IoError::ReadFile { .. }
    ));
    // Files above the 1 GiB limit are rejected from metadata only (sparse).
    let sparse = dir.file("huge.pdn");
    let file = fs::File::create(&sparse).expect("create sparse");
    file.set_len(MAX_PROJECT_FILE_BYTES + 1).expect("set_len");
    match io_error(load_pdn(&sparse).expect_err("too large")) {
        IoError::PdnTooLarge { bytes, max, .. } => {
            assert_eq!(bytes, MAX_PROJECT_FILE_BYTES + 1);
            assert_eq!(max, MAX_PROJECT_FILE_BYTES);
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn import_rejects_oversized_dimensions_after_decode() {
    let dir = TempDir::new("pdn-dims");
    let width = MAX_IMAGE_DIMENSION + 1;
    let colors = vec![[1u8, 2, 3, 255]; width as usize];
    let pdn = synthetic_pdn(
        width,
        1,
        PDU_INCH,
        96.0,
        96.0,
        &[],
        &[SyntheticLayer {
            name: "Wide".to_owned(),
            colors,
            opacity: 255,
            visible: 1,
            blend: PDNB_NORMAL,
        }],
    );
    let path = write(&dir, "wide.pdn", &pdn);
    match io_error(load_pdn(&path).expect_err("width limit")) {
        IoError::DimensionTooLarge {
            width: found, max, ..
        } => {
            assert_eq!(found, width);
            assert_eq!(max, MAX_IMAGE_DIMENSION);
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn names_are_utf8_and_nul_is_sanitized_on_export() {
    let dir = TempDir::new("pdn-names");
    // UTF-8 names survive the jflib string roundtrip.
    let layer = SyntheticLayer {
        name: "gültig ä".to_owned(),
        colors: vec![[9u8, 8, 7, 255]; 1],
        opacity: 255,
        visible: 1,
        blend: PDNB_NORMAL,
    };
    let pdn = synthetic_pdn(
        1,
        1,
        PDU_INCH,
        96.0,
        96.0,
        &[],
        std::slice::from_ref(&layer),
    );
    let path = write(&dir, "utf8.pdn", &pdn);
    let doc = load_pdn(&path).expect("load utf8 name");
    assert_eq!(doc.layers()[0].name, "gültig ä");

    // Export sanitizes embedded NULs (NUL-terminated PDN strings) and keeps names.
    let mut exported = Document::new(2, 2);
    exported.layers_mut()[0].name = "Name\0with NUL".to_owned();
    let path = dir.file("nul.pdn");
    save_pdn(&exported, &path).expect("save NUL name");
    let loaded = load_pdn(&path).expect("load NUL name");
    assert!(!loaded.layers()[0].name.contains('\0'));
    assert!(loaded.layers()[0].name.contains("Name"));
    assert!(loaded.layers()[0].name.contains("with NUL"));
}
