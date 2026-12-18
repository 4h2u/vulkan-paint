//! QA for the clipboard extension (`task-340/341`): centered paste as a new
//! top-level layer, paste as a new tab/image, errors without an image, and the
//! Ctrl+Shift+V / Ctrl+Alt+V wiring, without changing existing clipboard
//! behavior.
//!
//! The real app helpers are bin-only; this suite mirrors
//! `ClipboardImage::new/validate`, `paste_surface`, `paste_surface_centered`
//! and `document_from_image`, and runs the app's clipboard/paste unit tests.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use vpaint_core::{Document, Point, Rgba8, Surface};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root")
}

// ---------------------------------------------------------------------------
// Mirrors of the clipboard helpers
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
struct ClipboardImage {
    width: usize,
    height: usize,
    bytes: Vec<u8>,
}

impl ClipboardImage {
    fn new(width: usize, height: usize, bytes: Vec<u8>) -> Option<Self> {
        let image = Self {
            width,
            height,
            bytes,
        };
        image.validate().then_some(image)
    }

    fn validate(&self) -> bool {
        self.width > 0
            && self.height > 0
            && self
                .width
                .checked_mul(self.height)
                .is_some_and(|pixels| pixels.checked_mul(4) == Some(self.bytes.len()))
    }
}

fn colored_image(width: usize, height: usize) -> ClipboardImage {
    let mut bytes = Vec::new();
    for y in 0..height {
        for x in 0..width {
            bytes.extend_from_slice(&[x as u8, y as u8, 9, 255]);
        }
    }
    ClipboardImage::new(width, height, bytes).expect("image")
}

fn paste_surface(image: &ClipboardImage, doc_width: u32, doc_height: u32) -> Option<Surface> {
    if !image.validate() || doc_width == 0 || doc_height == 0 {
        return None;
    }
    let mut surface = Surface::transparent(doc_width, doc_height);
    let copy_width = image.width.min(doc_width as usize);
    let copy_height = image.height.min(doc_height as usize);
    for y in 0..copy_height {
        for x in 0..copy_width {
            let index = (y * image.width + x) * 4;
            surface.set(
                Point::new(x as i32, y as i32),
                Rgba8::new(
                    image.bytes[index],
                    image.bytes[index + 1],
                    image.bytes[index + 2],
                    image.bytes[index + 3],
                ),
            );
        }
    }
    Some(surface)
}

fn paste_surface_centered(
    image: &ClipboardImage,
    doc_width: u32,
    doc_height: u32,
) -> Option<Surface> {
    if !image.validate() || doc_width == 0 || doc_height == 0 {
        return None;
    }
    let mut surface = Surface::transparent(doc_width, doc_height);
    let offset_x = (i64::from(doc_width) - image.width as i64) / 2;
    let offset_y = (i64::from(doc_height) - image.height as i64) / 2;
    let start_x = offset_x.max(0);
    let start_y = offset_y.max(0);
    let end_x = (offset_x + image.width as i64).min(i64::from(doc_width));
    let end_y = (offset_y + image.height as i64).min(i64::from(doc_height));
    for y in start_y..end_y {
        for x in start_x..end_x {
            let src_x = (x - offset_x) as usize;
            let src_y = (y - offset_y) as usize;
            let index = (src_y * image.width + src_x) * 4;
            surface.set(
                Point::new(x as i32, y as i32),
                Rgba8::new(
                    image.bytes[index],
                    image.bytes[index + 1],
                    image.bytes[index + 2],
                    image.bytes[index + 3],
                ),
            );
        }
    }
    Some(surface)
}

fn document_from_image(image: &ClipboardImage) -> Option<Document> {
    if !image.validate() {
        return None;
    }
    let width = image.width as u32;
    let height = image.height as u32;
    let surface = paste_surface(image, width, height)?;
    let mut document = Document::new(width, height);
    document.name = "Eingefügt".to_owned();
    document.active_layer_mut().surface = surface;
    document.active_layer_mut().name = "Eingefügt".to_owned();
    Some(document)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn centered_and_topleft_paste_surfaces_match_the_documented_offsets() {
    let image = colored_image(4, 2);
    // Centered in 10x6: offset (3,2).
    let centered = paste_surface_centered(&image, 10, 6).expect("centered");
    assert_eq!(centered.size(), vpaint_core::Size::new(10, 6));
    assert_eq!(
        centered.get(Point::new(3, 2)).map(|p| (p.r, p.g)),
        Some((0, 0))
    );
    assert_eq!(
        centered.get(Point::new(6, 3)).map(|p| (p.r, p.g)),
        Some((3, 1))
    );
    // Outside the pasted rectangle stays transparent.
    assert_eq!(centered.get(Point::new(0, 0)), Some(Rgba8::TRANSPARENT));
    assert_eq!(centered.get(Point::new(9, 5)), Some(Rgba8::TRANSPARENT));
    // Existing top-left paste keeps offset (0,0) and clips at doc bounds.
    let top_left = paste_surface(&image, 6, 4).expect("paste");
    assert_eq!(
        top_left.get(Point::new(0, 0)).map(|p| (p.r, p.g)),
        Some((0, 0))
    );
    assert_eq!(
        top_left.get(Point::new(3, 1)).map(|p| (p.r, p.g)),
        Some((3, 1))
    );
    assert_eq!(top_left.get(Point::new(4, 2)), Some(Rgba8::TRANSPARENT));
    // Larger image is clipped centered (negative offsets -> clipped edges).
    let large = colored_image(14, 10);
    let clipped = paste_surface_centered(&large, 6, 4).expect("clipped");
    assert_eq!(clipped.size(), vpaint_core::Size::new(6, 4));
    assert_eq!(
        clipped.get(Point::new(0, 0)).map(|p| (p.r, p.g)),
        Some((4, 3)),
        "centered clipping starts at source (4,3)"
    );
    assert_eq!(
        clipped.get(Point::new(5, 3)).map(|p| (p.r, p.g)),
        Some((9, 6))
    );
    // Likewise top-left clipping keeps the source origin.
    let clipped = paste_surface(&large, 6, 4).expect("clipped top-left");
    assert_eq!(
        clipped.get(Point::new(0, 0)).map(|p| (p.r, p.g)),
        Some((0, 0))
    );
    assert_eq!(
        clipped.get(Point::new(5, 3)).map(|p| (p.r, p.g)),
        Some((5, 3))
    );
}

#[test]
fn clipboard_image_validation_and_new_document() {
    // Validation: positive size and exactly w*h*4 bytes, overflow-safe.
    assert!(ClipboardImage::new(2, 2, vec![0; 16]).is_some());
    assert!(ClipboardImage::new(2, 2, vec![0; 15]).is_none());
    assert!(ClipboardImage::new(2, 2, vec![0; 17]).is_none());
    assert!(ClipboardImage::new(0, 2, Vec::new()).is_none());
    assert!(ClipboardImage::new(2, 0, Vec::new()).is_none());
    assert!(ClipboardImage::new(usize::MAX, 2, vec![0; 8]).is_none());
    // New-image document: 1:1 size, name and layer name "Eingefügt".
    let image = colored_image(5, 3);
    let document = document_from_image(&image).expect("document");
    assert_eq!((document.width(), document.height()), (5, 3));
    assert_eq!(document.name, "Eingefügt");
    assert_eq!(document.active_layer().name, "Eingefügt");
    assert_eq!(
        document
            .active_layer()
            .surface
            .get(Point::new(4, 2))
            .map(|p| (p.r, p.g)),
        Some((4, 2))
    );
    // Invalid image -> no document.
    let broken = ClipboardImage {
        width: 2,
        height: 2,
        bytes: vec![0; 8],
    };
    assert!(document_from_image(&broken).is_none());
    // Zero-sized documents reject pasting.
    assert!(paste_surface(&image, 0, 3).is_none());
    assert!(paste_surface_centered(&image, 3, 0).is_none());
}

#[test]
fn paste_actions_center_add_top_layer_one_history_and_errors_are_safe() {
    // Mirror of the insert/undo decision: a centered paste adds exactly one
    // top-level "Eingefügt" layer, one history entry, marks dirty/gpu_dirty.
    let image = colored_image(4, 2);
    let mut doc = Document::new(10, 6);
    let surface = paste_surface_centered(&image, doc.width(), doc.height()).expect("paste");
    let before_layers = doc.layers().len();
    let index = doc.add_layer("Eingefügt");
    doc.layers_mut()[index].surface = surface;
    assert_eq!(doc.layers().len(), before_layers + 1);
    assert_eq!(doc.layers().last().expect("layer").name, "Eingefügt");
    assert_eq!(doc.active_path(), &[doc.layers().len() - 1]);
    assert_eq!(
        doc.layers()
            .last()
            .expect("layer")
            .surface
            .get(Point::new(3, 2))
            .map(|p| (p.r, p.g)),
        Some((0, 0))
    );
    // Oversized-to-canvas is impossible here (clipping), but a zero-sized
    // canvas reports None and the app sets a status instead of panicking.
    assert!(paste_surface_centered(&image, 0, 0).is_none());
    // Real app tests cover the one-history-step/undo, top-level, dirty,
    // gpu_dirty, centered vs top-left and the error-without-image paths.
    let root = workspace_root();
    for filter in [
        "clipboard_paste_new_layer_is_above_active_and_has_two_mementos",
        "clipboard_new_image_opens_tab_and_error_without_image",
        "clipboard",
    ] {
        let output = Command::new("cargo")
            .args(["test", "-p", "vpaint-app", "--target-dir", "target", filter])
            .current_dir(&root)
            .output()
            .expect("cargo test -p vpaint-app clipboard");
        assert!(
            output.status.success(),
            "app test filter {filter} failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("test result: ok"),
            "filter {filter}:\n{stdout}"
        );
        assert!(
            !stdout.contains("test result: ok. 0 passed;"),
            "expected tests for filter {filter}:\n{stdout}"
        );
    }
}

#[test]
fn clipboard_shortcuts_and_existing_behavior_are_wired() {
    let root = workspace_root();
    let app = std::fs::read_to_string(root.join("crates/vpaint-app/src/app.rs")).expect("app.rs");
    let actions =
        std::fs::read_to_string(root.join("crates/vpaint-app/src/actions.rs")).expect("actions.rs");
    // Ctrl+Shift+V -> new centered layer, Ctrl+Alt+V -> new image/tab.
    let compact: String = app.split_whitespace().collect();
    assert!(compact.contains("paste_new_layer:ctrl&&shift&&!alt&&paste_released"));
    assert!(compact.contains("paste_new_image:ctrl&&alt&&!shift&&paste_released"));
    assert!(app.contains("self.paste_layer_from_clipboard_new_layer()"));
    assert!(app.contains("self.paste_clipboard_as_new_image()"));
    // Existing clipboard functions remain present and wired.
    for function in [
        "import_clipboard_image_as_layer",
        "paste_layer_from_clipboard_new_layer",
        "paste_clipboard_as_new_image",
        "paste_layer_from_clipboard",
        "copy_active_layer_to_clipboard",
        "copy_merged_to_clipboard",
        "cut_active_layer_to_clipboard",
    ] {
        assert!(
            actions.contains(&format!("fn {function}")) || actions.contains(function),
            "existing clipboard function missing: {function}"
        );
    }
    // Centered/new-image paths set a status on errors instead of panicking.
    assert!(actions.contains("Paste into new layer: {message}"));
    assert!(actions.contains("Paste as new image: {message}"));
    assert!(actions.contains("no image in the clipboard"));
}
