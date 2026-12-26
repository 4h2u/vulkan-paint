//! Editor application state and eframe integration.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui;
use vpaint_core::{
    CanvasAnchor, ContentFillOptions, Document, DocumentSnapshot, EffectSpec, GradientKind,
    History, Layer, LayerId, LiquifyMode, LiquifyOptions, Point, Rect, Rgba8, Selection,
    SelectionCombineMode, ShapeStyle, Surface, Tool,
    blend::BlendMode,
    brush::{BrushKind, BrushSettings},
    surface::ResampleFilter,
};

use crate::{
    actions,
    effects::{
        AtkinsonParams, BayerParams, BevelParams, BlackAndWhiteParams, BleachParams,
        BlockShiftParams, BlueNoiseParams, BlurParams, BrightnessContrastParams, BulgeParams,
        ChromaticParams, CloudsParams, ColorBalanceParams, ColorTransferParams, ColorizeParams,
        CubeLutParams, CurvesParams, CyanotypeParams, DentsParams, DesaturateParams,
        DropShadowParams, DuotoneParams, EdgeDetectParams, EmbossParams, ExposureParams,
        FloydSteinbergParams, FragmentBlurParams, FrostedParams, GlowParams, GradientMapParams,
        HalftoneParams, HighlightsShadowsParams, HistogramMatchParams, HueSaturationParams,
        InkSketchParams, JuliaFractalParams, KaleidoscopeParams, LensParams, LevelsParams,
        MandelbrotParams, MedianBlurParams, MirrorParams, MotionBlurParams, NeonfyParams,
        NightParams, NoiseParams, OffsetParams, OilPaintParams, OklchTintParams, OutlineParams,
        PaletteDitherParams, PaletteMapParams, PencilSketchParams, PixelateParams,
        PolarInversionParams, PosterizeParams, RadialBlurParams, RedEyeParams, ReduceNoiseParams,
        RippleParams, ScanlinesParams, SelectiveChromaParams, SharpenParams, ShearParams,
        SliceParams, SoftenParams, SolarizeParams, SplitToneParams, SurfaceBlurParams,
        TemperatureTintParams, ThermalParams, ThresholdParams, TileParams, TwistParams,
        VibranceParams, VignetteParams, WaveParams, ZoomBlurParams,
    },
    glitch_ui::GlitchDialogs,
    gpu::GpuBridge,
    selection_ui::DEFAULT_FEATHER_RADIUS,
    settings::PersistedSettings,
};

pub(crate) const MIN_ZOOM: f32 = 0.05;
pub(crate) const MAX_ZOOM: f32 = 32.0;

/// Selectable save format in the Save As / Export dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SaveFormat {
    Png,
    Jpeg,
    Webp,
    Bmp,
    Gif,
    Vpaint,
    Pdn,
}

impl SaveFormat {
    pub(crate) const SAVE_ALL: [Self; 7] = [
        Self::Png,
        Self::Jpeg,
        Self::Webp,
        Self::Bmp,
        Self::Gif,
        Self::Vpaint,
        Self::Pdn,
    ];
    pub(crate) const EXPORT: [Self; 5] = [Self::Png, Self::Jpeg, Self::Webp, Self::Bmp, Self::Gif];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::Webp => "WebP",
            Self::Bmp => "BMP",
            Self::Gif => "GIF",
            Self::Vpaint => "VPaint project",
            Self::Pdn => "Paint.NET (.pdn)",
        }
    }

    pub(crate) const fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
            Self::Bmp => "bmp",
            Self::Gif => "gif",
            Self::Vpaint => "vpaint",
            Self::Pdn => "pdn",
        }
    }

    pub(crate) fn from_filename(name: &str) -> Self {
        let ext = std::path::Path::new(name)
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match ext.as_str() {
            "vpaint" => Self::Vpaint,
            "pdn" => Self::Pdn,
            "jpg" | "jpeg" => Self::Jpeg,
            "webp" => Self::Webp,
            "bmp" => Self::Bmp,
            "gif" => Self::Gif,
            "png" => Self::Png,
            _ => Self::Png,
        }
    }
}

/// Replaces a file name's extension (keeps the rest of the name).
pub(crate) fn save_filename_with_format(name: &str, format: SaveFormat) -> String {
    let mut path = std::path::PathBuf::from(name);
    path.set_extension(format.extension());
    path.to_string_lossy().into_owned()
}

/// Simple file dialog without a native file picker (no `rfd`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileDialog {
    Open,
    SaveAs,
    Export,
    ImportLayer,
    ExportPdf,
    SavePdn,
    ImportFont,
}

impl FileDialog {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Open => "Open file",
            Self::SaveAs => "Save as",
            Self::Export => "Export as image",
            Self::ImportLayer => "Import image as layer",
            Self::ExportPdf => "Export as PDF",
            Self::SavePdn => "Save as Paint.NET (.pdn)",
            Self::ImportFont => "Add custom font",
        }
    }

    pub(crate) fn hint(self) -> &'static str {
        match self {
            Self::Open => "Path to .png/.jpg/.jpeg/.webp/.bmp/.gif or .vpaint (Enter = open)",
            Self::SaveAs => {
                "Choose a format (default PNG; VPaint saves layers) and a file name (Enter = save)"
            }
            Self::Export => "Target path for an image, default extension .png (Enter = export)",
            Self::ImportLayer => {
                "Path to an image (.png/.jpg/.jpeg/.webp/.bmp/.gif) inserted as a new layer on top (Enter = import)"
            }
            Self::ExportPdf => {
                "Target path for a PDF, default extension .pdf (Enter = continue to page size/margin)"
            }
            Self::SavePdn => {
                "Target path for a Paint.NET container, default extension .pdn (Enter = save)"
            }
            Self::ImportFont => "Path to a .ttf/.otf font file to add to the font selector",
        }
    }

    /// Extensions the file browser shows for this dialog.
    pub(crate) fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Open => &[
                "vpaint", "pdn", "ora", "psd", "png", "jpg", "jpeg", "webp", "bmp", "gif",
            ],
            Self::SaveAs => &["vpaint", "png", "jpg", "jpeg", "webp", "bmp", "gif", "pdn"],
            Self::Export => &["png", "jpg", "jpeg", "webp", "bmp", "gif"],
            Self::ImportLayer => &["ora", "psd", "png", "jpg", "jpeg", "webp", "bmp", "gif"],
            Self::ExportPdf => &["pdf"],
            Self::SavePdn => &["pdn"],
            Self::ImportFont => &["ttf", "otf"],
        }
    }

    /// Tiles, places and preview. Save/export stay as a list.
    pub(crate) fn shows_image_wizard(self) -> bool {
        matches!(self, Self::Open | Self::ImportLayer)
    }

    pub(crate) fn confirm_label(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::SaveAs => "Save",
            Self::Export => "Export",
            Self::ImportLayer => "Import",
            Self::ExportPdf => "PDF",
            Self::SavePdn => "Save",
            Self::ImportFont => "Add",
        }
    }
}

/// Action that still needs confirmation because of unsaved changes.
#[derive(Clone, Debug)]
pub(crate) enum PendingAction {
    OpenInActiveTab(PathBuf),
    CloseTab(usize),
    Quit,
}

/// An oversized paste waits for Expand/Keep/Cancel. Position and internal
/// mask geometry were already computed from the original view.
#[derive(Clone)]
pub(crate) struct PendingPaste {
    pub(crate) image: crate::clipboard::ClipboardImage,
    pub(crate) copied: Option<crate::clipboard::ClipboardCopy>,
    pub(crate) into_new_layer: bool,
    pub(crate) at: Point,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PasteCanvasChoice {
    Expand,
    Keep,
    Cancel,
}

/// Immediately active paste/move transform. The already pasted pixels and
/// their selection stay visible; every gesture re-renders from the original data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PasteGeometryKey {
    angle: u32,
    scale_x: u32,
    scale_y: u32,
    shear_x: u32,
    shear_y: u32,
    perspective: u32,
    nearest: bool,
    pub(crate) coarse: bool,
}

#[derive(Clone)]
pub(crate) struct CachedPasteTransform {
    pub(crate) key: PasteGeometryKey,
    pub(crate) content: Surface,
    pub(crate) selection: vpaint_core::Selection,
    pub(crate) can_translate: bool,
    pub(crate) composited: Option<Surface>,
}

#[derive(Clone)]
pub(crate) struct PasteTransform {
    pub(crate) content: Surface,
    pub(crate) mask: Surface,
    pub(crate) layer_base: Surface,
    pub(crate) layer_path: Vec<usize>,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) angle: f32,
    pub(crate) scale_x: f32,
    pub(crate) scale_y: f32,
    pub(crate) shear_x: f32,
    pub(crate) shear_y: f32,
    pub(crate) perspective: f32,
    pub(crate) nearest: bool,
    pub(crate) snap_transform: bool,
    pub(crate) coarse_preview: bool,
    pub(crate) previous_tool: Tool,
    pub(crate) previous_dirty: bool,
    pub(crate) history_undo_len: usize,
    pub(crate) cache: Option<CachedPasteTransform>,
    pub(crate) applied_bounds: Option<vpaint_core::Rect>,
    pub(crate) applied_key: Option<PasteGeometryKey>,
    base_uniform: bool,
    pub(crate) geometry_rebuilds: u64,
    /// Original selection before the text transform was applied (for text editing).
    pub(crate) original_selection: Option<vpaint_core::Selection>,
    /// Document position of the content bitmap's top-left at identity.
    /// Text live-edits use this so glyph bearings stay anchored to the click.
    pub(crate) content_origin: Point,
    /// `true` for a floating text stamp. Shape and paste transforms must not
    /// be rewritten by the text dialog.
    pub(crate) is_text: bool,
}

#[derive(Clone, PartialEq)]
pub(crate) struct FloatingShapeKey {
    pub(crate) style: ShapeStyle,
    pub(crate) stroke_width: u32,
    pub(crate) color: [u8; 4],
    pub(crate) corner_radius: u32,
    pub(crate) curve_bend: u32,
}
#[derive(Clone)]
pub(crate) struct FloatingShape {
    pub(crate) tool: Tool,
    pub(crate) start: Point,
    pub(crate) current: Point,
    pub(crate) points: Vec<Point>,
    pub(crate) selection: Option<Selection>,
    pub(crate) key: FloatingShapeKey,
}

#[derive(Clone)]
pub(crate) struct AnimationFrame {
    pub(crate) document: Document,
    pub(crate) delay_ms: u32,
}

impl PasteTransform {
    pub(crate) fn new(
        content: Surface,
        selection: &vpaint_core::Selection,
        layer_base: Surface,
        layer_path: Vec<usize>,
        at: Point,
        previous_tool: Tool,
        previous_dirty: bool,
        history_undo_len: usize,
    ) -> Self {
        Self::with_original_selection(
            content,
            selection,
            layer_base,
            layer_path,
            at,
            previous_tool,
            previous_dirty,
            history_undo_len,
            None,
        )
    }

    pub(crate) fn with_original_selection(
        content: Surface,
        selection: &vpaint_core::Selection,
        layer_base: Surface,
        layer_path: Vec<usize>,
        at: Point,
        previous_tool: Tool,
        previous_dirty: bool,
        history_undo_len: usize,
        original_selection: Option<vpaint_core::Selection>,
    ) -> Self {
        let bounds = selection.bounds().unwrap_or(vpaint_core::geom::Rect::new(
            0,
            0,
            content.width(),
            content.height(),
        ));
        let mut mask = Surface::transparent(bounds.width, bounds.height);
        for y in bounds.y..bounds.bottom() {
            for x in bounds.x..bounds.right() {
                let coverage = selection.coverage(Point::new(x, y));
                mask.set(
                    Point::new(x - bounds.x, y - bounds.y),
                    Rgba8::new(0, 0, 0, coverage),
                );
            }
        }
        let initial_bounds = vpaint_core::Rect::new(at.x, at.y, content.width(), content.height());
        let base_uniform = layer_base
            .pixels()
            .first()
            .is_none_or(|first| layer_base.pixels().iter().all(|pixel| pixel == first));
        Self {
            content,
            mask,
            layer_base,
            layer_path,
            x: at.x as f32,
            y: at.y as f32,
            angle: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            shear_x: 0.0,
            shear_y: 0.0,
            perspective: 0.0,
            nearest: false,
            snap_transform: true,
            coarse_preview: false,
            previous_tool,
            previous_dirty,
            history_undo_len,
            cache: None,
            applied_bounds: Some(initial_bounds),
            applied_key: None,
            base_uniform,
            geometry_rebuilds: 0,
            original_selection,
            content_origin: at,
            is_text: false,
        }
    }

    fn map_local_offset(&self, u: f32, v: f32) -> (f32, f32) {
        let (cx, cy) = self.center();
        let (sin, cos) = self.angle.to_radians().sin_cos();
        let half_w = (self.content.width() as f32 / 2.0).max(1.0);
        let w = (1.0 + self.perspective * u / half_w).max(0.1);
        (
            cx + (cos * u + (self.shear_x - sin) * v) * self.scale_x / w,
            cy + ((sin + self.shear_y * cos) * u + cos * v) * self.scale_y / w,
        )
    }

    /// Document position of a point in unscaled content pixels (top-left origin).
    pub(crate) fn document_point_for_local(&self, local_x: f32, local_y: f32) -> (f32, f32) {
        let u = local_x - self.content.width() as f32 / 2.0;
        let v = local_y - self.content.height() as f32 / 2.0;
        self.map_local_offset(u, v)
    }

    /// Moves `x`/`y` so `local` lands on `doc` under the current transform.
    /// Content size must already be the size that will be transformed.
    pub(crate) fn place_local_point_at(
        &mut self,
        local_x: f32,
        local_y: f32,
        doc_x: f32,
        doc_y: f32,
    ) {
        let u = local_x - self.content.width() as f32 / 2.0;
        let v = local_y - self.content.height() as f32 / 2.0;
        let (sin, cos) = self.angle.to_radians().sin_cos();
        let half_w = (self.content.width() as f32 / 2.0).max(1.0);
        let w = (1.0 + self.perspective * u / half_w).max(0.1);
        let offset_x = (cos * u + (self.shear_x - sin) * v) * self.scale_x / w;
        let offset_y = ((sin + self.shear_y * cos) * u + cos * v) * self.scale_y / w;
        let cx = doc_x - offset_x;
        let cy = doc_y - offset_y;
        self.x = cx - self.content.width() as f32 * self.scale_x / 2.0;
        self.y = cy - self.content.height() as f32 * self.scale_y / 2.0;
    }

    fn geometry_key(&self) -> PasteGeometryKey {
        PasteGeometryKey {
            angle: self.angle.to_bits(),
            scale_x: self.scale_x.to_bits(),
            scale_y: self.scale_y.to_bits(),
            shear_x: self.shear_x.to_bits(),
            shear_y: self.shear_y.to_bits(),
            perspective: self.perspective.to_bits(),
            nearest: self.nearest,
            coarse: self.coarse_preview,
        }
    }

    pub(crate) fn cached_transform(&mut self) -> CachedPasteTransform {
        let key = self.geometry_key();
        if self.cache.as_ref().is_some_and(|cache| cache.key == key) {
            return self.cache.take().expect("cache");
        }
        let identity = self.angle == 0.0
            && self.scale_x == 1.0
            && self.scale_y == 1.0
            && self.shear_x == 0.0
            && self.shear_y == 0.0
            && self.perspective == 0.0;
        let content = if identity {
            self.content.clone()
        } else if self.coarse_preview {
            vpaint_core::document::transform_surface_freeform_preview_xy(
                &self.content,
                self.angle,
                self.scale_x,
                self.scale_y,
                self.shear_x,
                self.shear_y,
                self.perspective,
                self.nearest,
                262_144,
            )
            .map(|(surface, _, _)| surface)
            .unwrap_or_else(|| self.content.clone())
        } else {
            vpaint_core::document::transform_surface_freeform_xy(
                &self.content,
                self.angle,
                self.scale_x,
                self.scale_y,
                self.shear_x,
                self.shear_y,
                self.perspective,
                self.nearest,
            )
            .map(|(surface, _, _)| surface)
            .unwrap_or_else(|| self.content.clone())
        };
        let mask = if identity {
            self.mask.clone()
        } else if self.coarse_preview {
            vpaint_core::document::transform_surface_freeform_preview_xy(
                &self.mask,
                self.angle,
                self.scale_x,
                self.scale_y,
                self.shear_x,
                self.shear_y,
                self.perspective,
                self.nearest,
                262_144,
            )
            .map(|(surface, _, _)| surface)
            .unwrap_or_else(|| self.mask.clone())
        } else {
            vpaint_core::document::transform_surface_freeform_xy(
                &self.mask,
                self.angle,
                self.scale_x,
                self.scale_y,
                self.shear_x,
                self.shear_y,
                self.perspective,
                self.nearest,
            )
            .map(|(surface, _, _)| surface)
            .unwrap_or_else(|| self.mask.clone())
        };
        let coverage: Vec<u8> = mask.pixels().iter().map(|pixel| pixel.a).collect();
        let selection = vpaint_core::Selection::from_mask(mask.width(), mask.height(), coverage)
            .unwrap_or_else(|| vpaint_core::Selection::empty(mask.width(), mask.height()));
        self.geometry_rebuilds += 1;
        // copy_from(content) replaces the whole destination with the
        // transformed content. That is only safe when the content is opaque,
        // or when it was pre-composited over a uniform layer base. Especially
        // during coarse shear/perspective previews, copying transparent content
        // would otherwise punch checkerboard holes into the background.
        let content_opaque = content.pixels().iter().all(|pixel| pixel.a == 255);
        let can_translate = self.base_uniform || content_opaque;
        let composited = if self.base_uniform && content.pixels().iter().any(|pixel| pixel.a != 255)
        {
            let base = self
                .layer_base
                .pixels()
                .first()
                .copied()
                .unwrap_or(Rgba8::TRANSPARENT);
            let mut composited = content.clone();
            for pixel in composited.pixels_mut() {
                *pixel = vpaint_core::blend_over(base, *pixel, BlendMode::Normal, 1.0);
            }
            Some(composited)
        } else {
            None
        };
        self.cache = Some(CachedPasteTransform {
            key,
            content,
            selection,
            can_translate,
            composited,
        });
        self.cache.take().expect("cache")
    }

    pub(crate) fn center(&self) -> (f32, f32) {
        (
            self.x + self.content.width() as f32 * self.scale_x / 2.0,
            self.y + self.content.height() as f32 * self.scale_y / 2.0,
        )
    }

    pub(crate) fn corners(&self) -> [(f32, f32); 4] {
        let hw = self.content.width() as f32 / 2.0;
        let hh = self.content.height() as f32 / 2.0;
        [
            self.map_local_offset(-hw, -hh),
            self.map_local_offset(hw, -hh),
            self.map_local_offset(hw, hh),
            self.map_local_offset(-hw, hh),
        ]
    }

    pub(crate) fn rotate_handle(&self, reach: f32) -> (f32, f32) {
        let [(tl_x, tl_y), (tr_x, tr_y), _, _] = self.corners();
        let edge_x = tr_x - tl_x;
        let edge_y = tr_y - tl_y;
        let len = (edge_x * edge_x + edge_y * edge_y).sqrt().max(1e-3);
        (
            (tl_x + tr_x) / 2.0 + edge_y / len * reach,
            (tl_y + tr_y) / 2.0 - edge_x / len * reach,
        )
    }
}

/// Active magic-wand transaction for live tolerance without new clicks.
#[derive(Clone)]
pub(crate) struct MagicWandLive {
    pub(crate) seed: Point,
    pub(crate) mode: SelectionCombineMode,
    pub(crate) base_selection: Option<Selection>,
    pub(crate) recorded: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SelectionPreviewKind {
    Feather,
    Transform,
}

/// Ausgangszustand eines modalen Selection-Live-Dialogs. Vorschauen erzeugen
/// no history yet; Apply/Cancel decide the transaction.
#[derive(Clone)]
pub(crate) struct SelectionPreview {
    pub(crate) kind: SelectionPreviewKind,
    pub(crate) before: DocumentSnapshot,
    pub(crate) previous_dirty: bool,
}

/// Finished recolor stroke from which tolerance/target can be recomputed
/// live. The original history snapshot stays unchanged.
#[derive(Clone)]
pub(crate) struct RecolorLive {
    pub(crate) layer_path: Vec<usize>,
    pub(crate) base_surface: Surface,
    pub(crate) points: Vec<Point>,
    pub(crate) target: Rgba8,
    pub(crate) color: Rgba8,
    pub(crate) selection: Option<Selection>,
    pub(crate) settings: BrushSettings,
}

#[derive(Clone, Copy)]
pub(crate) enum PasteTransformDrag {
    Move {
        last: egui::Pos2,
    },
    Scale {
        handle: usize,
        anchor: (f32, f32),
        start_vector: (f32, f32),
        start_scale_x: f32,
        start_scale_y: f32,
    },
    Rotate {
        start_pointer_angle: f32,
        start_angle: f32,
    },
}

/// In-progress brush stroke.
pub(crate) struct Stroke {
    pub(crate) last: Point,
    pub(crate) kind: BrushKind,
    pub(crate) color: Rgba8,
    pub(crate) smudge: Option<vpaint_core::brush::SmudgeCarry>,
    pub(crate) filter: Option<vpaint_core::brush::FilterBrush>,
    pub(crate) healing: bool,
    pub(crate) liquify: bool,
}

/// In-progress recolor stroke (the target color has been sampled).
pub(crate) struct RecolorStroke {
    pub(crate) last: Point,
    /// Snapshot before the first dab that actually changes pixels (lazy history).
    pub(crate) before: Option<DocumentSnapshot>,
    pub(crate) live: RecolorLive,
}

/// Default tolerance of the recolor tool (0..=255).
pub(crate) const DEFAULT_RECOLOR_TOLERANCE: u8 = 24;

/// In-progress clone-stamp stroke: the source is a snapshot of the active layer
/// at stroke start (no feedback from the stamp's own dabs).
pub(crate) struct CloneStroke {
    pub(crate) source: Surface,
    /// Source anchor minus the first destination point; constant for the stroke.
    pub(crate) offset: Point,
    /// Last painted target point.
    pub(crate) last: Point,
    /// Snapshot before the first stamp that actually changes pixels (for history);
    /// stays `None` once the undo step has already been written.
    pub(crate) before: Option<DocumentSnapshot>,
}

/// In-progress drag operation on the canvas.
pub(crate) enum DragState {
    Select {
        start: Point,
        current: Point,
    },
    Lasso {
        points: Vec<Point>,
        current: Point,
    },
    Move {
        start: Point,
        path: Vec<usize>,
        base: Surface,
        recorded: bool,
        /// With an active selection: lifted pixels instead of a whole-layer move.
        lifted: Option<crate::ops::LiftedSelection>,
        work: Surface,
        last_dx: i32,
        last_dy: i32,
        content_bounds: Option<Rect>,
    },
    Shape {
        start: Point,
        current: Point,
    },
    Gradient {
        start: Point,
        current: Point,
    },
    /// Crop to the dragged rectangle.
    Crop {
        start: Point,
        current: Point,
    },
    /// MoveSelection: move the mask (one history step on release).
    MoveSelection {
        start: Point,
        current: Point,
        base: vpaint_core::selection::Selection,
        before: DocumentSnapshot,
        moved: bool,
    },
    Guide {
        vertical: bool,
    },
    Measure {
        start: Point,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Guide {
    pub(crate) vertical: bool,
    pub(crate) position: f32,
}

/// Toggleable UI panels (F5–F9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PanelKind {
    Tools,
    History,
    Layers,
    Colors,
    Settings,
}

impl PanelKind {
    pub(crate) const ALL: [Self; 5] = [
        Self::Tools,
        Self::History,
        Self::Layers,
        Self::Colors,
        Self::Settings,
    ];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Tools => "Toolbar",
            Self::History => "History",
            Self::Layers => "Layers",
            Self::Colors => "Colors",
            Self::Settings => "Settings",
        }
    }

    pub(crate) const fn function_key(self) -> egui::Key {
        match self {
            Self::Tools => egui::Key::F5,
            Self::History => egui::Key::F6,
            Self::Layers => egui::Key::F7,
            Self::Colors => egui::Key::F8,
            Self::Settings => egui::Key::F9,
        }
    }
}

/// One document tab: document, history and view/file metadata.
#[derive(Clone)]
pub(crate) struct DocumentSession {
    pub(crate) doc: Document,
    pub(crate) history: History,
    pub(crate) path: Option<PathBuf>,
    pub(crate) dirty: bool,
    pub(crate) zoom: f32,
    pub(crate) offset: egui::Vec2,
    pub(crate) fit_pending: bool,
    pub(crate) name: String,
    /// Uncommitted paste/move/text/shape. Kept with the tab so switching away
    /// does not commit the pixels or drop the original layer underneath.
    pub(crate) paste_transform: Option<PasteTransform>,
    pub(crate) paste_move_pending: bool,
    pub(crate) floating_shape: Option<FloatingShape>,
}

/// Live effect preview: base document + last applied spec.
pub(crate) struct LiveEffectPreview {
    /// State before the preview; restored on Apply/Cancel.
    pub(crate) base: Document,
    pub(crate) last_spec: EffectSpec,
    pub(crate) last_update: std::time::Instant,
}

/// Minimum gap between two live-preview updates.
pub(crate) const LIVE_EFFECT_PREVIEW_INTERVAL: std::time::Duration =
    std::time::Duration::from_millis(50);

/// `true` when enough time has passed since `last_update` for an update.
pub(crate) fn live_effect_preview_due(
    last_update: std::time::Instant,
    now: std::time::Instant,
) -> bool {
    now.duration_since(last_update) >= LIVE_EFFECT_PREVIEW_INTERVAL
}

/// Parameters of the text dialog; rasterization is in [`crate::text`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextParams {
    pub(crate) text: String,
    pub(crate) size: f32,
    pub(crate) color: Rgba8,
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) align: crate::text::TextAlign,
    /// Font family (system family or “DejaVu Sans”).
    pub(crate) family: String,
}

impl Default for TextParams {
    fn default() -> Self {
        Self {
            text: String::new(),
            size: 32.0,
            color: Rgba8::WHITE,
            bold: false,
            italic: false,
            align: crate::text::TextAlign::Left,
            family: crate::text::default_family().to_owned(),
        }
    }
}

impl TextParams {
    /// Clamps the size into the supported range and replaces NaN.
    pub(crate) fn sanitized(&self) -> Self {
        let size = if self.size.is_nan() {
            32.0
        } else {
            self.size
                .clamp(crate::text::MIN_TEXT_SIZE, crate::text::MAX_TEXT_SIZE)
        };
        Self {
            text: self.text.clone(),
            size,
            color: self.color,
            bold: self.bold,
            italic: self.italic,
            align: self.align,
            family: if self.family.trim().is_empty() {
                crate::text::default_family().to_owned()
            } else {
                self.family.trim().to_owned()
            },
        }
    }
}

/// State of the “Resize image…” dialog.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ResizeDialogState {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) keep_aspect: bool,
    pub(crate) filter: ResampleFilter,
    /// Resolution (DPI) for the scaled image.
    pub(crate) dpi_x: f32,
    pub(crate) dpi_y: f32,
    /// Width/height when the dialog opens; basis for the aspect-ratio lock.
    aspect: f32,
}

impl ResizeDialogState {
    pub(crate) fn new(width: u32, height: u32) -> Self {
        let width = width.max(1);
        let height = height.max(1);
        Self {
            width,
            height,
            keep_aspect: true,
            filter: ResampleFilter::Bilinear,
            dpi_x: 96.0,
            dpi_y: 96.0,
            aspect: width as f32 / height as f32,
        }
    }

    /// Like [`Self::new`], and also sets the DPI values (sanitized).
    pub(crate) fn with_dpi(width: u32, height: u32, dpi_x: f32, dpi_y: f32) -> Self {
        let mut state = Self::new(width, height);
        state.set_dpi(dpi_x, dpi_y);
        state
    }

    pub(crate) fn set_dpi(&mut self, dpi_x: f32, dpi_y: f32) {
        self.dpi_x = sanitize_dpi(dpi_x);
        self.dpi_y = sanitize_dpi(dpi_y);
    }

    /// Valid image edge: 1..=`vpaint_io::MAX_IMAGE_DIMENSION`.
    pub(crate) fn clamp_dimension(value: u32) -> u32 {
        value.clamp(1, vpaint_io::MAX_IMAGE_DIMENSION)
    }

    /// Set the width; with the lock on, the height follows from the aspect ratio
    /// nachgezogen.
    pub(crate) fn width_changed(&mut self, width: u32) {
        self.width = Self::clamp_dimension(width);
        if self.keep_aspect {
            let height = (self.width as f32 / self.aspect).round().max(1.0) as u32;
            self.height = Self::clamp_dimension(height);
        }
    }

    /// Set the height; with the lock on, the width is updated to match.
    pub(crate) fn height_changed(&mut self, height: u32) {
        self.height = Self::clamp_dimension(height);
        if self.keep_aspect {
            let width = (self.height as f32 * self.aspect).round().max(1.0) as u32;
            self.width = Self::clamp_dimension(width);
        }
    }

    /// Toggle the aspect-ratio lock; when turning it on, the current
    /// width is kept and the height is adjusted.
    pub(crate) fn set_keep_aspect(&mut self, keep: bool) {
        self.keep_aspect = keep;
        if keep {
            self.width_changed(self.width);
        }
    }

    pub(crate) fn is_valid(&self) -> bool {
        let max = vpaint_io::MAX_IMAGE_DIMENSION;
        (1..=max).contains(&self.width) && (1..=max).contains(&self.height)
    }

    pub(crate) fn request(&self) -> Option<(u32, u32, ResampleFilter, f32, f32)> {
        self.is_valid().then_some((
            self.width,
            self.height,
            self.filter,
            sanitize_dpi(self.dpi_x),
            sanitize_dpi(self.dpi_y),
        ))
    }
}

/// State of the “Layer properties” dialog.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LayerPropertiesState {
    pub(crate) path: Vec<usize>,
    pub(crate) name: String,
    pub(crate) visible: bool,
    pub(crate) opacity: f32,
    pub(crate) blend: BlendMode,
}

impl Default for LayerPropertiesState {
    fn default() -> Self {
        Self {
            path: Vec::new(),
            name: String::new(),
            visible: true,
            opacity: 1.0,
            blend: BlendMode::Normal,
        }
    }
}

impl LayerPropertiesState {
    pub(crate) fn from_layer(path: &[usize], layer: &Layer) -> Self {
        Self {
            path: path.to_vec(),
            name: layer.name.clone(),
            visible: layer.visible,
            opacity: layer.opacity,
            blend: layer.blend_mode,
        }
    }

    /// Trimmed name limited to 128 characters; `None` if it would be empty.
    pub(crate) fn sanitized_name(&self) -> Option<String> {
        sanitize_layer_name(&self.name)
    }
}

/// Layer name: trim and limit to 128 characters; empty -> `None`.
pub(crate) fn sanitize_layer_name(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(128).collect())
}

/// Human-readable active path, for example `Layer 2` or `Layer 2 / child 1`.
pub(crate) fn format_active_path(path: &[usize]) -> String {
    match path {
        [] => "(none)".to_owned(),
        [top] => format!("Layer {}", top + 1),
        [top, child] => format!("Layer {} / child {}", top + 1, child + 1),
        _ => "(invalid)".to_owned(),
    }
}

/// Rows of the read-only “Image → Information…” dialog.
pub(crate) fn image_info_rows(doc: &Document, gpu_backend: &str) -> Vec<(&'static str, String)> {
    let selection = match doc.selection() {
        None => "no selection".to_owned(),
        Some(selection) => match selection.bounds() {
            Some(bounds) => format!(
                "{}×{} at ({}, {})",
                bounds.width, bounds.height, bounds.x, bounds.y
            ),
            None => "empty selection".to_owned(),
        },
    };
    let (dpi_x, dpi_y) = doc.dpi();
    vec![
        ("Dimensions", format!("{}×{} px", doc.width(), doc.height())),
        ("Resolution", format_dpi(dpi_x, dpi_y)),
        (
            "Layers",
            format!(
                "{} top-level, {} total",
                doc.layers().len(),
                doc.total_layer_count()
            ),
        ),
        ("Active path", format_active_path(doc.active_path())),
        ("Selection", selection),
        ("GPU backend", gpu_backend.to_owned()),
    ]
}

// ------------------------------------------------------------ Layer tree

/// One row of the layers panel (top-level first at the top, children indented).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LayerTreeRow {
    pub(crate) path: Vec<usize>,
    /// Stable layer id (also for group children) for the thumbnail cache.
    pub(crate) id: LayerId,
    pub(crate) depth: u8,
    pub(crate) name: String,
    pub(crate) is_group: bool,
    pub(crate) group_collapsed: bool,
    pub(crate) visible: bool,
    pub(crate) selected: bool,
    pub(crate) child_count: usize,
}

/// Builds the flat row list of the tree for the UI (headless-testable).
///
/// `collapsed_groups` holds the top-level indexes of collapsed groups.
pub(crate) fn layer_tree_rows(
    doc: &Document,
    collapsed_groups: &BTreeSet<usize>,
) -> Vec<LayerTreeRow> {
    let active = doc.active_path();
    let mut rows = Vec::new();
    for top in (0..doc.layers().len()).rev() {
        let layer = &doc.layers()[top];
        let collapsed = collapsed_groups.contains(&top);
        rows.push(LayerTreeRow {
            path: vec![top],
            id: layer.id,
            depth: 0,
            name: layer.name.clone(),
            is_group: layer.is_group(),
            group_collapsed: collapsed,
            visible: layer.visible,
            selected: active.len() == 1 && active[0] == top,
            child_count: layer.children().len(),
        });
        if layer.is_group() && !collapsed {
            for child in (0..layer.children().len()).rev() {
                let child_layer = &layer.children()[child];
                rows.push(LayerTreeRow {
                    path: vec![top, child],
                    id: child_layer.id,
                    depth: 1,
                    name: child_layer.name.clone(),
                    is_group: false,
                    group_collapsed: false,
                    visible: child_layer.visible,
                    selected: active.len() == 2 && active[0] == top && active[1] == child,
                    child_count: 0,
                });
            }
        }
    }
    rows
}

/// Resolves a path (`[top]` or `[top, child]`) immutably.
pub(crate) fn layer_at_path<'a>(doc: &'a Document, path: &[usize]) -> Option<&'a Layer> {
    match path {
        [top] => doc.layers().get(*top),
        [top, child] => doc.layers().get(*top)?.children().get(*child),
        _ => None,
    }
}

/// Resolves a path (`[top]` or `[top, child]`) mutably.
pub(crate) fn layer_at_path_mut<'a>(
    doc: &'a mut Document,
    path: &[usize],
) -> Option<&'a mut Layer> {
    match path {
        [top] => doc.layers_mut().get_mut(*top),
        [top, child] => doc
            .layers_mut()
            .get_mut(*top)?
            .children_mut()
            .get_mut(*child),
        _ => None,
    }
}

/// `true` when the active top-level layer is a bitmap layer (not a group).
pub(crate) fn can_group_path(layers: &[Layer], path: &[usize]) -> bool {
    matches!(path, [top] if layers.get(*top).is_some_and(|layer| !layer.is_group()))
}

/// `true` when the active top-level layer is a group that can be ungrouped.
pub(crate) fn can_ungroup_path(layers: &[Layer], path: &[usize]) -> bool {
    match path {
        [top] => layers.get(*top).is_some_and(|layer| {
            layer.is_group() && !(layers.len() == 1 && layer.children().is_empty())
        }),
        _ => false,
    }
}

/// `true` when the active selection is a (top-level) group that can take a child.
pub(crate) fn can_add_child_to_path(layers: &[Layer], path: &[usize]) -> bool {
    matches!(path, [top] if layers.get(*top).is_some_and(Layer::is_group))
}

/// `true` when the active top-level bitmap can be moved into an existing group.
pub(crate) fn can_move_into_group_path(layers: &[Layer], path: &[usize]) -> bool {
    matches!(path, [top]
        if layers.get(*top).is_some_and(|layer| !layer.is_group())
            && layers.iter().any(Layer::is_group))
}

/// `true` when the selection may be deleted (not the last top-level layer).
pub(crate) fn can_delete_path(layers: &[Layer], path: &[usize]) -> bool {
    match path {
        [top] => layers.len() > 1 && *top < layers.len(),
        [top, child] => layers
            .get(*top)
            .is_some_and(|group| group.is_group() && *child < group.children().len()),
        _ => false,
    }
}

/// Duplicate is supported only for top-level entries (not children).
pub(crate) fn can_duplicate_path(path: &[usize]) -> bool {
    path.len() == 1
}

/// `true` when the active node can be moved up within its level
/// (`delta = +1`, a higher index is further up).
pub(crate) fn can_move_path_up(layers: &[Layer], path: &[usize]) -> bool {
    match path {
        [top] => *top + 1 < layers.len(),
        [top, child] => layers
            .get(*top)
            .is_some_and(|group| group.is_group() && *child + 1 < group.children().len()),
        _ => false,
    }
}

/// `true` when the active node can be moved down within its level
/// (`delta = -1`).
pub(crate) fn can_move_path_down(layers: &[Layer], path: &[usize]) -> bool {
    match path {
        [top] => *top > 0 && *top < layers.len(),
        [top, _child] => *top < layers.len() && path[1] > 0,
        _ => false,
    }
}

/// Checks whether merge down is possible for the active path.
///
/// `None` = possible. `Some(reason)` = not possible because the selection is a
/// group child, the active layer is the bottommost, or top/bottom
/// visibility differs (then `Document::merge_down`
/// `false`, WYSIWYG).
pub(crate) fn can_merge_down_path(layers: &[Layer], path: &[usize]) -> Option<&'static str> {
    if path.len() > 1 {
        return Some("the active selection is a child in a group");
    }
    let index = path.first().copied().unwrap_or(0);
    if index >= layers.len() {
        return Some("Invalid layer selection");
    }
    if index == 0 {
        return Some("the active layer is the bottommost");
    }
    if layers[index].visible != layers[index - 1].visible {
        return Some("top and bottom layer have different visibility");
    }
    None
}

/// Keys that select a tool (Paint.NET mapping v1.51).
pub(crate) const TOOL_SHORTCUT_KEYS: [egui::Key; 20] = [
    egui::Key::B,
    egui::Key::E,
    egui::Key::F,
    egui::Key::G,
    egui::Key::P,
    egui::Key::L,
    egui::Key::R,
    egui::Key::K,
    egui::Key::T,
    egui::Key::Z,
    egui::Key::H,
    egui::Key::S,
    egui::Key::O,
    egui::Key::M,
    egui::Key::C,
    egui::Key::N,
    egui::Key::J,
    egui::Key::A,
    egui::Key::D,
    egui::Key::Q,
];

/// Character of a tool key (for the group cycle).
pub(crate) fn tool_key_char(key: egui::Key) -> Option<char> {
    let shortcut = match key {
        egui::Key::B => 'b',
        egui::Key::E => 'e',
        egui::Key::F => 'f',
        egui::Key::G => 'g',
        egui::Key::P => 'p',
        egui::Key::L => 'l',
        egui::Key::R => 'r',
        egui::Key::K => 'k',
        egui::Key::T => 't',
        egui::Key::Z => 'z',
        egui::Key::H => 'h',
        egui::Key::S => 's',
        egui::Key::O => 'o',
        egui::Key::M => 'm',
        egui::Key::C => 'c',
        egui::Key::N => 'n',
        egui::Key::J => 'j',
        egui::Key::A => 'a',
        egui::Key::D => 'd',
        egui::Key::Q => 'q',
        _ => return None,
    };
    Some(shortcut)
}

/// Display name of a shape option (for status messages).
pub(crate) fn shape_style_label(style: ShapeStyle) -> &'static str {
    match style {
        ShapeStyle::Filled => "filled",
        ShapeStyle::Outline => "Outline",
    }
}

// ------------------------------------------------- Canvas size / rotation

/// 3×3 grid of canvas anchors (row × column) for the dialog.
pub(crate) const CANVAS_ANCHOR_GRID: [[CanvasAnchor; 3]; 3] = [
    [
        CanvasAnchor::TopLeft,
        CanvasAnchor::Top,
        CanvasAnchor::TopRight,
    ],
    [
        CanvasAnchor::Left,
        CanvasAnchor::Center,
        CanvasAnchor::Right,
    ],
    [
        CanvasAnchor::BottomLeft,
        CanvasAnchor::Bottom,
        CanvasAnchor::BottomRight,
    ],
];

/// Index in the 3×3 grid (`row * 3 + col`), if the anchor is present.
#[cfg(test)]
pub(crate) fn canvas_anchor_grid_index(anchor: CanvasAnchor) -> Option<usize> {
    CANVAS_ANCHOR_GRID
        .iter()
        .flatten()
        .position(|candidate| *candidate == anchor)
}

/// Display name of a canvas anchor.
pub(crate) fn canvas_anchor_label(anchor: CanvasAnchor) -> &'static str {
    match anchor {
        CanvasAnchor::TopLeft => "Top left",
        CanvasAnchor::Top => "Top",
        CanvasAnchor::TopRight => "Top right",
        CanvasAnchor::Left => "Left",
        CanvasAnchor::Center => "Middle",
        CanvasAnchor::Right => "Right",
        CanvasAnchor::BottomLeft => "Bottom left",
        CanvasAnchor::Bottom => "Bottom",
        CanvasAnchor::BottomRight => "Bottom right",
    }
}

/// Bounds of selection scaling in the dialog (percent).
pub(crate) const SELECTION_TRANSFORM_MIN_PERCENT: f32 = 10.0;
pub(crate) const SELECTION_TRANSFORM_MAX_PERCENT: f32 = 400.0;
/// Bounds of selection rotation in the dialog (degrees).
pub(crate) const SELECTION_TRANSFORM_MIN_ANGLE: f32 = -180.0;
pub(crate) const SELECTION_TRANSFORM_MAX_ANGLE: f32 = 180.0;

/// State of the “Transform selection…” dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SelectionTransformDialogState {
    pub(crate) scale_x_percent: f32,
    pub(crate) scale_y_percent: f32,
    pub(crate) angle_degrees: f32,
}

impl Default for SelectionTransformDialogState {
    fn default() -> Self {
        Self {
            scale_x_percent: 100.0,
            scale_y_percent: 100.0,
            angle_degrees: 0.0,
        }
    }
}

fn sanitize_transform_percent(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(
            SELECTION_TRANSFORM_MIN_PERCENT,
            SELECTION_TRANSFORM_MAX_PERCENT,
        )
    } else {
        100.0
    }
}

impl SelectionTransformDialogState {
    pub(crate) fn sanitized(self) -> Self {
        let angle_degrees = if self.angle_degrees.is_finite() {
            self.angle_degrees
                .clamp(SELECTION_TRANSFORM_MIN_ANGLE, SELECTION_TRANSFORM_MAX_ANGLE)
        } else {
            0.0
        };
        Self {
            scale_x_percent: sanitize_transform_percent(self.scale_x_percent),
            scale_y_percent: sanitize_transform_percent(self.scale_y_percent),
            angle_degrees,
        }
    }

    /// `true` when the transform does not change the original.
    pub(crate) fn is_identity(&self) -> bool {
        let state = self.sanitized();
        (state.scale_x_percent - 100.0).abs() < 1e-6
            && (state.scale_y_percent - 100.0).abs() < 1e-6
            && (state.angle_degrees.rem_euclid(360.0)).abs() < 1e-6
    }
}

/// State of the “Canvas size…” dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CanvasSizeDialogState {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) anchor: CanvasAnchor,
    /// Background color for newly added area.
    pub(crate) fill: Rgba8,
}

impl CanvasSizeDialogState {
    pub(crate) fn new(width: u32, height: u32) -> Self {
        Self {
            width: Self::clamp_dimension(width),
            height: Self::clamp_dimension(height),
            anchor: CanvasAnchor::Center,
            fill: Rgba8::TRANSPARENT,
        }
    }

    pub(crate) fn clamp_dimension(value: u32) -> u32 {
        value.clamp(1, vpaint_io::MAX_IMAGE_DIMENSION)
    }

    pub(crate) fn is_valid(&self) -> bool {
        let max = vpaint_io::MAX_IMAGE_DIMENSION;
        (1..=max).contains(&self.width) && (1..=max).contains(&self.height)
    }

    pub(crate) fn request(&self) -> Option<(u32, u32, CanvasAnchor, Rgba8)> {
        self.is_valid()
            .then_some((self.width, self.height, self.anchor, self.fill))
    }
}

/// `true` when the active path points at a bitmap layer (layer transforms
/// such as rotate/flip are allowed); groups are locked.
/// `true` when the active path points at a bitmap layer (painting, gradient,
/// effects and layer transforms allowed); groups are locked.
pub(crate) fn can_paint_bitmap_layer(layers: &[Layer], path: &[usize]) -> bool {
    match path {
        [top] => layers.get(*top).is_some_and(|layer| !layer.is_group()),
        [top, child] => layers
            .get(*top)
            .is_some_and(|group| group.is_group() && *child < group.children().len()),
        _ => false,
    }
}

/// Layer transforms (rotate/flip) also need a bitmap layer.
pub(crate) fn can_transform_layer(layers: &[Layer], path: &[usize]) -> bool {
    can_paint_bitmap_layer(layers, path)
}

/// Display name of a gradient type.
pub(crate) fn gradient_kind_label(kind: GradientKind) -> &'static str {
    match kind {
        GradientKind::Linear => "Linear",
        GradientKind::LinearReflected => "Linear Reflected",
        GradientKind::Diamond => "Diamond",
        GradientKind::Radial => "Radial",
        GradientKind::Conical => "Conical",
        GradientKind::SpiralClockwise => "Spiral clockwise",
        GradientKind::SpiralAnticlockwise => "Spiral counterclockwise",
    }
}

/// `true` when the gradient drag degenerates to a point (the core
/// then fills with the start color).
pub(crate) fn gradient_is_degenerate(from: Point, to: Point) -> bool {
    from == to
}

// -------------------------------------------------------- Clone stamp

/// Offset of a clone-stamp stroke: source anchor minus the first destination point.
pub(crate) fn clone_stroke_offset(anchor: Point, first_destination: Point) -> Point {
    Point::new(
        anchor.x - first_destination.x,
        anchor.y - first_destination.y,
    )
}

/// Source position in the document for a destination point (`destination + offset`).
pub(crate) fn clone_source_position(destination: Point, offset: Point) -> Point {
    Point::new(destination.x + offset.x, destination.y + offset.y)
}

/// `true` when a source was set with Alt+click.
pub(crate) fn clone_source_ready(anchor: Option<Point>) -> bool {
    anchor.is_some()
}

// -------------------------------------------------------- Recolor Target

/// Samples the pixel color at `point` from a surface (None outside).
pub(crate) fn recolor_target_at(surface: &Surface, point: Point) -> Option<Rgba8> {
    surface.get(point)
}

// -------------------------------------------------------- History-Labels

/// History label for brush/eraser strokes.
pub(crate) fn brush_history_label(kind: BrushKind) -> &'static str {
    match kind {
        BrushKind::Paint => "Brush stroke",
        BrushKind::Erase => "Eraser",
    }
}

/// History label for an effect: “Effect: <name>”.
pub(crate) fn effect_history_label(spec: &EffectSpec) -> String {
    format!("Effect: {}", spec.label())
}

/// Freeform fill: `true` for ShapeStyle::Filled.
pub(crate) fn freeform_fill_enabled(style: ShapeStyle) -> bool {
    style == ShapeStyle::Filled
}

/// Freeform stroke width (clamped to 1..=64).
pub(crate) fn freeform_stroke_width(width: f32) -> f32 {
    if width.is_finite() {
        width.clamp(1.0, 64.0)
    } else {
        1.0
    }
}

/// Bend of the curve tool: NaN -> 0, clamped to −2..=2.
pub(crate) fn sanitize_curve_bend(bend: f32) -> f32 {
    if bend.is_finite() {
        bend.clamp(-2.0, 2.0)
    } else {
        0.0
    }
}

/// Control point of the quadratic Bézier (same formula as the core).
pub(crate) fn curve_control_point(from: Point, to: Point, bend: f32) -> (f32, f32) {
    let mid_x = (from.x as f32 + to.x as f32) * 0.5;
    let mid_y = (from.y as f32 + to.y as f32) * 0.5;
    let dx = to.x as f32 - from.x as f32;
    let dy = to.y as f32 - from.y as f32;
    let length = (dx * dx + dy * dy).sqrt();
    if length < 1e-6 {
        return (mid_x, mid_y);
    }
    let normal_x = -dy / length;
    let normal_y = dx / length;
    let reach = sanitize_curve_bend(bend) * length / 2.0;
    (mid_x + normal_x * reach, mid_y + normal_y * reach)
}

/// Preview polyline of the Bézier (including endpoints, at least 16 segments).
pub(crate) fn curve_preview_points(from: Point, to: Point, bend: f32) -> Vec<Point> {
    let (control_x, control_y) = curve_control_point(from, to, bend);
    let from_x = from.x as f32;
    let from_y = from.y as f32;
    let to_x = to.x as f32;
    let to_y = to.y as f32;
    let first = ((control_x - from_x).powi(2) + (control_y - from_y).powi(2)).sqrt();
    let second = ((to_x - control_x).powi(2) + (to_y - control_y).powi(2)).sqrt();
    let segments = (first + second).ceil().clamp(16.0, 256.0) as u32;
    (0..=segments)
        .map(|index| {
            let t = index as f32 / segments as f32;
            let one = 1.0 - t;
            let x = one * one * from_x + 2.0 * one * t * control_x + t * t * to_x;
            let y = one * one * from_y + 2.0 * one * t * control_y + t * t * to_y;
            Point::new(x.round() as i32, y.round() as i32)
        })
        .collect()
}

/// Threshold of the selection outline (at least half coverage).
pub(crate) const SELECTION_OUTLINE_THRESHOLD: u8 = 128;

/// Outline of a selection as screen segments (marching-ants basis).
///
/// `to_screen` maps pixel-corner coordinates to screen positions.
pub(crate) fn selection_outline_screen(
    selection: &vpaint_core::selection::Selection,
    to_screen: impl Fn(Point) -> egui::Pos2,
) -> Vec<[egui::Pos2; 2]> {
    selection
        .boundary_segments(SELECTION_OUTLINE_THRESHOLD)
        .into_iter()
        .map(|[start, end]| [to_screen(start), to_screen(end)])
        .collect()
}

/// Number of undo steps for a click on the `index`-th entry
/// (0 = newest entry in the list).
pub(crate) fn undo_steps_for_entry(index: usize) -> usize {
    index.saturating_add(1)
}

/// Number of redo steps for a click on the `index`-th entry
/// (0 = next redo step).
pub(crate) fn redo_steps_for_entry(index: usize) -> usize {
    index.saturating_add(1)
}

// ------------------------------------------------------- File browser

/// One entry of the file-browser list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BrowserEntry {
    pub(crate) name: String,
    pub(crate) is_dir: bool,
}

/// Home directory (fallback: the current directory).
pub(crate) fn home_dir() -> std::path::PathBuf {
    std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_default()
}

/// `true` when a directory entry is visible in the browser: folders always,
/// files only with one of the dialog extensions (case-insensitive).
pub(crate) fn browser_entry_visible(name: &str, is_dir: bool, extensions: &[&str]) -> bool {
    if is_dir {
        return true;
    }
    let Some(extension) = std::path::Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
    else {
        return false;
    };
    extensions
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(extension))
}

/// Reads a directory for the browser: folders first, then matching files,
/// each sorted case-insensitively by name. Missing permissions/directories
/// are returned as error text (no panic).
pub(crate) fn browser_entries_for_dir(
    dir: &std::path::Path,
    extensions: &[&str],
) -> Result<Vec<BrowserEntry>, String> {
    let entries = std::fs::read_dir(dir)
        .map_err(|err| format!("Directory not readable ({}): {err}", dir.display()))?;
    let mut result = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let is_dir = path.is_dir();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !browser_entry_visible(name, is_dir, extensions) {
            continue;
        }
        result.push(BrowserEntry {
            name: name.to_owned(),
            is_dir,
        });
    }
    result.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(result)
}

/// File name from a path (empty when none is present).
pub(crate) fn browser_file_name(path: &std::path::Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Parent directory (None at the root).
pub(crate) fn browser_parent_dir(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    dir.parent().map(std::path::Path::to_path_buf)
}

/// Target path from the browser directory and file name; absolute names win.
pub(crate) fn browser_target_path(dir: &std::path::Path, filename: &str) -> std::path::PathBuf {
    let path = std::path::Path::new(filename);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        dir.join(path)
    }
}

// --------------------------------------------------------------- DPI/Values

/// DPI value: NaN/Inf -> 96, clamped to 1..=1000.
pub(crate) fn sanitize_dpi(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(1.0, 1000.0)
    } else {
        96.0
    }
}

fn format_dpi_value(value: f32) -> String {
    let value = sanitize_dpi(value);
    if (value - value.round()).abs() < 0.05 {
        format!("{}", value.round() as i64)
    } else {
        format!("{value:.1}")
    }
}

/// Status-bar text for the resolution, for example `96×96 DPI`.
pub(crate) fn format_dpi(dpi_x: f32, dpi_y: f32) -> String {
    format!(
        "{}×{} DPI",
        format_dpi_value(dpi_x),
        format_dpi_value(dpi_y)
    )
}

// ------------------------------------------------------------- PDF-Export

/// Default margin for PDF export in points (0.5 inch).
pub(crate) const DEFAULT_PDF_MARGIN_PT: f32 = 36.0;
/// Default margin for the print dialog in pt.
pub(crate) const DEFAULT_PRINT_MARGIN_PT: f32 = 18.0;
/// Copy limits of the print dialog.
pub(crate) const MIN_PRINT_COPIES: u32 = 1;
pub(crate) const MAX_PRINT_COPIES: u32 = 99;
/// Margin limits of the print dialog in pt.
pub(crate) const MIN_PRINT_MARGIN_PT: f32 = 0.0;
pub(crate) const MAX_PRINT_MARGIN_PT: f32 = 100.0;

/// State of the print dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PrintDialogState {
    pub(crate) page: vpaint_io::PdfPageSize,
    pub(crate) margin: f32,
    pub(crate) copies: u32,
}

impl Default for PrintDialogState {
    fn default() -> Self {
        Self {
            page: vpaint_io::PdfPageSize::A4,
            margin: DEFAULT_PRINT_MARGIN_PT,
            copies: 1,
        }
    }
}

impl PrintDialogState {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            page: self.page,
            margin: sanitize_print_margin(self.margin),
            copies: sanitize_print_copies(self.copies),
        }
    }
}

/// Print margin: NaN -> default, clamped to 0..=100 pt.
pub(crate) fn sanitize_print_margin(margin: f32) -> f32 {
    if margin.is_finite() {
        margin.clamp(MIN_PRINT_MARGIN_PT, MAX_PRINT_MARGIN_PT)
    } else {
        DEFAULT_PRINT_MARGIN_PT
    }
}

/// Copies: clamped to 1..=99.
pub(crate) fn sanitize_print_copies(copies: u32) -> u32 {
    copies.clamp(MIN_PRINT_COPIES, MAX_PRINT_COPIES)
}

/// Command to print via CUPS (`lp`), separate arguments — no shell.
pub(crate) fn print_command(copies: u32, pdf: &std::path::Path) -> (String, Vec<String>) {
    (
        "lp".to_owned(),
        vec![
            "-n".to_owned(),
            sanitize_print_copies(copies).to_string(),
            pdf.display().to_string(),
        ],
    )
}

/// Command for the PDF preview (`xdg-open`), separate arguments.
pub(crate) fn preview_command(pdf: &std::path::Path) -> (String, Vec<String>) {
    ("xdg-open".to_owned(), vec![pdf.display().to_string()])
}

/// Unique temp path for a print PDF.
pub(crate) fn unique_temp_pdf_path() -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.subsec_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("vpaint-print-{}-{nanos}.pdf", std::process::id()))
}
/// Maximum PDF-Rand in Punkten.
pub(crate) const MAX_PDF_MARGIN_PT: f32 = 144.0;

/// Rand (pt) klemmn; NaN -> Default.
pub(crate) fn sanitize_pdf_margin(margin: f32) -> f32 {
    if margin.is_nan() {
        DEFAULT_PDF_MARGIN_PT
    } else {
        margin.clamp(0.0, MAX_PDF_MARGIN_PT)
    }
}

/// Builds `PdfOptions` from the dialog values; “image size” uses no margin.
pub(crate) fn pdf_options(page: vpaint_io::PdfPageSize, margin: f32) -> vpaint_io::PdfOptions {
    let margin_pt = match page {
        vpaint_io::PdfPageSize::ImageSize => 0.0,
        _ => sanitize_pdf_margin(margin),
    };
    vpaint_io::PdfOptions { page, margin_pt }
}

/// Display name of the PDF page size.
pub(crate) fn pdf_page_label(page: vpaint_io::PdfPageSize) -> &'static str {
    match page {
        vpaint_io::PdfPageSize::A4 => "A4",
        vpaint_io::PdfPageSize::Letter => "Letter",
        vpaint_io::PdfPageSize::ImageSize => "Image size",
    }
}

/// Export button enabled? A path is present and the document is not empty.
pub(crate) fn pdf_export_ready(path: Option<&Path>, doc: &Document) -> bool {
    path.is_some_and(|path| !path.as_os_str().is_empty()) && doc.width() > 0 && doc.height() > 0
}

// --------------------------------------------------- Checkerboard (transparency)

/// 2×2 image for the checkerboard (light/dark).
fn checkerboard_image() -> egui::ColorImage {
    let light = egui::Color32::from_gray(190);
    let dark = egui::Color32::from_gray(135);
    egui::ColorImage::from_rgba_unmultiplied(
        [2, 2],
        &[
            light.r(),
            light.g(),
            light.b(),
            255,
            dark.r(),
            dark.g(),
            dark.b(),
            255,
            dark.r(),
            dark.g(),
            dark.b(),
            255,
            light.r(),
            light.g(),
            light.b(),
            255,
        ],
    )
}

/// Registers the repeating 2×2 checkerboard texture.
pub(crate) fn checkerboard_texture(ctx: &egui::Context) -> egui::TextureHandle {
    ctx.load_texture(
        "vpaint-checkerboard",
        checkerboard_image(),
        egui::TextureOptions {
            magnification: egui::TextureFilter::Nearest,
            minification: egui::TextureFilter::Nearest,
            wrap_mode: egui::TextureWrapMode::Repeat,
            ..egui::TextureOptions::default()
        },
    )
}

/// Screen size of a checkerboard cell: `checker_size` scales with zoom
/// (at least 0.5 px, so the UV math stays defined).
pub(crate) fn checker_screen_cell_size(checker_size: u32, zoom: f32) -> f32 {
    (checker_size.clamp(1, 128) as f32 * zoom.clamp(0.01, 64.0)).max(0.5)
}

/// Thickness of the ruler bands in screen pixels.
pub(crate) const RULER_THICKNESS: f32 = 18.0;

/// Settings-Dialog-Resetwerte:
/// (undo limit, checkerboard, cell size, grid on, grid spacing, rulers on,
/// Undo-Speicher MiB).
pub(crate) fn reset_settings_values() -> (usize, bool, u32, bool, u32, bool, u32) {
    (
        crate::settings::DEFAULT_UNDO_LIMIT,
        crate::settings::DEFAULT_CHECKERBOARD,
        crate::settings::DEFAULT_CHECKER_SIZE,
        crate::settings::DEFAULT_SHOW_GRID,
        crate::settings::DEFAULT_GRID_SIZE,
        crate::settings::DEFAULT_SHOW_RULERS,
        crate::settings::DEFAULT_UNDO_MEMORY_MB,
    )
}

/// Undo memory limit in bytes (MiB value clamped to 64..=8192).
pub(crate) fn undo_memory_limit_bytes(mb: u32) -> u64 {
    u64::from(mb.clamp(
        crate::settings::MIN_UNDO_MEMORY_MB,
        crate::settings::MAX_UNDO_MEMORY_MB,
    )) * 1024
        * 1024
}

/// Formats bytes as MiB with one decimal place ("3.5 MiB").
pub(crate) fn format_mib(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
}

/// Text for the history panel: "N compressed" (compressed undo snapshots).
pub(crate) fn history_compressed_text(count: usize) -> String {
    format!("{count} compressed")
}

/// Text for the history panel: "3.5 / 1024 MiB" (limit 0 = unlimited).
pub(crate) fn history_memory_text(used_bytes: u64, limit_bytes: u64) -> String {
    if limit_bytes == 0 {
        format!("{} / unlimited", format_mib(used_bytes))
    } else {
        format!("{} / {}", format_mib(used_bytes), format_mib(limit_bytes))
    }
}

/// Document positions of the grid lines (multiples of `grid_size`) in
/// `start_doc..=end_doc`; bounded so extreme zoom levels do not run forever.
pub(crate) fn grid_lines_doc(start_doc: i32, end_doc: i32, grid_size: u32) -> Vec<i32> {
    let step = grid_size.max(1) as i32;
    let start = start_doc.min(end_doc);
    let end = start_doc.max(end_doc);
    let first = start.div_euclid(step) * step;
    let mut lines = Vec::new();
    let mut value = first;
    while value <= end && lines.len() < 4096 {
        if value >= start {
            lines.push(value);
        }
        value = value.saturating_add(step);
    }
    lines
}

/// “Nice” ruler step in document pixels, so that between two
/// labeled ticks there are at least `min_px` screen pixels.
pub(crate) fn ruler_step_doc(zoom: f32, min_px: f32) -> u32 {
    const STEPS: [u32; 14] = [
        1, 2, 5, 10, 20, 50, 100, 200, 500, 1_000, 2_000, 5_000, 10_000, 20_000,
    ];
    let zoom = if zoom.is_finite() {
        zoom.max(0.01)
    } else {
        1.0
    };
    let min_px = if min_px.is_finite() {
        min_px.max(1.0)
    } else {
        50.0
    };
    STEPS
        .into_iter()
        .find(|step| *step as f32 * zoom >= min_px)
        .unwrap_or(*STEPS.last().unwrap_or(&20_000))
}

/// Ticks (document coordinates) in the visible range for the rulers.
pub(crate) fn ruler_ticks(start_doc: i32, end_doc: i32, step: u32) -> Vec<i32> {
    grid_lines_doc(start_doc, end_doc, step)
}

/// Label of a ruler tick (document pixels).
pub(crate) fn ruler_label(value: i32) -> String {
    value.to_string()
}

// ------------------------------------------------------------ Kurven-Graph

/// Screen positions of the five curve control points in the graph rectangle.
pub(crate) fn curve_graph_points(rect: egui::Rect, points: &[u8; 5]) -> [egui::Pos2; 5] {
    std::array::from_fn(|index| {
        let x = rect.left() + (f32::from(crate::effects::CURVES_X[index]) / 255.0) * rect.width();
        let y = rect.bottom() - (f32::from(points[index]) / 255.0) * rect.height();
        egui::pos2(x, y)
    })
}

/// y value (0..=255) from a graph y position (clamped outside).
pub(crate) fn curve_graph_value_from_y(rect: egui::Rect, y: f32) -> u8 {
    let normalized = ((rect.bottom() - y) / rect.height().max(f32::EPSILON)).clamp(0.0, 1.0);
    (normalized * 255.0).round() as u8
}

/// Nearest control point (by x distance) for click/drag in the graph.
pub(crate) fn curves_nearest_index(rect: egui::Rect, pos: egui::Pos2) -> usize {
    let fraction = ((pos.x - rect.left()) / rect.width().max(f32::EPSILON)).clamp(0.0, 1.0);
    let mut best_index = 0usize;
    let mut best_distance = f32::INFINITY;
    for (index, x) in crate::effects::CURVES_X.iter().enumerate() {
        let target = f32::from(*x) / 255.0;
        let distance = (fraction - target).abs();
        if distance < best_distance {
            best_distance = distance;
            best_index = index;
        }
    }
    best_index
}

/// Clamp the angle to `-180..=180`, round to 0.1°; NaN/Inf -> 0.
pub(crate) fn sanitize_rotation_degrees(degrees: f32) -> f32 {
    if degrees.is_finite() {
        (degrees.clamp(-180.0, 180.0) * 10.0).round() / 10.0
    } else {
        0.0
    }
}

/// `0°` (after rounding) is a no-op: no undo step.
pub(crate) fn rotation_is_noop(degrees: f32) -> bool {
    sanitize_rotation_degrees(degrees).abs() < 0.05
}

/// Scale of the layer-transform dialog: NaN->1, 0.1..=4, rounded to 0.01.
pub(crate) fn sanitize_layer_scale(scale: f32) -> f32 {
    if !scale.is_finite() {
        return 1.0;
    }
    (scale.clamp(0.1, 4.0) * 100.0).round() / 100.0
}

/// `true` when angle and scale are neutral after sanitizing (no undo).
pub(crate) fn layer_transform_is_noop(angle: f32, scale: f32) -> bool {
    sanitize_rotation_degrees(angle) == 0.0 && (sanitize_layer_scale(scale) - 1.0).abs() < 1e-6
}

/// Converts `update.sh --check` output into a single startup banner line.
/// Only `status: update-available` triggers a notice; errors, unknown states,
/// and up-to-date checkouts stay silent.
pub(crate) fn update_notice_from_check_output(stdout: &str) -> Option<String> {
    let mut status = None;
    let mut source_state = None;
    let mut source = None;
    let mut upstream = None;
    let mut installed = None;
    for line in stdout.lines() {
        let line = line.trim();
        if let Some(value) = line.strip_prefix("status:") {
            status = Some(value.trim());
        } else if let Some(value) = line.strip_prefix("source_state:") {
            source_state = Some(value.trim());
        } else if let Some(value) = line.strip_prefix("source_commit:") {
            source = Some(value.trim());
        } else if let Some(value) = line.strip_prefix("upstream_commit:") {
            upstream = Some(value.trim());
        } else if let Some(value) = line.strip_prefix("installed_commit:") {
            installed = Some(value.trim());
        }
    }
    if status != Some("update-available") {
        return None;
    }
    // With local commits ahead, the update candidate is the checkout HEAD;
    // only a checkout behind upstream uses the fetched upstream commit.
    let candidate = match source_state {
        Some("behind") => upstream.or(source),
        _ => source.or(upstream),
    };
    let short = |value: Option<&str>| {
        value
            .filter(|value| !value.is_empty() && *value != "none")
            .map(|value| value.chars().take(12).collect::<String>())
            .unwrap_or_else(|| "unknown".to_owned())
    };
    Some(format!(
        "Update available: {} (installed {}). Run ./update.sh in your checkout to install it.",
        short(candidate),
        short(installed)
    ))
}

/// Exit 0 is not enough. The updater prints `status:`; only `updated` means
/// a new install landed. Missing or unexpected status must not tell the user
/// to restart as if the binary changed.
pub(crate) fn update_install_notice_from_stdout(stdout: &str) -> Result<String, String> {
    let mut status = None;
    for line in stdout.lines() {
        if let Some(value) = line.trim().strip_prefix("status:") {
            status = Some(value.trim());
        }
    }
    match status {
        Some("updated") => Ok(
            "Update installed. Save your work and restart vpaint to use the new version."
                .to_owned(),
        ),
        Some("up-to-date") => Ok("Already up to date. No restart is required.".to_owned()),
        Some("rolled-back") => Ok("Previous binary restored.".to_owned()),
        Some(other) => Err(format!(
            "Updater finished with status {other}, not updated."
        )),
        None => {
            Err("Updater exited 0 without a status line. The install was not confirmed.".to_owned())
        }
    }
}

/// Runs one startup check; Err means the check could not complete (for
/// example offline fetch), so the caller may retry with --no-pull.
fn run_update_check(
    script: &Path,
    prefix: Option<&Path>,
    source: &Path,
    no_pull: bool,
) -> Result<Option<String>, ()> {
    let mut cmd = std::process::Command::new(script);
    cmd.env("VPAINT_UPDATE_SOURCE", source);
    cmd.arg("--check");
    if no_pull {
        cmd.arg("--no-pull");
    }
    if let Some(prefix) = prefix {
        cmd.arg("--prefix").arg(prefix);
    }
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    let output = cmd.output().map_err(|_| ())?;
    if !output.status.success() {
        return Err(());
    }
    Ok(update_notice_from_check_output(&String::from_utf8_lossy(
        &output.stdout,
    )))
}

struct UpdateContext {
    script: PathBuf,
    source: PathBuf,
    prefix: Option<PathBuf>,
}

/// Resolve the installed updater snapshot, checkout path and prefix from the
/// running binary. Returns None for non-installed / test binaries.
fn installed_update_context() -> Option<UpdateContext> {
    let exe = std::env::current_exe().ok()?;
    let exe_dir = exe.parent()?;
    let source = std::fs::read_to_string(exe_dir.join("source-checkout")).ok()?;
    let source = source.trim();
    if source.is_empty() || source.contains(['\n', '\r']) {
        return None;
    }
    let script = exe_dir.join("update.sh");
    if !std::fs::symlink_metadata(&script)
        .map(|meta| meta.file_type().is_file())
        .unwrap_or(false)
    {
        return None;
    }
    let prefix = if exe_dir.file_name().and_then(|name| name.to_str()) == Some("vpaint")
        && exe_dir
            .parent()
            .and_then(|parent| parent.file_name())
            .and_then(|name| name.to_str())
            == Some("lib")
    {
        exe_dir
            .parent()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
    } else {
        None
    };
    Some(UpdateContext {
        script,
        source: PathBuf::from(source),
        prefix,
    })
}

fn update_error_summary(output: &std::process::Output) -> String {
    let text = String::from_utf8_lossy(&output.stderr);
    let line = text
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("updater failed");
    let mut summary: String = line.trim().chars().take(220).collect();
    if summary.is_empty() {
        summary = "updater failed".to_owned();
    }
    summary
}

pub(crate) struct EditorApp {
    pub(crate) doc: Document,
    pub(crate) history: History,
    pub(crate) gpu: GpuBridge,
    pub(crate) texture_id: Option<egui::TextureId>,

    pub(crate) tool: Tool,
    pub(crate) brush: BrushSettings,
    pub(crate) brush_presets: Vec<crate::settings::BrushPreset>,
    pub(crate) brush_preset_name: String,
    pub(crate) color: Rgba8,
    pub(crate) color2: Rgba8,
    /// Target of the color picker (primary/secondary).
    pub(crate) color_target: crate::color_ui::ColorTarget,
    /// Hex input field (updated when external changes arrive).
    pub(crate) color_hex_input: String,
    /// The last hex input was invalid (the color stays unchanged).
    pub(crate) color_hex_invalid: bool,

    /// Shape options for rectangle/ellipse/line.
    pub(crate) shape_style: ShapeStyle,
    pub(crate) shape_stroke_width: f32,
    /// Corner radius of the rounded rectangle, in pixels.
    pub(crate) shape_corner_radius: f32,
    /// Bend of the curve tool (−2..=2, 0 = straight).
    pub(crate) curve_bend: f32,
    /// Gradient type for the gradient tool (G).
    pub(crate) gradient_kind: GradientKind,
    /// Text tool: dialog, parameters and click position.
    pub(crate) show_text_dialog: bool,
    pub(crate) text_params: TextParams,
    pub(crate) text_position: Point,

    /// Collapsed groups in the layers panel (top-level indexes).
    pub(crate) collapsed_groups: BTreeSet<usize>,

    /// Effect preview (CPU thumbnail) enabled?
    pub(crate) show_effect_preview: bool,
    pub(crate) effect_preview: crate::preview::EffectPreview,
    /// Direct effect (invert/grayscale/sepia) waiting for confirmation.
    pub(crate) pending_direct_effect: Option<EffectSpec>,
    /// Loaded native effect plugins (ABI v1/v2).
    pub(crate) plugin_host: crate::plugins::PluginHost,
    /// Open plugin dialog: effect index + current parameters.
    pub(crate) plugin_dialog: Option<usize>,
    pub(crate) plugin_params: Vec<f32>,
    pub(crate) plugin_preview: crate::preview::PluginPreview,
    /// Settings: undo limit, checkerboard and dialog.
    pub(crate) show_settings_dialog: bool,
    pub(crate) show_visualizer_dialog: bool,
    pub(crate) visualizer: crate::visualizer::VisualizerSettings,
    pub(crate) visualizer_status: String,
    pub(crate) visualizer_bands: Vec<f32>,
    pub(crate) audio: crate::visualizer::AudioSession,
    pub(crate) undo_limit: usize,
    pub(crate) checkerboard: bool,
    pub(crate) checker_size: u32,
    /// Document grid and rulers.
    pub(crate) show_grid: bool,
    pub(crate) grid_size: u32,
    pub(crate) show_rulers: bool,
    /// Manually chosen theme accent color.
    pub(crate) theme_accent: [u8; 3],
    /// Hell/Dunkel-Theme.
    pub(crate) theme: crate::settings::Theme,
    /// UI font family.
    pub(crate) ui_font: crate::settings::UiFont,
    pub(crate) ui_font_size: f32,
    /// Enhanced filtering of the image only; never scales the UI.
    pub(crate) vector_zoom: bool,
    pub(crate) vector_zoom_mode: crate::settings::VectorZoomMode,
    pub(crate) vector_zoom_cache: crate::image_zoom::ImageZoomCache,
    /// Imported custom font files (TTF/OTF).
    pub(crate) custom_fonts: Vec<PathBuf>,
    /// Active custom font file; None = built-in UiFont.
    pub(crate) custom_font: Option<PathBuf>,
    /// Panel visibility (F5–F8), persisted.
    pub(crate) show_tools_panel: bool,
    pub(crate) show_history_panel: bool,
    pub(crate) show_layers_panel: bool,
    pub(crate) show_colors_panel: bool,
    /// Right settings bar (F9), independent of F7/F8 and the Alt+X dialog.
    pub(crate) show_side_panel: bool,
    pub(crate) window_design: crate::settings::WindowDesign,
    pub(crate) panel_geometry: [crate::settings::PanelWindowRect; 5],
    /// Once the user drags a compact Tools edge, keep that axis manual instead
    /// of feeding the automatic icon-grid size back into egui every frame.
    pub(crate) floating_tools_manual_size: [bool; 2],
    /// Current page of each single-panel wheel; not persisted.
    pub(crate) radial_pages: [usize; 5],
    pub(crate) radial_outer_radius: f32,
    pub(crate) radial_radii: [f32; 5],
    /// Current and target rotation of each radial wheel (not persisted).
    pub(crate) radial_rotation: [f32; 5],
    pub(crate) radial_rotation_target: [f32; 5],
    /// Selection last synced into the radial menus.
    pub(crate) radial_synced_tool: Tool,
    pub(crate) radial_synced_path: Vec<usize>,
    /// Persistent outer width of the image-picker dialog (not in settings).
    pub(crate) picker_dialog_width: f32,
    /// Active resize drag of a radial dial (drag left from its edge).
    pub(crate) radial_resize_panel: Option<PanelKind>,
    pub(crate) radial_resize_start_radius: f32,
    pub(crate) radial_resize_start_distance: f32,
    pub(crate) radial_click_button: crate::settings::RadialClickButton,
    pub(crate) radial_palette: Option<Vec<Rgba8>>,
    pub(crate) display_profile: Option<PathBuf>,
    pub(crate) softproof_profile: Option<PathBuf>,
    pub(crate) display_profile_input: String,
    pub(crate) softproof_profile_input: String,
    pub(crate) softproof: bool,
    pub(crate) export_icc: bool,
    pub(crate) rendering_intent: crate::settings::RenderingIntent,
    pub(crate) guides: Vec<Guide>,
    pub(crate) measurement: Option<(Point, Point)>,
    pub(crate) show_guides: bool,
    pub(crate) snap_to_guides: bool,
    pub(crate) guide_color: [u8; 3],
    pub(crate) measure_unit: crate::settings::MeasureUnit,
    pub(crate) angle_snap: f32,
    pub(crate) healing_strength: f32,
    pub(crate) liquify_options: LiquifyOptions,
    pub(crate) liquify_mode: LiquifyMode,
    pub(crate) content_fill_options: ContentFillOptions,
    pub(crate) edit_layer_mask: bool,
    pub(crate) adjustment_choice: usize,
    pub(crate) adjustment_edit: bool,
    /// Width of the right bar while it is open. Not persisted.
    pub(crate) side_open_width: f32,
    /// History memory limit in MiB.
    pub(crate) undo_memory_mb: u32,
    /// 2×2 checkerboard texture (repeat) behind transparent pixels.
    pub(crate) checker_texture: egui::TextureHandle,
    /// Thumbnail cache per layer id (refresh only on document changes).
    pub(crate) layer_thumbnails: crate::thumbs::ThumbnailCache,
    /// PDF export: page size, margin (pt), chosen target path and dialog.
    pub(crate) show_pdf_dialog: bool,
    /// Scanner-Dialog (Acquire → Scanner…).
    pub(crate) show_scanner_dialog: bool,
    pub(crate) scan_dpi: u32,
    /// Print dialog (A4/Letter/image size, margin, copies).
    pub(crate) show_print_dialog: bool,
    pub(crate) print_state: PrintDialogState,
    pub(crate) pdf_page: vpaint_io::PdfPageSize,
    pub(crate) pdf_margin: f32,
    pub(crate) pdf_path: Option<PathBuf>,
    /// MRU files (newest first, max 10).
    pub(crate) recent_files: Vec<PathBuf>,
    /// Folders recently opened in vkpaint, newest first (max 6).
    pub(crate) recent_dirs: Vec<PathBuf>,
    /// Last persisted settings (change detection for autosave).
    saved_settings: PersistedSettings,
    pub(crate) settings_dirty: bool,
    last_settings_save: Instant,

    pub(crate) zoom: f32,
    /// Screen offset of the document origin relative to `canvas_rect.min`.
    pub(crate) offset: egui::Vec2,
    /// A single mouse-wheel tick that may still become pan or trackpad zoom.
    pub(crate) scroll_hold: Option<(f64, (f32, f32))>,
    pub(crate) canvas_rect: egui::Rect,
    /// Cached document rectangles of the selection fill. Invalid as soon as
    /// the mask bytes change (checksum in `selection_fill`).
    pub(crate) selection_fill_cache: crate::selection_fill::SelectionFillCache,
    /// Transparency of the selected-area tint in percent (0..=100).
    pub(crate) selection_fill_transparency: u8,
    pub(crate) fit_pending: bool,
    /// Re-run the initial fit for a few frames: window/title-bar geometry is
    /// not final on the very first pass.
    pub(crate) fit_retry_frames: u8,

    pub(crate) dirty: bool,
    pub(crate) gpu_dirty: bool,
    /// Dirty rect for partial layer uploads (only brush/eraser/clone stamp
    /// on an active top-level bitmap layer).
    pub(crate) gpu_partial_upload: Option<(LayerId, Rect)>,
    pub(crate) path: Option<PathBuf>,

    pub(crate) stroke: Option<Stroke>,
    /// Alt+click source of the clone stamp (document coordinates).
    pub(crate) clone_source_anchor: Option<Point>,
    /// In-progress clone-stamp stroke.
    pub(crate) clone_stroke: Option<CloneStroke>,
    /// Recolor tool: sampled target color, tolerance and in-progress stroke.
    pub(crate) recolor_target: Option<Rgba8>,
    pub(crate) recolor_tolerance: u8,
    pub(crate) recolor_stroke: Option<RecolorStroke>,
    /// Pencil: last point of the 1 px stroke.
    pub(crate) pencil_last: Option<Point>,
    /// Freeform polygon: collected click points + cursor for the preview.
    pub(crate) freeform_points: Vec<Point>,
    pub(crate) freeform_cursor: Option<Point>,
    pub(crate) path_points: Vec<Point>,
    pub(crate) path_stroke_width: f32,
    pub(crate) path_text: String,
    pub(crate) path_text_size: f32,
    pub(crate) path_offset: f32,
    /// Last tool key for the Paint.NET group cycle (<1 s).
    pub(crate) last_tool_shortcut: Option<(char, std::time::Instant)>,
    /// Last applied effect for “Repeat last effect” (Ctrl+F).
    pub(crate) last_effect: Option<EffectSpec>,
    /// Recently used effect-menu entries, newest first (max 5).
    pub(crate) recent_effects: Vec<crate::effect_menu::EffectMenuId>,
    /// Active live preview (canvas) with the base document.
    pub(crate) live_effect_preview: Option<LiveEffectPreview>,
    /// “Layer properties” and “Image information” dialogs.
    pub(crate) show_layer_properties_dialog: bool,
    pub(crate) layer_properties: LayerPropertiesState,
    pub(crate) show_image_info_dialog: bool,
    pub(crate) drag: Option<DragState>,
    /// Last internally copied image, including the original selection geometry.
    pub(crate) copied_from: Option<crate::clipboard::ClipboardCopy>,
    /// Selection-only copy/paste; independent of the image clipboard.
    pub(crate) copied_selection: Option<vpaint_core::Selection>,
    /// Oversized paste waiting for a canvas decision.
    pub(crate) pending_paste: Option<PendingPaste>,
    /// Visible paste/move mode with transform handles.
    pub(crate) paste_transform: Option<PasteTransform>,
    pub(crate) floating_shape: Option<FloatingShape>,
    pub(crate) paste_drag: Option<PasteTransformDrag>,
    /// Move/deselect right after paste stays in the same history step.
    pub(crate) paste_move_pending: bool,
    pub(crate) cursor_doc: Option<Point>,

    pub(crate) status: String,
    pub(crate) error: Option<String>,
    /// Dismissible startup notice when the background update check finds a
    /// newer upstream commit.
    pub(crate) update_notice: Option<String>,
    update_check_rx: Option<std::sync::mpsc::Receiver<Option<String>>>,
    update_install_rx: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    pub(crate) update_can_install: bool,

    pub(crate) dialog: Option<FileDialog>,
    pub(crate) path_input: String,
    /// File-browser state (directory, entries, file name, error).
    pub(crate) browser_dir: std::path::PathBuf,
    pub(crate) browser_entries: Vec<BrowserEntry>,
    pub(crate) browser_filename: String,
    pub(crate) browser_error: Option<String>,
    /// Filter of the tile view (substring, case-insensitive).
    pub(crate) browser_query: String,
    pub(crate) browser_show_hidden: bool,
    /// Focus the file-name field when the dialog opens.
    pub(crate) browser_focus_name: bool,
    pub(crate) browser_view: crate::picker::BrowserView,
    pub(crate) picker: crate::picker::PickerCache,
    pub(crate) new_width: u32,
    pub(crate) new_height: u32,
    pub(crate) new_dpi_x: f32,
    pub(crate) new_dpi_y: f32,
    pub(crate) show_new_dialog: bool,
    pub(crate) show_batch_dialog: bool,
    pub(crate) show_timeline: bool,
    pub(crate) animation_frames: Vec<AnimationFrame>,
    pub(crate) animation_index: usize,
    pub(crate) animation_fps: u32,
    pub(crate) animation_looped: bool,
    pub(crate) onion_skin: bool,
    pub(crate) onion_opacity: f32,
    pub(crate) animation_playing: bool,
    pub(crate) animation_last_tick: Instant,
    pub(crate) animation_export_path: String,
    pub(crate) batch_input: String,
    pub(crate) batch_output: String,
    pub(crate) batch_format: String,
    pub(crate) batch_suffix: String,
    pub(crate) batch_resize_width: u32,
    pub(crate) batch_effect: usize,
    pub(crate) batch_amount: f32,
    pub(crate) show_gmic_dialog: bool,
    pub(crate) gmic_path: String,
    pub(crate) gmic_command: String,
    pub(crate) show_scribble_dialog: bool,
    pub(crate) scribble_marks: Option<vpaint_core::Surface>,
    pub(crate) scribble_preview: Option<vpaint_core::Surface>,
    pub(crate) scribble_iterations: u32,
    pub(crate) scribble_strength: f32,
    pub(crate) scribble_sigma: f32,
    pub(crate) scribble_guard: f32,
    pub(crate) scribble_session: usize,
    pub(crate) scribble_layer: u64,
    pub(crate) show_ai_colorize_dialog: bool,
    pub(crate) ai_colorize_program: String,
    pub(crate) ai_colorize_args: String,
    pub(crate) ai_colorize_model: String,
    pub(crate) ai_colorize_preset: crate::ai_colorize::AiPreset,
    pub(crate) ai_colorize_status: String,
    pub(crate) ai_colorize_dir: Option<std::path::PathBuf>,
    pub(crate) ai_job: Option<crate::ai_colorize::AiJob>,
    pub(crate) ai_target_session: usize,
    pub(crate) ai_target_layer: u64,
    pub(crate) pending: Option<PendingAction>,
    pub(crate) show_about: bool,
    pub(crate) show_shortcuts: bool,
    /// Brightness/contrast dialog open (Effects menu).
    pub(crate) show_brightness_contrast: bool,
    pub(crate) effect_params: BrightnessContrastParams,
    /// Gaussian-blur dialog open (Effects menu).
    pub(crate) show_blur_dialog: bool,
    pub(crate) blur_params: BlurParams,
    /// “Resize image…” dialog open (Image menu).
    pub(crate) show_resize_dialog: bool,
    pub(crate) resize_state: ResizeDialogState,
    /// Anime4K 2×/4× dialog (Image menu and Effects menu).
    pub(crate) show_ai_upscale_dialog: bool,
    pub(crate) ai_upscale_state: crate::ai_upscale_ui::AiUpscaleDialogState,
    /// Background preview jobs and inline final timings for AI effects.
    /// The wgpu device is not sent to this worker.
    pub(crate) ai_jobs: vpaint_core::JobService,
    pub(crate) ai_preview_cache: vpaint_core::EffectCache,
    pub(crate) show_ai_denoise_dialog: bool,
    pub(crate) show_ai_sharpen_dialog: bool,
    pub(crate) show_ai_eraser_dialog: bool,
    pub(crate) show_ai_matte_dialog: bool,
    pub(crate) show_ai_models_dialog: bool,
    pub(crate) ai_store_root: std::path::PathBuf,
    pub(crate) ai_license_accepted: bool,
    pub(crate) ai_tool_state: crate::ai_effects_ui::AiToolState,
    /// Levels dialog open (Effects menu).
    pub(crate) show_levels_dialog: bool,
    pub(crate) levels_params: LevelsParams,
    /// Posterize dialog open (Effects menu).
    pub(crate) show_posterize_dialog: bool,
    pub(crate) posterize_params: PosterizeParams,
    /// Pixelate dialog open (Effects menu).
    pub(crate) show_pixelate_dialog: bool,
    pub(crate) pixelate_params: PixelateParams,
    /// Edges dialog open (Effects menu).
    pub(crate) show_edge_detect_dialog: bool,
    pub(crate) edge_detect_params: EdgeDetectParams,
    /// Threshold dialog open (Effects menu).
    pub(crate) show_threshold_dialog: bool,
    pub(crate) threshold_params: ThresholdParams,
    /// Noise dialog open (Effects menu).
    pub(crate) show_noise_dialog: bool,
    pub(crate) noise_params: NoiseParams,
    /// Sharpen dialog open (Effects menu).
    pub(crate) show_sharpen_dialog: bool,
    pub(crate) sharpen_params: SharpenParams,
    /// Emboss dialog open (Effects menu).
    pub(crate) show_emboss_dialog: bool,
    pub(crate) emboss_params: EmbossParams,
    /// Curves dialog open (Effects menu).
    pub(crate) show_curves_dialog: bool,
    pub(crate) curves_params: CurvesParams,
    /// Curve control point currently being dragged.
    pub(crate) curves_drag: Option<usize>,
    /// Glow dialog open (Effects menu).
    pub(crate) show_glow_dialog: bool,
    pub(crate) glow_params: GlowParams,
    /// Oil-paint dialog open (Effects menu).
    pub(crate) show_oil_paint_dialog: bool,
    pub(crate) oil_paint_params: OilPaintParams,
    /// Motion-blur dialog open (Effects menu).
    pub(crate) show_motion_blur_dialog: bool,
    pub(crate) motion_blur_params: MotionBlurParams,
    /// Pencil-sketch dialog open (Effects menu).
    pub(crate) show_pencil_sketch_dialog: bool,
    pub(crate) pencil_sketch_params: PencilSketchParams,
    /// Hue/saturation dialog open (Effects menu).
    pub(crate) show_hue_saturation_dialog: bool,
    pub(crate) hue_saturation_params: HueSaturationParams,
    /// Vignette dialog (Effects menu).
    pub(crate) show_vignette_dialog: bool,
    pub(crate) vignette_params: VignetteParams,
    /// Ink sketch/clouds (Effects menu).
    pub(crate) show_ink_sketch_dialog: bool,
    pub(crate) ink_sketch_params: InkSketchParams,
    pub(crate) show_xdog_dialog: bool,
    pub(crate) xdog_params: crate::lineart_ui::XdogParams,
    pub(crate) show_sobel_line_dialog: bool,
    pub(crate) sobel_line_params: crate::lineart_ui::SobelLineParams,
    pub(crate) show_hatching_dialog: bool,
    pub(crate) hatching_params: crate::lineart_ui::HatchingParams,
    pub(crate) show_contour_dialog: bool,
    pub(crate) contour_params: crate::lineart_ui::ContourParams,
    pub(crate) show_clouds_dialog: bool,
    pub(crate) clouds_params: CloudsParams,
    /// Drop-shadow dialog (Effects menu).
    pub(crate) show_drop_shadow_dialog: bool,
    pub(crate) drop_shadow_params: DropShadowParams,
    /// Outline dialog (Effects menu).
    pub(crate) show_outline_dialog: bool,
    pub(crate) outline_params: OutlineParams,
    /// Radial/zoom blur (Effects menu).
    pub(crate) show_radial_blur_dialog: bool,
    pub(crate) radial_blur_params: RadialBlurParams,
    pub(crate) show_zoom_blur_dialog: bool,
    pub(crate) zoom_blur_params: ZoomBlurParams,
    /// Bulge/twist (Effects menu).
    pub(crate) show_bulge_dialog: bool,
    pub(crate) bulge_params: BulgeParams,
    pub(crate) show_twist_dialog: bool,
    pub(crate) twist_params: TwistParams,
    /// Black and white/median (Effects menu).
    pub(crate) show_black_and_white_dialog: bool,
    pub(crate) black_and_white_params: BlackAndWhiteParams,
    pub(crate) show_median_dialog: bool,
    pub(crate) median_params: MedianBlurParams,
    /// Surface blur/red eye (Effects menu).
    pub(crate) show_surface_blur_dialog: bool,
    pub(crate) surface_blur_params: SurfaceBlurParams,
    pub(crate) show_red_eye_dialog: bool,
    pub(crate) red_eye_params: RedEyeParams,
    /// Fragment/tiles (Effects menu).
    pub(crate) show_fragment_blur_dialog: bool,
    pub(crate) fragment_blur_params: FragmentBlurParams,
    pub(crate) show_tile_dialog: bool,
    pub(crate) tile_params: TileParams,
    /// Color balance/highlights & shadows (Effects menu).
    pub(crate) show_color_balance_dialog: bool,
    pub(crate) color_balance_params: ColorBalanceParams,
    pub(crate) show_highlights_shadows_dialog: bool,
    pub(crate) highlights_shadows_params: HighlightsShadowsParams,
    /// Julia fractal/Mandelbrot (Effects menu).
    pub(crate) show_julia_dialog: bool,
    pub(crate) julia_params: JuliaFractalParams,
    pub(crate) show_mandelbrot_dialog: bool,
    pub(crate) mandelbrot_params: MandelbrotParams,
    /// Lens/dents (Effects menu).
    pub(crate) show_lens_dialog: bool,
    pub(crate) lens_params: LensParams,
    pub(crate) show_dents_dialog: bool,
    pub(crate) dents_params: DentsParams,
    /// Bevel dialog (Effects menu).
    pub(crate) show_bevel_dialog: bool,
    pub(crate) bevel_params: BevelParams,
    /// Polar inversion/soften (Effects menu).
    pub(crate) show_polar_inversion_dialog: bool,
    pub(crate) polar_inversion_params: PolarInversionParams,
    pub(crate) show_soften_dialog: bool,
    pub(crate) soften_params: SoftenParams,
    /// Reduce noise (Effects menu).
    pub(crate) show_reduce_noise_dialog: bool,
    pub(crate) reduce_noise_params: ReduceNoiseParams,
    pub(crate) show_solarize_dialog: bool,
    pub(crate) solarize_params: SolarizeParams,
    pub(crate) show_vibrance_dialog: bool,
    pub(crate) vibrance_params: VibranceParams,
    pub(crate) show_colorize_dialog: bool,
    pub(crate) colorize_params: ColorizeParams,
    pub(crate) show_gradient_map_dialog: bool,
    pub(crate) gradient_map_params: GradientMapParams,
    pub(crate) show_oklch_tint_dialog: bool,
    pub(crate) oklch_tint_params: OklchTintParams,
    pub(crate) show_palette_map_dialog: bool,
    pub(crate) palette_map_params: PaletteMapParams,
    pub(crate) show_color_transfer_dialog: bool,
    pub(crate) color_transfer_params: ColorTransferParams,
    pub(crate) show_histogram_match_dialog: bool,
    pub(crate) histogram_match_params: HistogramMatchParams,
    pub(crate) show_cube_lut_dialog: bool,
    pub(crate) cube_lut_params: CubeLutParams,
    pub(crate) show_selective_chroma_dialog: bool,
    pub(crate) selective_chroma_params: SelectiveChromaParams,
    pub(crate) show_scanlines_dialog: bool,
    pub(crate) scanlines_params: ScanlinesParams,
    pub(crate) show_chromatic_dialog: bool,
    pub(crate) chromatic_params: ChromaticParams,
    pub(crate) show_frosted_dialog: bool,
    pub(crate) frosted_params: FrostedParams,
    pub(crate) show_wave_dialog: bool,
    pub(crate) wave_params: WaveParams,
    pub(crate) show_kaleidoscope_dialog: bool,
    pub(crate) kaleidoscope_params: KaleidoscopeParams,
    pub(crate) show_halftone_dialog: bool,
    pub(crate) halftone_params: HalftoneParams,
    pub(crate) show_duotone_dialog: bool,
    pub(crate) duotone_params: DuotoneParams,
    pub(crate) show_slice_dialog: bool,
    pub(crate) slice_params: SliceParams,
    pub(crate) glitch_dialogs: GlitchDialogs,
    pub(crate) show_thermal_dialog: bool,
    pub(crate) thermal_params: ThermalParams,
    pub(crate) show_mirror_dialog: bool,
    pub(crate) mirror_params: MirrorParams,
    pub(crate) show_offset_dialog: bool,
    pub(crate) offset_params: OffsetParams,
    pub(crate) show_shear_dialog: bool,
    pub(crate) shear_params: ShearParams,
    pub(crate) show_ripple_dialog: bool,
    pub(crate) ripple_params: RippleParams,
    pub(crate) show_bayer_dialog: bool,
    pub(crate) bayer_params: BayerParams,
    pub(crate) show_atkinson_dialog: bool,
    pub(crate) atkinson_params: AtkinsonParams,
    pub(crate) show_floyd_steinberg_dialog: bool,
    pub(crate) floyd_steinberg_params: FloydSteinbergParams,
    pub(crate) show_palette_dither_dialog: bool,
    pub(crate) palette_dither_params: PaletteDitherParams,
    pub(crate) show_blue_noise_dialog: bool,
    pub(crate) blue_noise_params: BlueNoiseParams,
    pub(crate) show_block_shift_dialog: bool,
    pub(crate) block_shift_params: BlockShiftParams,
    pub(crate) show_split_tone_dialog: bool,
    pub(crate) split_tone_params: SplitToneParams,
    pub(crate) show_bleach_dialog: bool,
    pub(crate) bleach_params: BleachParams,
    pub(crate) show_cyanotype_dialog: bool,
    pub(crate) cyanotype_params: CyanotypeParams,
    pub(crate) show_night_dialog: bool,
    pub(crate) night_params: NightParams,
    pub(crate) show_neonfy_dialog: bool,
    pub(crate) neonfy_params: NeonfyParams,
    /// Exposure/temperature/desaturate (Effects menu).
    pub(crate) show_exposure_dialog: bool,
    pub(crate) exposure_params: ExposureParams,
    pub(crate) show_temperature_tint_dialog: bool,
    pub(crate) temperature_tint_params: TemperatureTintParams,
    pub(crate) show_desaturate_dialog: bool,
    pub(crate) desaturate_params: DesaturateParams,
    /// Feather dialog open (soften selection).
    pub(crate) show_feather_dialog: bool,
    pub(crate) feather_radius: f32,
    /// “Transform selection…” dialog.
    pub(crate) show_selection_transform_dialog: bool,
    pub(crate) selection_transform_state: SelectionTransformDialogState,
    /// Magic-wand parameters (tolerance 0..=255, contiguous or global).
    pub(crate) magic_wand_tolerance: u8,
    /// Fill bucket RGBA tolerance; zero preserves exact-seed matching.
    pub(crate) fill_tolerance: u8,
    /// When set, Fill replaces every pixel in the selection (or the whole
    /// layer, if nothing is selected) with the primary color. Tolerance and
    /// coverage blending are ignored.
    pub(crate) fill_aggressive: bool,
    /// Headless stand-in for the system clipboard image. Production leaves
    /// this empty; tests and a failed system clipboard can still drive Ctrl+V.
    pub(crate) clipboard_image_override: Option<crate::clipboard::ClipboardImage>,
    pub(crate) magic_wand_contiguous: bool,
    /// Last magic-wand click for live updates of tolerance/contiguous.
    pub(crate) magic_wand_live: Option<MagicWandLive>,
    pub(crate) selection_preview: Option<SelectionPreview>,
    pub(crate) recolor_live: Option<RecolorLive>,
    /// “Canvas size…” dialog open (Image menu).
    pub(crate) show_canvas_size_dialog: bool,
    pub(crate) canvas_size_state: CanvasSizeDialogState,
    /// “Rotate…” dialog (free rotation) open.
    pub(crate) show_rotate_dialog: bool,
    pub(crate) rotate_degrees: f32,
    /// “Rotate/scale layer…” dialog (one history step).
    pub(crate) show_layer_transform_dialog: bool,
    pub(crate) layer_transform_angle: f32,
    pub(crate) layer_transform_scale: f32,
    /// Mode for combining new selections with the existing one.
    pub(crate) selection_mode: SelectionCombineMode,

    /// Prevents a slider drag from creating many history entries.
    pub(crate) opacity_edit: bool,
    /// Allows the window to close (after a confirmed discard).
    pub(crate) allow_close: bool,
    pub(crate) window_title: String,
    /// All open document tabs; the active fields (doc/history/...) mirror
    /// session `active_session`.
    pub(crate) sessions: Vec<DocumentSession>,
    pub(crate) active_session: usize,
    /// Path batches from further instances (single-instance socket).
    pub(crate) instance_rx: Option<std::sync::mpsc::Receiver<Vec<PathBuf>>>,
    /// Portable mode: paths next to the executable.
    pub(crate) portable: Option<crate::portable::PortablePaths>,
}

impl EditorApp {
    pub(crate) fn new(
        cc: &eframe::CreationContext<'_>,
        initial: Vec<PathBuf>,
        instance_rx: Option<std::sync::mpsc::Receiver<Vec<PathBuf>>>,
        portable: Option<crate::portable::PortablePaths>,
    ) -> Self {
        let mut initial_paths = initial.into_iter();
        let initial = initial_paths.next();
        let portable_root = portable.as_ref().map(|paths| paths.root.as_path());
        let settings = crate::settings::load_in(portable_root);
        let mut doc = Document::new(1280, 800);
        doc.name = "Unnamed".to_owned();
        let mut path = None;
        let mut status = "Ready. Open a file via CLI, drag & drop, or the File menu.".to_owned();
        let mut error = None;

        if let Some(p) = initial {
            match actions::load_document(&p) {
                Ok(loaded) => {
                    doc = loaded;
                    status = format!("Opened: {}", p.display());
                    path = Some(p);
                }
                Err(err) => {
                    error = Some(format!("Open failed ({}): {err:#}", p.display()));
                }
            }
        }

        let mut gpu = GpuBridge::new(cc, &doc);
        let texture_id = gpu.texture(&cc.egui_ctx, false, &doc, None, None, false);

        let mut app = Self::from_loaded(
            doc,
            gpu,
            texture_id,
            path,
            status,
            error,
            settings,
            &cc.egui_ctx,
        );
        if let Some(path) = app.path.clone() {
            app.remember_recent(&path);
        }
        app.instance_rx = instance_rx;
        app.portable = portable;
        app.plugin_host = crate::plugins::PluginHost::load_default_in(
            app.portable.as_ref().map(|paths| paths.root.as_path()),
        );
        for path in initial_paths {
            app.load_path(path);
        }
        app.start_update_check(&cc.egui_ctx);
        app
    }

    /// Builds app state from already loaded parts (testable without a GPU).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_loaded(
        doc: Document,
        gpu: GpuBridge,
        texture_id: Option<egui::TextureId>,
        path: Option<PathBuf>,
        status: String,
        error: Option<String>,
        settings: PersistedSettings,
        ctx: &egui::Context,
    ) -> Self {
        // Canvas zoom shortcuts (Ctrl+Plus/Minus/0) share keys with egui's
        // built-in whole-UI zoom. Disable that global UI zoom so Ctrl+Plus
        // only scales the document and never rescales the panels/status bar.
        ctx.options_mut(|options| options.zoom_with_keyboard = false);
        // The editor's intended compact UI scale. This equals the previous
        // Ctrl+- three times (1.0 -> 0.7) and avoids the canvas-zoom shortcut
        // colliding with egui's global UI zoom.
        ctx.set_zoom_factor(0.7);
        let color_hex_input = crate::color_ui::format_hex(settings.color());
        let recent_effects = crate::effect_menu::ids_from_settings(&settings.recent_effects);
        let mut history = History::new(settings.undo_limit.max(1));
        history.set_memory_limit(undo_memory_limit_bytes(settings.undo_memory_mb));
        let animation_frames = vec![AnimationFrame {
            document: doc.clone(),
            delay_ms: 100,
        }];
        let mut app = Self {
            doc,
            history,
            gpu,
            texture_id,
            tool: Tool::Brush,
            brush: BrushSettings {
                radius: settings.brush_radius,
                hardness: settings.brush_hardness,
                opacity: settings.brush_opacity,
                spacing: settings.brush_spacing,
                flow: settings.brush_flow,
                airbrush: settings.brush_airbrush,
                dynamics_size: settings.brush_dynamics_size,
                dynamics_opacity: settings.brush_dynamics_opacity,
                ..BrushSettings::default()
            },
            brush_presets: settings.brush_presets.clone(),
            brush_preset_name: "Custom".to_owned(),
            color: settings.color(),
            color2: settings.secondary_color(),
            color_target: crate::color_ui::ColorTarget::Primary,
            color_hex_input,
            color_hex_invalid: false,
            shape_style: settings.shape_style,
            shape_stroke_width: settings.shape_stroke_width,
            shape_corner_radius: 12.0,
            curve_bend: 0.0,
            gradient_kind: settings.gradient_kind,
            show_text_dialog: false,
            text_params: TextParams::default(),
            text_position: Point::ZERO,
            collapsed_groups: BTreeSet::new(),
            show_effect_preview: true,
            effect_preview: crate::preview::EffectPreview::default(),
            pending_direct_effect: None,
            plugin_host: crate::plugins::PluginHost::load_default(),
            plugin_dialog: None,
            plugin_params: Vec::new(),
            plugin_preview: crate::preview::PluginPreview::default(),
            show_settings_dialog: false,
            show_visualizer_dialog: false,
            visualizer: settings.visualizer.clone(),
            visualizer_status: "Off".to_owned(),
            visualizer_bands: Vec::new(),
            audio: crate::visualizer::AudioSession::idle(),
            undo_limit: settings.undo_limit,
            checkerboard: settings.checkerboard,
            checker_size: settings.checker_size,
            show_grid: settings.show_grid,
            grid_size: settings.grid_size,
            show_rulers: settings.show_rulers,
            theme: settings.theme,
            ui_font: settings.ui_font,
            ui_font_size: settings.ui_font_size,
            vector_zoom: settings.vector_zoom,
            vector_zoom_mode: settings.vector_zoom_mode,
            vector_zoom_cache: crate::image_zoom::ImageZoomCache::default(),
            custom_fonts: settings.custom_fonts.clone(),
            custom_font: settings.custom_font.clone(),
            theme_accent: settings.theme_accent,
            show_tools_panel: settings.show_tools_panel,
            show_history_panel: settings.show_history_panel,
            show_layers_panel: settings.show_layers_panel,
            show_colors_panel: settings.show_colors_panel,
            show_side_panel: settings.show_side_panel,
            window_design: settings.window_design,
            panel_geometry: settings.panel_geometry,
            floating_tools_manual_size: [false, false],
            radial_pages: [0; 5],
            radial_outer_radius: settings.radial_outer_radius,
            radial_radii: settings.radial_radii,
            radial_rotation: [-std::f32::consts::FRAC_PI_2; 5],
            radial_rotation_target: [-std::f32::consts::FRAC_PI_2; 5],
            radial_synced_tool: Tool::Brush,
            radial_synced_path: Vec::new(),
            picker_dialog_width: 960.0,
            radial_resize_panel: None,
            radial_resize_start_radius: 0.0,
            radial_resize_start_distance: 0.0,
            radial_click_button: settings.radial_click_button,
            radial_palette: settings.radial_palette.as_ref().map(|colors| {
                colors
                    .iter()
                    .map(|rgb| Rgba8::opaque(rgb[0], rgb[1], rgb[2]))
                    .collect()
            }),
            display_profile_input: settings
                .display_profile
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            softproof_profile_input: settings
                .softproof_profile
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            display_profile: settings.display_profile.clone(),
            softproof_profile: settings.softproof_profile.clone(),
            softproof: settings.softproof,
            export_icc: settings.export_icc,
            rendering_intent: settings.rendering_intent,
            guides: Vec::new(),
            measurement: None,
            show_guides: settings.show_guides,
            snap_to_guides: settings.snap_to_guides,
            guide_color: settings.guide_color,
            measure_unit: settings.measure_unit,
            angle_snap: settings.angle_snap,
            edit_layer_mask: false,
            adjustment_choice: 0,
            adjustment_edit: false,
            healing_strength: 0.8,
            liquify_options: LiquifyOptions::default(),
            liquify_mode: LiquifyMode::Push,
            content_fill_options: ContentFillOptions::default(),
            side_open_width: 300.0,
            undo_memory_mb: settings.undo_memory_mb,
            checker_texture: checkerboard_texture(ctx),
            layer_thumbnails: crate::thumbs::ThumbnailCache::default(),
            show_pdf_dialog: false,
            show_scanner_dialog: false,
            scan_dpi: crate::acquire::DEFAULT_SCAN_DPI,
            show_print_dialog: false,
            print_state: PrintDialogState::default(),
            pdf_page: vpaint_io::PdfPageSize::A4,
            pdf_margin: DEFAULT_PDF_MARGIN_PT,
            pdf_path: None,
            recent_files: settings.recent_files.clone(),
            recent_dirs: settings.recent_dirs.clone(),
            saved_settings: settings.clone(),
            settings_dirty: false,
            last_settings_save: Instant::now(),
            zoom: 1.0,
            offset: egui::Vec2::ZERO,
            scroll_hold: None,
            canvas_rect: egui::Rect::from_min_size(
                egui::pos2(150.0, 40.0),
                egui::vec2(900.0, 700.0),
            ),
            selection_fill_cache: crate::selection_fill::SelectionFillCache::default(),
            selection_fill_transparency: settings.selection_fill_transparency,
            fit_pending: true,
            fit_retry_frames: 4,
            dirty: false,
            gpu_dirty: true,
            gpu_partial_upload: None,
            path,
            stroke: None,
            clone_source_anchor: None,
            clone_stroke: None,
            recolor_target: None,
            recolor_tolerance: DEFAULT_RECOLOR_TOLERANCE,
            recolor_stroke: None,
            pencil_last: None,
            freeform_points: Vec::new(),
            freeform_cursor: None,
            path_points: Vec::new(),
            path_stroke_width: 2.0,
            path_text: String::new(),
            path_text_size: 24.0,
            path_offset: 0.0,
            last_tool_shortcut: None,
            last_effect: None,
            recent_effects,
            live_effect_preview: None,
            show_layer_properties_dialog: false,
            layer_properties: LayerPropertiesState::default(),
            show_image_info_dialog: false,
            drag: None,
            copied_from: None,
            clipboard_image_override: None,
            copied_selection: None,
            pending_paste: None,
            paste_transform: None,
            floating_shape: None,
            paste_drag: None,
            paste_move_pending: false,
            cursor_doc: None,
            status,
            error,
            dialog: None,
            path_input: String::new(),
            browser_dir: home_dir(),
            browser_entries: Vec::new(),
            browser_filename: String::new(),
            browser_error: None,
            browser_query: String::new(),
            browser_show_hidden: false,
            browser_focus_name: false,
            browser_view: crate::picker::BrowserView::List,
            picker: crate::picker::PickerCache::default(),
            new_width: 1280,
            new_height: 800,
            new_dpi_x: 96.0,
            new_dpi_y: 96.0,
            show_new_dialog: false,
            show_batch_dialog: false,
            show_timeline: false,
            animation_frames,
            animation_index: 0,
            animation_fps: 10,
            animation_looped: true,
            onion_skin: false,
            onion_opacity: 0.35,
            animation_playing: false,
            animation_last_tick: Instant::now(),
            animation_export_path: "animation.gif".to_owned(),
            batch_input: String::new(),
            batch_output: String::new(),
            batch_format: "png".to_owned(),
            batch_suffix: "_vpaint".to_owned(),
            batch_resize_width: 0,
            batch_effect: 0,
            batch_amount: 0.2,
            show_gmic_dialog: false,
            gmic_path: settings.gmic_path.clone(),
            gmic_command: settings.gmic_command.clone(),
            show_scribble_dialog: false,
            scribble_marks: None,
            scribble_preview: None,
            scribble_iterations: 12,
            scribble_strength: 1.0,
            scribble_sigma: 0.08,
            scribble_guard: 0.15,
            scribble_session: 0,
            scribble_layer: 0,
            show_ai_colorize_dialog: false,
            ai_colorize_program: settings.ai_colorize_program.clone(),
            ai_colorize_args: settings.ai_colorize_args.clone(),
            ai_colorize_model: settings.ai_colorize_model.clone(),
            ai_colorize_preset: settings.ai_colorize_preset,
            ai_colorize_status: "Idle. No model is downloaded.".to_owned(),
            ai_colorize_dir: None,
            ai_job: None,
            ai_target_session: 0,
            ai_target_layer: 0,
            pending: None,
            show_about: false,
            show_shortcuts: false,
            show_brightness_contrast: false,
            effect_params: BrightnessContrastParams::default(),
            show_blur_dialog: false,
            blur_params: BlurParams::default(),
            show_resize_dialog: false,
            resize_state: ResizeDialogState::new(1280, 800),
            show_ai_upscale_dialog: false,
            ai_upscale_state: crate::ai_upscale_ui::AiUpscaleDialogState::default(),
            ai_jobs: vpaint_core::JobService::new(),
            ai_preview_cache: vpaint_core::EffectCache::new(8 * 1024 * 1024),
            show_ai_denoise_dialog: false,
            show_ai_sharpen_dialog: false,
            show_ai_eraser_dialog: false,
            show_ai_matte_dialog: false,
            show_ai_models_dialog: false,
            ai_store_root: vpaint_core::ai_models::default_ai_dir(),
            ai_license_accepted: false,
            ai_tool_state: crate::ai_effects_ui::AiToolState::default(),
            show_levels_dialog: false,
            levels_params: LevelsParams::default(),
            show_posterize_dialog: false,
            posterize_params: PosterizeParams::default(),
            show_pixelate_dialog: false,
            pixelate_params: PixelateParams::default(),
            show_edge_detect_dialog: false,
            edge_detect_params: EdgeDetectParams::default(),
            show_threshold_dialog: false,
            threshold_params: ThresholdParams::default(),
            show_noise_dialog: false,
            noise_params: NoiseParams::default(),
            show_sharpen_dialog: false,
            sharpen_params: SharpenParams::default(),
            show_emboss_dialog: false,
            emboss_params: EmbossParams::default(),
            show_curves_dialog: false,
            curves_params: CurvesParams::default(),
            curves_drag: None,
            show_glow_dialog: false,
            glow_params: GlowParams::default(),
            show_oil_paint_dialog: false,
            oil_paint_params: OilPaintParams::default(),
            show_motion_blur_dialog: false,
            motion_blur_params: MotionBlurParams::default(),
            show_pencil_sketch_dialog: false,
            pencil_sketch_params: PencilSketchParams::default(),
            show_hue_saturation_dialog: false,
            hue_saturation_params: HueSaturationParams::default(),
            show_vignette_dialog: false,
            vignette_params: VignetteParams::default(),
            show_ink_sketch_dialog: false,
            ink_sketch_params: InkSketchParams::default(),
            show_xdog_dialog: false,
            xdog_params: crate::lineart_ui::XdogParams::default(),
            show_sobel_line_dialog: false,
            sobel_line_params: crate::lineart_ui::SobelLineParams::default(),
            show_hatching_dialog: false,
            hatching_params: crate::lineart_ui::HatchingParams::default(),
            show_contour_dialog: false,
            contour_params: crate::lineart_ui::ContourParams::default(),
            show_clouds_dialog: false,
            clouds_params: CloudsParams::default(),
            show_drop_shadow_dialog: false,
            drop_shadow_params: DropShadowParams::default(),
            show_outline_dialog: false,
            outline_params: OutlineParams::default(),
            show_radial_blur_dialog: false,
            radial_blur_params: RadialBlurParams::default(),
            show_zoom_blur_dialog: false,
            zoom_blur_params: ZoomBlurParams::default(),
            show_bulge_dialog: false,
            bulge_params: BulgeParams::default(),
            show_twist_dialog: false,
            twist_params: TwistParams::default(),
            show_black_and_white_dialog: false,
            black_and_white_params: BlackAndWhiteParams::default(),
            show_median_dialog: false,
            median_params: MedianBlurParams::default(),
            show_surface_blur_dialog: false,
            surface_blur_params: SurfaceBlurParams::default(),
            show_red_eye_dialog: false,
            red_eye_params: RedEyeParams::default(),
            show_fragment_blur_dialog: false,
            fragment_blur_params: FragmentBlurParams::default(),
            show_tile_dialog: false,
            tile_params: TileParams::default(),
            show_color_balance_dialog: false,
            color_balance_params: ColorBalanceParams::default(),
            show_highlights_shadows_dialog: false,
            highlights_shadows_params: HighlightsShadowsParams::default(),
            show_julia_dialog: false,
            julia_params: JuliaFractalParams::default(),
            show_mandelbrot_dialog: false,
            mandelbrot_params: MandelbrotParams::default(),
            show_lens_dialog: false,
            lens_params: LensParams::default(),
            show_dents_dialog: false,
            dents_params: DentsParams::default(),
            show_bevel_dialog: false,
            bevel_params: BevelParams::default(),
            show_polar_inversion_dialog: false,
            polar_inversion_params: PolarInversionParams::default(),
            show_soften_dialog: false,
            soften_params: SoftenParams::default(),
            show_reduce_noise_dialog: false,
            reduce_noise_params: ReduceNoiseParams::default(),
            show_solarize_dialog: false,
            solarize_params: SolarizeParams::default(),
            show_vibrance_dialog: false,
            vibrance_params: VibranceParams::default(),
            show_colorize_dialog: false,
            colorize_params: ColorizeParams::default(),
            show_gradient_map_dialog: false,
            gradient_map_params: GradientMapParams::default(),
            show_oklch_tint_dialog: false,
            oklch_tint_params: OklchTintParams::default(),
            show_palette_map_dialog: false,
            palette_map_params: PaletteMapParams::default(),
            show_color_transfer_dialog: false,
            color_transfer_params: ColorTransferParams::default(),
            show_histogram_match_dialog: false,
            histogram_match_params: HistogramMatchParams::default(),
            show_cube_lut_dialog: false,
            cube_lut_params: CubeLutParams::default(),
            show_selective_chroma_dialog: false,
            selective_chroma_params: SelectiveChromaParams::default(),
            show_scanlines_dialog: false,
            scanlines_params: ScanlinesParams::default(),
            show_chromatic_dialog: false,
            chromatic_params: ChromaticParams::default(),
            show_frosted_dialog: false,
            frosted_params: FrostedParams::default(),
            show_wave_dialog: false,
            wave_params: WaveParams::default(),
            show_kaleidoscope_dialog: false,
            kaleidoscope_params: KaleidoscopeParams::default(),
            show_halftone_dialog: false,
            halftone_params: HalftoneParams::default(),
            show_duotone_dialog: false,
            duotone_params: DuotoneParams::default(),
            show_slice_dialog: false,
            slice_params: SliceParams::default(),
            glitch_dialogs: GlitchDialogs::default(),
            show_thermal_dialog: false,
            thermal_params: ThermalParams::default(),
            show_mirror_dialog: false,
            mirror_params: MirrorParams::default(),
            show_offset_dialog: false,
            offset_params: OffsetParams::default(),
            show_shear_dialog: false,
            shear_params: ShearParams::default(),
            show_ripple_dialog: false,
            ripple_params: RippleParams::default(),
            show_bayer_dialog: false,
            bayer_params: BayerParams::default(),
            show_atkinson_dialog: false,
            atkinson_params: AtkinsonParams::default(),
            show_floyd_steinberg_dialog: false,
            floyd_steinberg_params: FloydSteinbergParams::default(),
            show_palette_dither_dialog: false,
            palette_dither_params: PaletteDitherParams::default(),
            show_blue_noise_dialog: false,
            blue_noise_params: BlueNoiseParams::default(),
            show_block_shift_dialog: false,
            block_shift_params: BlockShiftParams::default(),
            show_split_tone_dialog: false,
            split_tone_params: SplitToneParams::default(),
            show_bleach_dialog: false,
            bleach_params: BleachParams::default(),
            show_cyanotype_dialog: false,
            cyanotype_params: CyanotypeParams::default(),
            show_night_dialog: false,
            night_params: NightParams::default(),
            show_neonfy_dialog: false,
            neonfy_params: NeonfyParams::default(),
            show_exposure_dialog: false,
            exposure_params: ExposureParams::default(),
            show_temperature_tint_dialog: false,
            temperature_tint_params: TemperatureTintParams::default(),
            show_desaturate_dialog: false,
            desaturate_params: DesaturateParams::default(),
            show_feather_dialog: false,
            feather_radius: DEFAULT_FEATHER_RADIUS,
            show_selection_transform_dialog: false,
            selection_transform_state: SelectionTransformDialogState::default(),
            magic_wand_tolerance: 24,
            fill_tolerance: 0,
            fill_aggressive: false,
            magic_wand_contiguous: true,
            magic_wand_live: None,
            selection_preview: None,
            recolor_live: None,
            show_canvas_size_dialog: false,
            canvas_size_state: CanvasSizeDialogState::new(1280, 800),
            show_rotate_dialog: false,
            rotate_degrees: 0.0,
            show_layer_transform_dialog: false,
            layer_transform_angle: 0.0,
            layer_transform_scale: 1.0,
            selection_mode: SelectionCombineMode::Replace,
            opacity_edit: false,
            allow_close: false,
            window_title: String::new(),
            sessions: Vec::new(),
            active_session: 0,
            instance_rx: None,
            portable: None,
            update_notice: None,
            update_check_rx: None,
            update_install_rx: None,
            update_can_install: false,
        };
        app.sessions.push(app.snapshot_active_session());
        // egui activates new font definitions at the start of the next pass.
        // Install them before the first update so custom radial families are
        // bound when the first frame draws.
        crate::theme::install_ui_font(ctx, app.ui_font, app.custom_font.as_deref());
        crate::theme::install_ui_font_size(ctx, app.ui_font_size);
        app
    }

    /// Check the git checkout recorded by the installer without blocking the
    /// first frame. The updater remains opt-in: this only displays a notice
    /// and never builds, downloads, or replaces files.
    fn start_update_check(&mut self, ctx: &egui::Context) {
        let Some(context) = installed_update_context() else {
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        self.update_check_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            // Normal check fetches origin too. If that is unavailable (offline
            // or no remote configured), still detect local commits in the
            // recorded checkout with --no-pull.
            let result = run_update_check(
                &context.script,
                context.prefix.as_deref(),
                &context.source,
                false,
            )
            .or_else(|_| {
                run_update_check(
                    &context.script,
                    context.prefix.as_deref(),
                    &context.source,
                    true,
                )
            })
            .ok()
            .flatten();
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    fn poll_update_check(&mut self) {
        let received = self
            .update_check_rx
            .as_ref()
            .and_then(|rx| match rx.try_recv() {
                Ok(result) => Some(Some(result)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(None),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
            });
        if let Some(result) = received {
            self.update_check_rx = None;
            if let Some(Some(message)) = result {
                self.update_notice = Some(message);
                self.update_can_install = true;
            }
        }
    }

    /// Runs the installed updater in the background after the user clicks
    /// "Update" in the startup banner. The running editor keeps the old binary
    /// until the user restarts; this never exits or reloads automatically.
    pub(crate) fn start_update_install(&mut self, ctx: &egui::Context) {
        if self.update_install_rx.is_some() {
            return;
        }
        let Some(context) = installed_update_context() else {
            self.update_notice =
                Some("Update failed: no installed updater/checkout metadata found.".to_owned());
            self.update_can_install = false;
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        self.update_install_rx = Some(rx);
        self.update_can_install = false;
        self.update_notice = Some("Updating vpaint in the background…".to_owned());
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            // The real update action must not pass --check.
            let mut cmd = std::process::Command::new(&context.script);
            cmd.env("VPAINT_UPDATE_SOURCE", &context.source);
            if let Some(prefix) = &context.prefix {
                cmd.arg("--prefix").arg(prefix);
            }
            cmd.stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped());
            let result = match cmd.output() {
                Ok(output) if output.status.success() => {
                    update_install_notice_from_stdout(&String::from_utf8_lossy(&output.stdout))
                }
                Ok(output) => Err(update_error_summary(&output)),
                Err(error) => Err(format!("could not start updater: {error}")),
            };
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    fn poll_update_install(&mut self) {
        let received = self
            .update_install_rx
            .as_ref()
            .and_then(|rx| match rx.try_recv() {
                Ok(result) => Some(Some(result)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(None),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
            });
        if let Some(result) = received {
            self.update_install_rx = None;
            match result {
                Some(Ok(notice)) => {
                    self.update_notice = Some(notice);
                    self.update_can_install = false;
                }
                Some(Err(error)) => {
                    self.update_notice = Some(format!("Update failed: {error}"));
                    self.update_can_install = true;
                }
                None => {
                    self.update_notice =
                        Some("Update failed: updater stopped unexpectedly.".to_owned());
                    self.update_can_install = true;
                }
            }
        }
    }

    /// Test constructor without a real wgpu render state (CPU stub).
    #[cfg(test)]
    pub(crate) fn test_new(doc: Document) -> Self {
        let ctx = egui::Context::default();
        let mut app = Self::from_loaded(
            doc,
            GpuBridge::test_stub(),
            None,
            None,
            "Test".to_owned(),
            None,
            PersistedSettings::default(),
            &ctx,
        );
        // Tests do not load plugins from the real user directory.
        app.plugin_host = crate::plugins::PluginHost::empty();
        app
    }

    // --------------------------------------------------------- Settings

    /// Current settings from app state (persisted).
    pub(crate) fn current_settings(&self) -> PersistedSettings {
        PersistedSettings {
            version: crate::settings::SETTINGS_VERSION,
            color: self.color.to_array(),
            secondary_color: self.color2.to_array(),
            gradient_kind: self.gradient_kind,
            undo_limit: self.undo_limit,
            checkerboard: self.checkerboard,
            checker_size: self.checker_size,
            show_grid: self.show_grid,
            grid_size: self.grid_size,
            show_rulers: self.show_rulers,
            theme: self.theme,
            ui_font: self.ui_font,
            ui_font_size: self.ui_font_size,
            vector_zoom: self.vector_zoom,
            vector_zoom_mode: self.vector_zoom_mode,
            custom_fonts: self.custom_fonts.clone(),
            custom_font: self.custom_font.clone(),
            theme_accent: self.theme_accent,
            selection_fill_transparency: self.selection_fill_transparency,
            show_tools_panel: self.show_tools_panel,
            show_history_panel: self.show_history_panel,
            show_layers_panel: self.show_layers_panel,
            show_colors_panel: self.show_colors_panel,
            show_side_panel: self.show_side_panel,
            window_design: self.window_design,
            panel_geometry: self.panel_geometry,
            radial_outer_radius: self.radial_outer_radius,
            radial_radii: self.radial_radii,
            radial_click_button: self.radial_click_button,
            radial_palette: self.radial_palette.as_ref().map(|colors| {
                colors
                    .iter()
                    .map(|color| [color.r, color.g, color.b])
                    .collect()
            }),
            display_profile: self.display_profile.clone(),
            softproof_profile: self.softproof_profile.clone(),
            softproof: self.softproof,
            export_icc: self.export_icc,
            rendering_intent: self.rendering_intent,
            gmic_path: self.gmic_path.clone(),
            gmic_command: self.gmic_command.clone(),
            ai_colorize_program: self.ai_colorize_program.clone(),
            ai_colorize_args: self.ai_colorize_args.clone(),
            ai_colorize_model: self.ai_colorize_model.clone(),
            ai_colorize_preset: self.ai_colorize_preset,
            show_guides: self.show_guides,
            snap_to_guides: self.snap_to_guides,
            guide_color: self.guide_color,
            measure_unit: self.measure_unit,
            angle_snap: self.angle_snap,
            undo_memory_mb: self.undo_memory_mb,
            brush_radius: self.brush.radius,
            brush_hardness: self.brush.hardness,
            brush_opacity: self.brush.opacity,
            brush_spacing: self.brush.spacing,
            brush_flow: self.brush.flow,
            brush_airbrush: self.brush.airbrush,
            brush_dynamics_size: self.brush.dynamics_size,
            brush_dynamics_opacity: self.brush.dynamics_opacity,
            brush_presets: self.brush_presets.clone(),
            shape_style: self.shape_style,
            shape_stroke_width: self.shape_stroke_width,
            recent_files: self.recent_files.clone(),
            recent_dirs: self.recent_dirs.clone(),
            recent_effects: self
                .recent_effects
                .iter()
                .map(|id| id.as_str().to_owned())
                .collect(),
            last_path: self.path.clone(),
            visualizer: self.visualizer.clone(),
        }
        .sanitized()
    }

    /// Select display-only image filtering without changing the document,
    /// canvas zoom/offset, or egui's global zoom factor.
    pub(crate) fn set_vector_zoom(&mut self, enabled: bool, mode: crate::settings::VectorZoomMode) {
        if self.vector_zoom == enabled && self.vector_zoom_mode == mode {
            return;
        }
        self.vector_zoom = enabled;
        self.vector_zoom_mode = mode;
        self.vector_zoom_cache.invalidate();
        self.settings_dirty = true;
    }

    pub(crate) fn apply_brush_preset(&mut self, index: usize) {
        let Some(preset) = self
            .brush_presets
            .get(index)
            .cloned()
            .map(crate::settings::BrushPreset::sanitized)
        else {
            return;
        };
        self.brush = BrushSettings {
            radius: preset.radius,
            hardness: preset.hardness,
            opacity: preset.opacity,
            spacing: preset.spacing,
            flow: preset.flow,
            airbrush: preset.airbrush,
            dynamics_size: preset.dynamics_size,
            dynamics_opacity: preset.dynamics_opacity,
        };
        self.brush_preset_name = preset.name;
        self.settings_dirty = true;
    }

    pub(crate) fn save_brush_preset(&mut self) {
        let preset = crate::settings::BrushPreset {
            name: self.brush_preset_name.clone(),
            radius: self.brush.radius,
            hardness: self.brush.hardness,
            opacity: self.brush.opacity,
            spacing: self.brush.spacing,
            flow: self.brush.flow,
            airbrush: self.brush.airbrush,
            dynamics_size: self.brush.dynamics_size,
            dynamics_opacity: self.brush.dynamics_opacity,
        }
        .sanitized();
        if let Some(existing) = self
            .brush_presets
            .iter_mut()
            .find(|existing| existing.name == preset.name)
        {
            *existing = preset;
        } else {
            self.brush_presets.push(preset);
        }
        self.settings_dirty = true;
        self.status = "Brush preset saved".to_owned();
    }

    pub(crate) fn animation_display(&self) -> Surface {
        let mut surface = self.doc.composite();
        if self.animation_index > 0 {
            let previous = self.animation_frames[self.animation_index - 1]
                .document
                .composite();
            for (pixel, previous) in surface.pixels_mut().iter_mut().zip(previous.pixels()) {
                *pixel = vpaint_core::blend_over(
                    *pixel,
                    *previous,
                    BlendMode::Normal,
                    self.onion_opacity,
                );
            }
        }
        surface
    }

    /// The same overlay priority for the ordinary texture and enhanced zoom:
    /// softproof wins when both overlays are enabled.
    pub(crate) fn enhanced_display_source(&self) -> Option<Surface> {
        if self.softproof {
            match self.softproof_composite() {
                Ok(surface) => Some(surface),
                Err(message) => {
                    // The ordinary update path reports this same error. The
                    // display-only zoom path deliberately does not mutate app
                    // state while painting the canvas.
                    log::warn!("Softproof preview: {message}");
                    None
                }
            }
        } else if self.onion_skin {
            Some(self.animation_display())
        } else {
            None
        }
    }

    pub(crate) fn softproof_composite(&self) -> Result<Surface, String> {
        let target_path = self
            .softproof_profile
            .as_ref()
            .ok_or_else(|| "Softproof: choose a target ICC profile".to_owned())?;
        let target =
            std::fs::read(target_path).map_err(|error| format!("Softproof target: {error}"))?;
        let display = match &self.display_profile {
            Some(path) => {
                std::fs::read(path).map_err(|error| format!("Display profile: {error}"))?
            }
            None => vpaint_color::srgb_profile_bytes()
                .ok_or_else(|| "lcms2 is unavailable".to_owned())?,
        };
        let source = vpaint_color::srgb_profile_bytes()
            .ok_or_else(|| "lcms2 could not create sRGB".to_owned())?;
        let intent = match self.rendering_intent {
            crate::settings::RenderingIntent::Perceptual => {
                vpaint_color::RenderingIntent::Perceptual
            }
            crate::settings::RenderingIntent::RelativeColorimetric => {
                vpaint_color::RenderingIntent::RelativeColorimetric
            }
            crate::settings::RenderingIntent::Saturation => {
                vpaint_color::RenderingIntent::Saturation
            }
            crate::settings::RenderingIntent::AbsoluteColorimetric => {
                vpaint_color::RenderingIntent::AbsoluteColorimetric
            }
        };
        let surface = self.doc.composite();
        let mut rgba = surface.as_bytes().to_vec();
        vpaint_color::convert_between_profiles(&source, &target, intent, &mut rgba)
            .map_err(|error| error.to_string())?;
        vpaint_color::convert_between_profiles(&target, &display, intent, &mut rgba)
            .map_err(|error| error.to_string())?;
        Surface::from_pixels(
            surface.width(),
            surface.height(),
            rgba.as_chunks::<4>()
                .0
                .iter()
                .map(|p| Rgba8::new(p[0], p[1], p[2], p[3]))
                .collect(),
        )
        .ok_or_else(|| "Softproof produced invalid pixels".to_owned())
    }

    /// Remembers an opened/saved file in the MRU list.
    pub(crate) fn remember_recent(&mut self, path: &Path) {
        crate::settings::push_recent(&mut self.recent_files, path);
        if let Some(parent) = path.parent() {
            self.remember_recent_dir(parent);
        }
        self.settings_dirty = true;
    }

    /// Remembers a folder opened in vkpaint in its own history (max 6).
    pub(crate) fn remember_recent_dir(&mut self, dir: &Path) {
        if dir.as_os_str().is_empty() || !dir.is_dir() {
            return;
        }
        let before = self.recent_dirs.clone();
        crate::settings::push_recent_dir(&mut self.recent_dirs, dir);
        if before != self.recent_dirs {
            self.settings_dirty = true;
        }
    }

    pub(crate) fn clear_recent_files(&mut self) {
        if !self.recent_files.is_empty() {
            self.recent_files.clear();
            self.settings_dirty = true;
        }
    }

    /// Writes changed settings in a batch (max about once per second).
    fn persist_settings_if_needed(&mut self) {
        let current = self.current_settings();
        if current != self.saved_settings {
            self.settings_dirty = true;
        }
        if self.settings_dirty && self.last_settings_save.elapsed() >= Duration::from_secs(1) {
            crate::settings::save_in(&current, self.portable_root());
            self.saved_settings = current;
            self.settings_dirty = false;
            self.last_settings_save = Instant::now();
        }
    }

    // ------------------------------------------------------------------ Zoom

    pub(crate) fn zoom_at(&mut self, pointer: egui::Pos2, rect: egui::Rect, factor: f32) {
        let (zoom, offset) = crate::ops::zoom_at_math(
            self.zoom,
            (self.offset.x, self.offset.y),
            (pointer.x, pointer.y),
            (rect.min.x, rect.min.y),
            factor,
            MIN_ZOOM,
            MAX_ZOOM,
        );
        self.zoom = zoom;
        self.offset = egui::vec2(offset.0, offset.1);
    }

    /// Visibility of a panel.
    pub(crate) fn panel_visible(&self, panel: PanelKind) -> bool {
        match panel {
            PanelKind::Tools => self.show_tools_panel,
            PanelKind::History => self.show_history_panel,
            PanelKind::Layers => self.show_layers_panel,
            PanelKind::Colors => self.show_colors_panel,
            PanelKind::Settings => self.show_side_panel,
        }
    }

    fn set_panel_visible(&mut self, panel: PanelKind, visible: bool) {
        match panel {
            PanelKind::Tools => self.show_tools_panel = visible,
            PanelKind::History => self.show_history_panel = visible,
            PanelKind::Layers => self.show_layers_panel = visible,
            PanelKind::Colors => self.show_colors_panel = visible,
            PanelKind::Settings => self.show_side_panel = visible,
        }
        self.status = format!(
            "{}: {}",
            panel.label(),
            if visible { "visible" } else { "hidden" }
        );
    }

    /// F5–F8: toggle a panel.
    pub(crate) fn toggle_panel(&mut self, panel: PanelKind) {
        let visible = !self.panel_visible(panel);
        self.set_panel_visible(panel, visible);
    }

    /// Ctrl+Shift+F5–F8: reliably show a panel (reset).
    pub(crate) fn show_panel(&mut self, panel: PanelKind) {
        self.set_panel_visible(panel, true);
    }

    /// F9: show/hide the right settings bar. Not the Alt+X dialog.
    pub(crate) fn toggle_side_panel(&mut self) {
        self.set_side_panel_visible(!self.show_side_panel);
    }

    pub(crate) fn set_side_panel_visible(&mut self, visible: bool) {
        self.show_side_panel = visible;
        self.status = format!(
            "Settings panel: {}",
            if visible { "visible" } else { "hidden" }
        );
    }

    pub(crate) fn set_window_design(&mut self, design: crate::settings::WindowDesign) {
        if self.window_design != design {
            self.window_design = design;
            self.status = format!("Window design: {}", design.label());
            self.settings_dirty = true;
        }
    }

    pub(crate) fn panel_rect(&self, panel: PanelKind) -> crate::settings::PanelWindowRect {
        self.panel_geometry[panel as usize]
    }

    pub(crate) fn set_panel_rect(
        &mut self,
        panel: PanelKind,
        rect: crate::settings::PanelWindowRect,
    ) {
        let index = panel as usize;
        let min_width = if panel == PanelKind::Tools {
            26.0
        } else {
            80.0
        };
        let rect = rect
            .sanitized_with_min_width(crate::settings::default_panel_geometry()[index], min_width);
        if self.panel_geometry[index] != rect {
            self.panel_geometry[index] = rect;
            self.settings_dirty = true;
        }
    }

    pub(crate) fn effective_radial_palette(&self) -> Vec<Rgba8> {
        self.radial_palette
            .clone()
            .unwrap_or_else(|| crate::color_ui::PALETTE.to_vec())
    }

    pub(crate) fn set_radial_outer_radius(&mut self, radius: f32) {
        let radius = if radius.is_finite() {
            radius.clamp(
                crate::settings::MIN_RADIAL_OUTER_RADIUS,
                crate::settings::MAX_RADIAL_OUTER_RADIUS,
            )
        } else {
            crate::settings::DEFAULT_RADIAL_OUTER_RADIUS
        };
        if self.radial_outer_radius == radius
            && self.radial_radii.iter().all(|stored| *stored == radius)
        {
            return;
        }
        self.radial_outer_radius = radius;
        self.radial_radii = [radius; 5];
        let diameter = (radius + 16.0) * 2.0;
        for geometry in &mut self.panel_geometry {
            geometry.width = diameter;
            geometry.height = diameter;
        }
        self.settings_dirty = true;
    }

    /// Sets the size of exactly one radial wheel (edge drag).
    pub(crate) fn set_radial_panel_radius(&mut self, panel: PanelKind, radius: f32) {
        let radius = if radius.is_finite() {
            radius.clamp(
                crate::settings::MIN_RADIAL_OUTER_RADIUS,
                crate::settings::MAX_RADIAL_OUTER_RADIUS,
            )
        } else {
            crate::settings::DEFAULT_RADIAL_OUTER_RADIUS
        };
        let index = panel as usize;
        if (self.radial_radii[index] - radius).abs() < 0.001 {
            return;
        }
        self.radial_radii[index] = radius;
        let diameter = (radius + 16.0) * 2.0;
        self.panel_geometry[index].width = diameter;
        self.panel_geometry[index].height = diameter;
        self.settings_dirty = true;
    }

    /// Rotates the wheel so the clicked segment is centered at the top.
    pub(crate) fn rotate_radial_to_slot(
        &mut self,
        panel: PanelKind,
        segment_index: usize,
        segments: usize,
    ) {
        let index = panel as usize;
        let current = self.radial_rotation[index];
        self.radial_rotation_target[index] =
            crate::radial::radial_top_angle(current, segment_index, segments);
    }

    pub(crate) fn set_radial_click_button(&mut self, button: crate::settings::RadialClickButton) {
        if self.radial_click_button != button {
            self.radial_click_button = button;
            self.settings_dirty = true;
        }
    }

    pub(crate) fn set_radial_palette(&mut self, colors: Vec<Rgba8>) {
        let rgb = colors
            .iter()
            .map(|color| [color.r, color.g, color.b])
            .collect();
        let colors = crate::settings::sanitize_radial_palette(rgb)
            .iter()
            .map(|rgb| Rgba8::opaque(rgb[0], rgb[1], rgb[2]))
            .collect();
        if self.radial_palette.as_ref() != Some(&colors) {
            self.radial_palette = Some(colors);
            self.radial_pages[PanelKind::Colors as usize] = 0;
            self.settings_dirty = true;
        }
    }

    pub(crate) fn reset_radial_settings(&mut self) {
        self.set_radial_outer_radius(crate::settings::DEFAULT_RADIAL_OUTER_RADIUS);
        self.set_radial_click_button(crate::settings::RadialClickButton::Left);
        if self.radial_palette.is_some() {
            self.radial_palette = None;
            self.radial_pages[PanelKind::Colors as usize] = 0;
            self.settings_dirty = true;
        }
        self.status = "Radial settings reset".to_owned();
    }

    /// Window → Show/Hide All Panels: the four docks plus the settings bar.
    pub(crate) fn set_all_panels_visible(&mut self, visible: bool) {
        for panel in PanelKind::ALL {
            match panel {
                PanelKind::Tools => self.show_tools_panel = visible,
                PanelKind::History => self.show_history_panel = visible,
                PanelKind::Layers => self.show_layers_panel = visible,
                PanelKind::Colors => self.show_colors_panel = visible,
                PanelKind::Settings => self.show_side_panel = visible,
            }
        }
        self.show_side_panel = visible;
        self.status = format!("Panels: {}", if visible { "visible" } else { "hidden" });
    }

    /// Fits the document into the canvas on the next frame (Ctrl+B).
    pub(crate) fn zoom_to_window(&mut self) {
        self.fit_pending = true;
        self.status = "Zoom to window".to_owned();
    }

    /// Zooms to the active selection (Ctrl+Shift+B).
    pub(crate) fn add_guide(&mut self, vertical: bool, position: f32) {
        let limit = if vertical {
            self.doc.width()
        } else {
            self.doc.height()
        } as f32;
        let position = if position.is_finite() {
            position.clamp(0.0, limit)
        } else {
            0.0
        };
        self.guides.push(Guide { vertical, position });
        self.settings_dirty = true;
        self.status = format!("Guide added at {position:.1} px");
    }

    pub(crate) fn clear_guides(&mut self) {
        self.guides.clear();
        self.measurement = None;
        self.settings_dirty = true;
        self.status = "Guides cleared".to_owned();
    }

    pub(crate) fn zoom_to_selection(&mut self) -> bool {
        let Some(bounds) = self
            .doc
            .selection()
            .and_then(|selection| selection.bounds())
        else {
            self.status = "Zoom to selection: no selection.".to_owned();
            return false;
        };
        let rect = self.canvas_rect;
        let margin = 24.0f32;
        let avail = egui::vec2(
            (rect.width() - margin * 2.0).max(16.0),
            (rect.height() - margin * 2.0).max(16.0),
        );
        let width = bounds.width.max(1) as f32;
        let height = bounds.height.max(1) as f32;
        let zoom = (avail.x / width)
            .min(avail.y / height)
            .clamp(MIN_ZOOM, MAX_ZOOM);
        self.zoom = zoom;
        let center_x = (bounds.x as f32 + width * 0.5) * zoom;
        let center_y = (bounds.y as f32 + height * 0.5) * zoom;
        self.offset = egui::vec2(
            rect.width() * 0.5 - center_x,
            rect.height() * 0.5 - center_y,
        );
        self.status = format!(
            "Zoom to selection: {}×{} at {:.0} %",
            bounds.width,
            bounds.height,
            zoom * 100.0
        );
        true
    }

    /// Pans the canvas view (pan tool / H / middle mouse button).
    pub(crate) fn pan_by(&mut self, delta: egui::Vec2) {
        self.offset += delta;
    }

    /// Increases/decreases zoom around the pointer (zoom tool Z).
    pub(crate) fn zoom_tool_at(&mut self, pointer: egui::Pos2, factor: f32) {
        let rect = self.canvas_rect;
        self.zoom_at(pointer, rect, factor);
    }

    pub(crate) fn zoom_by(&mut self, factor: f32) {
        let rect = self.canvas_rect;
        self.zoom_at(rect.center(), rect, factor);
    }

    pub(crate) fn set_zoom(&mut self, zoom: f32) {
        let rect = self.canvas_rect;
        let factor = zoom / self.zoom.max(f32::EPSILON);
        self.zoom_at(rect.center(), rect, factor);
    }

    pub(crate) fn fit_to(&mut self, rect: egui::Rect) {
        let dw = self.doc.width().max(1) as f32;
        let dh = self.doc.height().max(1) as f32;
        let margin = 24.0f32;
        let avail = egui::vec2(
            (rect.width() - margin * 2.0).max(16.0),
            (rect.height() - margin * 2.0).max(16.0),
        );
        let zoom = (avail.x / dw).min(avail.y / dh).clamp(MIN_ZOOM, MAX_ZOOM);
        let size = egui::vec2(dw, dh) * zoom;
        self.zoom = zoom;
        self.offset = (rect.size() - size) / 2.0;
    }

    // -------------------------------------------------------------- Dialoge

    /// Opens “Resize image…” with the current document size.
    pub(crate) fn open_resize_dialog(&mut self) {
        let (dpi_x, dpi_y) = self.doc.dpi();
        self.resize_state =
            ResizeDialogState::with_dpi(self.doc.width(), self.doc.height(), dpi_x, dpi_y);
        self.show_resize_dialog = true;
    }

    /// Opens the feather dialog for the current selection.
    pub(crate) fn open_feather_dialog(&mut self) {
        self.cancel_selection_preview();
        if self.doc.selection().is_none() {
            self.status = "Blur: no selection.".to_owned();
            return;
        }
        self.selection_preview = Some(crate::app::SelectionPreview {
            kind: crate::app::SelectionPreviewKind::Feather,
            before: self.doc.snapshot(),
            previous_dirty: self.dirty,
        });
        self.show_feather_dialog = true;
    }

    /// Opens “Canvas size…” with the current document size.
    pub(crate) fn open_canvas_size_dialog(&mut self) {
        self.canvas_size_state = CanvasSizeDialogState::new(self.doc.width(), self.doc.height());
        self.show_canvas_size_dialog = true;
    }

    /// Opens “Rotate…” at 0°.
    pub(crate) fn open_rotate_dialog(&mut self) {
        self.rotate_degrees = 0.0;
        self.show_rotate_dialog = true;
    }

    /// Opens “Rotate/scale layer…” with neutral values.
    pub(crate) fn open_layer_transform_dialog(&mut self) {
        self.layer_transform_angle = 0.0;
        self.layer_transform_scale = 1.0;
        self.show_layer_transform_dialog = true;
    }

    /// Opens “Properties…” for the active layer/group.
    pub(crate) fn open_layer_properties_dialog(&mut self) {
        let path = self.active_path();
        if let Some(layer) = layer_at_path(&self.doc, &path) {
            self.layer_properties = LayerPropertiesState::from_layer(&path, layer);
            self.show_layer_properties_dialog = true;
        }
    }

    /// Opens “Properties…” for a concrete tree row (double-click).
    pub(crate) fn open_layer_properties_for_path(&mut self, path: &[usize]) {
        if let Some(layer) = layer_at_path(&self.doc, path) {
            self.layer_properties = LayerPropertiesState::from_layer(path, layer);
            self.show_layer_properties_dialog = true;
        }
    }

    pub(crate) fn open_image_info_dialog(&mut self) {
        self.show_image_info_dialog = true;
    }

    /// Refreshes the layer thumbnails (call only on document changes).
    pub(crate) fn refresh_layer_thumbnails(&mut self, ctx: &egui::Context) {
        crate::thumbs::refresh_thumbnail_cache(ctx, &self.doc, &mut self.layer_thumbnails);
    }

    /// Remembers the dirty rect of a brush/clone-stamp operation.
    ///
    /// Only for the active **top-level bitmap** layer; groups and group children
    /// disable partial uploads (full upload), as does a layer change.
    pub(crate) fn accumulate_partial_upload(&mut self, rect: Option<Rect>) {
        let Some(rect) = rect else {
            return;
        };
        if rect.is_empty() {
            return;
        }
        let path = self.active_path();
        if path.len() != 1 {
            self.gpu_partial_upload = None;
            return;
        }
        let Some(layer) = self.doc.layers().get(path[0]) else {
            self.gpu_partial_upload = None;
            return;
        };
        if layer.is_group() {
            self.gpu_partial_upload = None;
            return;
        }
        let layer_id = layer.id;
        self.gpu_partial_upload = Some(match self.gpu_partial_upload {
            Some((id, existing)) if id == layer_id => {
                (id, existing.union(rect).unwrap_or(existing))
            }
            _ => (layer_id, rect),
        });
    }

    /// Resets the partial upload (every non-brush mutation).
    pub(crate) fn clear_partial_upload(&mut self) {
        self.gpu_partial_upload = None;
    }

    /// Takes and validates the partial upload for the next texture build.
    pub(crate) fn take_partial_upload(&mut self) -> Option<(LayerId, Rect)> {
        let pending = self.gpu_partial_upload.take()?;
        let path = self.active_path();
        if path.len() != 1 {
            return None;
        }
        let layer = self.doc.layers().get(path[0])?;
        if layer.is_group() || layer.id != pending.0 {
            return None;
        }
        Some(pending)
    }

    /// Opens the text dialog at a canvas position (click with T).
    pub(crate) fn open_text_dialog(&mut self, position: Point) {
        if !crate::ops::document_contains_point(position, self.doc.width(), self.doc.height()) {
            self.status = "Text: click inside the canvas needed.".to_owned();
            return;
        }
        // Commit any active text transform before opening a new dialog.
        self.commit_paste_transform();
        self.text_position = position;
        self.text_params = TextParams {
            color: self.color,
            ..TextParams::default()
        };
        self.show_text_dialog = true;
    }

    /// Closes every transient (non-modal) dialog; `true` when one
    /// was open. Used by Esc.
    /// `true` while an effect dialog (including a direct effect) is open.
    pub(crate) fn any_effect_dialog_open(&self) -> bool {
        self.show_brightness_contrast
            || self.show_blur_dialog
            || self.show_levels_dialog
            || self.show_posterize_dialog
            || self.show_pixelate_dialog
            || self.show_edge_detect_dialog
            || self.show_threshold_dialog
            || self.show_noise_dialog
            || self.show_sharpen_dialog
            || self.show_emboss_dialog
            || self.show_curves_dialog
            || self.show_glow_dialog
            || self.show_oil_paint_dialog
            || self.show_motion_blur_dialog
            || self.show_pencil_sketch_dialog
            || self.show_hue_saturation_dialog
            || self.show_vignette_dialog
            || self.show_ink_sketch_dialog
            || self.show_xdog_dialog
            || self.show_sobel_line_dialog
            || self.show_hatching_dialog
            || self.show_contour_dialog
            || self.show_clouds_dialog
            || self.show_drop_shadow_dialog
            || self.show_outline_dialog
            || self.show_radial_blur_dialog
            || self.show_zoom_blur_dialog
            || self.show_bulge_dialog
            || self.show_twist_dialog
            || self.show_black_and_white_dialog
            || self.show_median_dialog
            || self.show_surface_blur_dialog
            || self.show_red_eye_dialog
            || self.show_fragment_blur_dialog
            || self.show_tile_dialog
            || self.show_color_balance_dialog
            || self.show_highlights_shadows_dialog
            || self.show_julia_dialog
            || self.show_mandelbrot_dialog
            || self.show_lens_dialog
            || self.show_dents_dialog
            || self.show_bevel_dialog
            || self.show_polar_inversion_dialog
            || self.show_soften_dialog
            || self.show_reduce_noise_dialog
            || self.show_solarize_dialog
            || self.show_vibrance_dialog
            || self.show_colorize_dialog
            || self.show_gradient_map_dialog
            || self.show_oklch_tint_dialog
            || self.show_palette_map_dialog
            || self.show_color_transfer_dialog
            || self.show_histogram_match_dialog
            || self.show_cube_lut_dialog
            || self.show_selective_chroma_dialog
            || self.show_scanlines_dialog
            || self.show_chromatic_dialog
            || self.show_frosted_dialog
            || self.show_wave_dialog
            || self.show_kaleidoscope_dialog
            || self.show_halftone_dialog
            || self.show_duotone_dialog
            || self.show_slice_dialog
            || self.glitch_dialogs.any_open()
            || self.show_thermal_dialog
            || self.show_mirror_dialog
            || self.show_offset_dialog
            || self.show_shear_dialog
            || self.show_ripple_dialog
            || self.show_bayer_dialog
            || self.show_atkinson_dialog
            || self.show_floyd_steinberg_dialog
            || self.show_palette_dither_dialog
            || self.show_blue_noise_dialog
            || self.show_block_shift_dialog
            || self.show_split_tone_dialog
            || self.show_bleach_dialog
            || self.show_cyanotype_dialog
            || self.show_night_dialog
            || self.show_neonfy_dialog
            || self.show_exposure_dialog
            || self.show_temperature_tint_dialog
            || self.show_desaturate_dialog
            || self.pending_direct_effect.is_some()
    }

    /// Drops the live preview and restores the base document.
    pub(crate) fn discard_live_effect_preview(&mut self) {
        if let Some(preview) = self.live_effect_preview.take() {
            let old_size = (self.doc.width(), self.doc.height());
            self.doc = preview.base;
            self.fit_pending = old_size != (self.doc.width(), self.doc.height());
            self.gpu_dirty = true;
            self.effect_preview.clear();
        }
    }

    /// Central hook after drawing: without an open effect dialog a
    /// leftover live preview is reset (Esc/window close).
    pub(crate) fn finish_live_effect_preview(&mut self) {
        if !self.any_effect_dialog_open() && self.live_effect_preview.is_some() {
            self.discard_live_effect_preview();
        }
    }

    /// Applies `spec` as a live preview on a copy of the base document.
    pub(crate) fn update_live_effect_preview(&mut self, spec: EffectSpec) {
        if !self.show_effect_preview || self.doc.active_layer().is_group() {
            self.discard_live_effect_preview();
            return;
        }
        let spec = spec.sanitized();
        let now = std::time::Instant::now();
        let base_doc = match &mut self.live_effect_preview {
            Some(preview) => {
                if preview.last_spec == spec {
                    return;
                }
                if !live_effect_preview_due(preview.last_update, now) {
                    return;
                }
                preview.last_spec = spec;
                preview.last_update = now;
                preview.base.clone()
            }
            None => {
                let base = self.doc.clone();
                self.live_effect_preview = Some(LiveEffectPreview {
                    base: base.clone(),
                    last_spec: spec,
                    last_update: now,
                });
                base
            }
        };
        let Some((result, _gpu_error)) = self.compute_effect_surface_for(
            &base_doc.active_layer().surface,
            &spec,
            base_doc.selection(),
        ) else {
            return;
        };
        let mut doc = base_doc;
        doc.active_layer_mut().surface = result;
        self.doc = doc;
        self.gpu_dirty = true;
    }

    pub(crate) fn close_transient_dialogs(&mut self) -> bool {
        if self.selection_preview.is_some() {
            self.cancel_selection_preview();
        }
        let scribble_open = self.show_scribble_dialog;
        if scribble_open {
            self.discard_scribble();
        }
        let any = scribble_open
            || self.any_effect_dialog_open()
            || self.show_brightness_contrast
            || self.show_blur_dialog
            || self.show_resize_dialog
            || self.show_ai_upscale_dialog
            || self.show_ai_denoise_dialog
            || self.show_ai_sharpen_dialog
            || self.show_ai_eraser_dialog
            || self.show_ai_matte_dialog
            || self.show_ai_models_dialog
            || self.show_levels_dialog
            || self.show_posterize_dialog
            || self.show_pixelate_dialog
            || self.show_edge_detect_dialog
            || self.show_threshold_dialog
            || self.show_noise_dialog
            || self.show_sharpen_dialog
            || self.show_emboss_dialog
            || self.show_curves_dialog
            || self.show_glow_dialog
            || self.show_oil_paint_dialog
            || self.show_motion_blur_dialog
            || self.show_pencil_sketch_dialog
            || self.show_hue_saturation_dialog
            || self.show_vignette_dialog
            || self.show_ink_sketch_dialog
            || self.show_xdog_dialog
            || self.show_sobel_line_dialog
            || self.show_hatching_dialog
            || self.show_contour_dialog
            || self.show_clouds_dialog
            || self.show_drop_shadow_dialog
            || self.show_outline_dialog
            || self.show_radial_blur_dialog
            || self.show_zoom_blur_dialog
            || self.show_bulge_dialog
            || self.show_twist_dialog
            || self.show_black_and_white_dialog
            || self.show_median_dialog
            || self.show_surface_blur_dialog
            || self.show_red_eye_dialog
            || self.show_fragment_blur_dialog
            || self.show_tile_dialog
            || self.show_color_balance_dialog
            || self.show_highlights_shadows_dialog
            || self.show_julia_dialog
            || self.show_mandelbrot_dialog
            || self.show_exposure_dialog
            || self.show_temperature_tint_dialog
            || self.show_desaturate_dialog
            || self.show_feather_dialog
            || self.show_selection_transform_dialog
            || self.show_canvas_size_dialog
            || self.show_rotate_dialog
            || self.show_layer_transform_dialog
            || self.show_text_dialog
            || self.pending_direct_effect.is_some()
            || self.plugin_dialog.is_some()
            || self.show_pdf_dialog
            || self.show_print_dialog
            || self.show_layer_properties_dialog
            || self.show_image_info_dialog;
        if any {
            self.show_brightness_contrast = false;
            self.show_blur_dialog = false;
            self.show_resize_dialog = false;
            self.show_ai_upscale_dialog = false;
            self.show_ai_denoise_dialog = false;
            self.show_ai_sharpen_dialog = false;
            self.show_ai_eraser_dialog = false;
            self.show_ai_matte_dialog = false;
            self.show_ai_models_dialog = false;
            self.show_levels_dialog = false;
            self.show_posterize_dialog = false;
            self.show_pixelate_dialog = false;
            self.show_edge_detect_dialog = false;
            self.show_threshold_dialog = false;
            self.show_noise_dialog = false;
            self.show_sharpen_dialog = false;
            self.show_emboss_dialog = false;
            self.show_curves_dialog = false;
            self.curves_drag = None;
            self.show_glow_dialog = false;
            self.show_oil_paint_dialog = false;
            self.show_motion_blur_dialog = false;
            self.show_pencil_sketch_dialog = false;
            self.show_hue_saturation_dialog = false;
            self.show_vignette_dialog = false;
            self.show_ink_sketch_dialog = false;
            self.show_xdog_dialog = false;
            self.show_sobel_line_dialog = false;
            self.show_hatching_dialog = false;
            self.show_contour_dialog = false;
            self.show_clouds_dialog = false;
            self.show_drop_shadow_dialog = false;
            self.show_outline_dialog = false;
            self.show_radial_blur_dialog = false;
            self.show_zoom_blur_dialog = false;
            self.show_bulge_dialog = false;
            self.show_twist_dialog = false;
            self.show_black_and_white_dialog = false;
            self.show_median_dialog = false;
            self.show_surface_blur_dialog = false;
            self.show_red_eye_dialog = false;
            self.show_fragment_blur_dialog = false;
            self.show_tile_dialog = false;
            self.show_color_balance_dialog = false;
            self.show_highlights_shadows_dialog = false;
            self.show_julia_dialog = false;
            self.show_mandelbrot_dialog = false;
            self.show_lens_dialog = false;
            self.show_dents_dialog = false;
            self.show_bevel_dialog = false;
            self.show_polar_inversion_dialog = false;
            self.show_soften_dialog = false;
            self.show_reduce_noise_dialog = false;
            self.show_solarize_dialog = false;
            self.show_vibrance_dialog = false;
            self.show_colorize_dialog = false;
            self.show_gradient_map_dialog = false;
            self.show_oklch_tint_dialog = false;
            self.show_palette_map_dialog = false;
            self.show_color_transfer_dialog = false;
            self.show_histogram_match_dialog = false;
            self.show_cube_lut_dialog = false;
            self.show_selective_chroma_dialog = false;
            self.show_scanlines_dialog = false;
            self.show_chromatic_dialog = false;
            self.show_frosted_dialog = false;
            self.show_wave_dialog = false;
            self.show_kaleidoscope_dialog = false;
            self.show_halftone_dialog = false;
            self.show_duotone_dialog = false;
            self.show_slice_dialog = false;
            self.glitch_dialogs.close_all();
            self.show_thermal_dialog = false;
            self.show_mirror_dialog = false;
            self.show_offset_dialog = false;
            self.show_shear_dialog = false;
            self.show_ripple_dialog = false;
            self.show_bayer_dialog = false;
            self.show_atkinson_dialog = false;
            self.show_floyd_steinberg_dialog = false;
            self.show_palette_dither_dialog = false;
            self.show_blue_noise_dialog = false;
            self.show_block_shift_dialog = false;
            self.show_split_tone_dialog = false;
            self.show_bleach_dialog = false;
            self.show_cyanotype_dialog = false;
            self.show_night_dialog = false;
            self.show_neonfy_dialog = false;
            self.show_exposure_dialog = false;
            self.show_temperature_tint_dialog = false;
            self.show_desaturate_dialog = false;
            self.show_feather_dialog = false;
            self.show_selection_transform_dialog = false;
            self.show_canvas_size_dialog = false;
            self.show_rotate_dialog = false;
            self.show_layer_transform_dialog = false;
            self.show_text_dialog = false;
            self.pending_direct_effect = None;
            self.plugin_dialog = None;
            self.show_pdf_dialog = false;
            self.pdf_path = None;
            self.show_layer_properties_dialog = false;
            self.show_image_info_dialog = false;
        }
        any
    }

    // -------------------------------------------------------- Koordinaten

    pub(crate) fn screen_to_doc(&self, pos: egui::Pos2) -> Point {
        let (x, y) = crate::ops::screen_to_doc_math(
            (pos.x, pos.y),
            (self.canvas_rect.min.x, self.canvas_rect.min.y),
            (self.offset.x, self.offset.y),
            self.zoom,
        );
        Point::new(x, y)
    }

    pub(crate) fn screen_to_doc_float(&self, pos: egui::Pos2) -> (f32, f32) {
        let zoom = self.zoom.max(f32::EPSILON);
        (
            (pos.x - self.canvas_rect.min.x - self.offset.x) / zoom,
            (pos.y - self.canvas_rect.min.y - self.offset.y) / zoom,
        )
    }

    pub(crate) fn doc_to_screen(&self, p: Point) -> egui::Pos2 {
        let (x, y) = crate::ops::doc_to_screen_math(
            (p.x as f32, p.y as f32),
            (self.canvas_rect.min.x, self.canvas_rect.min.y),
            (self.offset.x, self.offset.y),
            self.zoom,
        );
        egui::pos2(x, y)
    }

    pub(crate) fn doc_pos_to_screen(&self, x: f32, y: f32) -> egui::Pos2 {
        let (sx, sy) = crate::ops::doc_to_screen_math(
            (x, y),
            (self.canvas_rect.min.x, self.canvas_rect.min.y),
            (self.offset.x, self.offset.y),
            self.zoom,
        );
        egui::pos2(sx, sy)
    }

    pub(crate) fn screen_rect(&self, rect: vpaint_core::geom::Rect) -> egui::Rect {
        egui::Rect::from_min_max(
            self.doc_to_screen(Point::new(rect.x, rect.y)),
            self.doc_to_screen(Point::new(rect.right(), rect.bottom())),
        )
    }

    // ------------------------------------------------------- Eingabe-Hooks

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.pending.is_some() {
            return;
        }
        let text_focused = ctx
            .memory(|memory| memory.focused())
            .is_some_and(|focused| {
                egui::widgets::text_edit::TextEditState::load(ctx, focused).is_some()
            });
        // An open path owns Backspace and Ctrl+Z so a bad point can be removed
        // without a document undo. Enter still commits, including while the
        // path text box is focused (that focus would otherwise swallow Enter).
        let path_open =
            self.tool == Tool::Path && !self.show_text_dialog && !self.path_points.is_empty();
        let (path_enter, path_backspace, path_undo_key) = ctx.input(|input| {
            let plain = !input.modifiers.ctrl
                && !input.modifiers.command
                && !input.modifiers.alt
                && !input.modifiers.shift;
            (
                input.key_pressed(egui::Key::Enter),
                plain && input.key_pressed(egui::Key::Backspace),
                input.modifiers.command
                    && !input.modifiers.shift
                    && input.key_pressed(egui::Key::Z),
            )
        });
        if path_open && path_enter {
            self.commit_path();
        }
        if path_open && path_undo_key {
            self.undo_last_path_point();
        } else if path_open && path_backspace && !text_focused {
            self.undo_last_path_point();
        }
        if self.tool == Tool::Path
            && !self.show_text_dialog
            && !self.path_points.is_empty()
            && ctx.input(|input| input.key_pressed(egui::Key::Escape))
        {
            self.cancel_canvas_transients();
        }
        if text_focused {
            // Native TextEdit/DragValue keeps its own copy/cut/paste.
            return;
        }
        let shape_editing = matches!(self.drag, Some(DragState::Shape { .. }))
            || self.floating_shape.is_some()
            || (self.tool == Tool::FreeformShape && !self.freeform_points.is_empty());
        if shape_editing {
            let toggle = ctx.input(|input| {
                if !input.modifiers.ctrl && !input.modifiers.command && !input.modifiers.alt {
                    if input.key_pressed(egui::Key::F) {
                        Some(ShapeStyle::Filled)
                    } else if input.key_pressed(egui::Key::O) {
                        Some(ShapeStyle::Outline)
                    } else {
                        None
                    }
                } else {
                    None
                }
            });
            if let Some(style) = toggle {
                self.shape_style = style;
                self.status = format!(
                    "Shape style: {} (live)",
                    crate::app::shape_style_label(style)
                );
                return;
            }
        }
        let shortcut = ctx.input(|i| {
            let cmd = i.modifiers.command;
            let ctrl = i.modifiers.ctrl || cmd;
            let shift = i.modifiers.shift;
            let alt = i.modifiers.alt;
            let key = |k| i.key_pressed(k);
            // egui-winit converts Ctrl+C/X into Event::Copy/Cut instead of
            // Key events, and swallows Ctrl+V entirely when the clipboard
            // contains an image without text (the Key V release still
            // arrives). Detect those real events so image clipboard shortcuts
            // work even when a toolbar button has keyboard focus.
            let clipboard = clipboard_shortcut_flags(&i.events, i.modifiers);
            let tool_key = if ctrl || alt || i.modifiers.command {
                None
            } else {
                TOOL_SHORTCUT_KEYS
                    .into_iter()
                    .find(|candidate| key(*candidate))
                    .and_then(tool_key_char)
            };
            Shortcuts {
                undo: cmd && !shift && key(egui::Key::Z),
                redo: (cmd && shift && key(egui::Key::Z)) || (cmd && key(egui::Key::Y)),
                save: cmd && !shift && key(egui::Key::S),
                save_as: cmd && shift && key(egui::Key::S),
                open: cmd && !shift && key(egui::Key::O),
                new: cmd && !shift && key(egui::Key::N),
                close_tab: ctrl && !shift && key(egui::Key::W),
                next_tab: ctrl && !shift && (key(egui::Key::Tab) || key(egui::Key::PageDown)),
                previous_tab: ctrl && shift && (key(egui::Key::Tab) || key(egui::Key::PageUp)),
                tab_number: if ctrl && !alt && !shift {
                    [
                        (egui::Key::Num1, 1),
                        (egui::Key::Num2, 2),
                        (egui::Key::Num3, 3),
                        (egui::Key::Num4, 4),
                        (egui::Key::Num5, 5),
                        (egui::Key::Num6, 6),
                        (egui::Key::Num7, 7),
                        (egui::Key::Num8, 8),
                        (egui::Key::Num9, 9),
                    ]
                    .into_iter()
                    .find(|(candidate, _)| key(*candidate))
                    .map(|(_, number)| number)
                } else {
                    None
                },
                save_all: ctrl && alt && key(egui::Key::S),
                quit: ctrl && !shift && key(egui::Key::Q),
                delete: !cmd && !ctrl && !alt && !shift && key(egui::Key::Delete),
                delete_layer: cmd && shift && key(egui::Key::Delete),
                fill_selection_primary: !cmd && !ctrl && !alt && key(egui::Key::Backspace),
                escape: key(egui::Key::Escape),
                select_all: cmd && !shift && key(egui::Key::A),
                deselect: cmd && !shift && key(egui::Key::D),
                invert_selection: cmd && !shift && key(egui::Key::I),
                copy_merged: (cmd && shift && key(egui::Key::C)) || clipboard.copy_merged,
                actual_size: cmd && key(egui::Key::Num0),
                zoom_in: cmd && key(egui::Key::Plus),
                zoom_out: cmd && key(egui::Key::Minus),
                copy: (cmd && !shift && key(egui::Key::C)) || clipboard.copy,
                cut: (cmd && !shift && key(egui::Key::X)) || clipboard.cut,
                // Text paste also goes through V-release; no extra
                // key-press path, or a single Ctrl+V would fire twice.
                paste: clipboard.paste,
                paste_new_layer: clipboard.paste_new_layer,
                paste_new_image: clipboard.paste_new_image,
                resize_image: cmd && !shift && key(egui::Key::R),
                canvas_size: cmd && shift && key(egui::Key::R),
                crop: (cmd && shift && key(egui::Key::X)) || clipboard.crop,
                rotate_cw: ctrl && !shift && key(egui::Key::H),
                rotate_ccw: ctrl && !shift && key(egui::Key::G),
                flatten: cmd && shift && key(egui::Key::F),
                new_layer: cmd && shift && key(egui::Key::N),
                duplicate_layer: cmd && shift && key(egui::Key::D),
                merge_down: cmd && !shift && key(egui::Key::M),
                layer_up: alt && !ctrl && !shift && key(egui::Key::PageUp),
                layer_down: alt && !ctrl && !shift && key(egui::Key::PageDown),
                layer_top: alt && ctrl && shift && key(egui::Key::PageUp),
                layer_bottom: alt && ctrl && shift && key(egui::Key::PageDown),
                layer_properties: key(egui::Key::F4),
                settings_dialog: alt && key(egui::Key::X),
                repeat_effect: cmd && key(egui::Key::F),
                print_dialog: ctrl && !shift && key(egui::Key::P),
                levels_dialog: ctrl && !shift && key(egui::Key::L),
                brightness_contrast_dialog: ctrl && shift && key(egui::Key::T),
                hue_saturation_dialog: ctrl && shift && key(egui::Key::U),
                auto_level: ctrl && shift && key(egui::Key::L),
                black_and_white_dialog: ctrl && shift && key(egui::Key::G),
                curves_dialog: ctrl && shift && key(egui::Key::M),
                posterize_dialog: ctrl && shift && key(egui::Key::P),
                sepia: ctrl && shift && key(egui::Key::E),
                invert_colors: ctrl && shift && key(egui::Key::I),
                invert_alpha: ctrl && alt && key(egui::Key::I),
                zoom_window: ctrl && !shift && key(egui::Key::B),
                zoom_to_selection: ctrl && shift && key(egui::Key::B),
                toggle_layer_visible: ctrl && key(egui::Key::Comma),
                swap_colors: !cmd && !ctrl && !alt && key(egui::Key::X),
                brush_smaller: !cmd && !ctrl && !alt && key(egui::Key::OpenBracket),
                brush_larger: !cmd && !ctrl && !alt && key(egui::Key::CloseBracket),
                tools_panel_toggle: !cmd && !ctrl && !alt && key(egui::Key::F5),
                history_panel_toggle: !cmd && !ctrl && !alt && key(egui::Key::F6),
                layers_panel_toggle: !cmd && !ctrl && !alt && key(egui::Key::F7),
                colors_panel_toggle: !cmd && !ctrl && !alt && key(egui::Key::F8),
                settings_panel_toggle: !cmd && !ctrl && !alt && key(egui::Key::F9),
                tools_panel_show: ctrl && shift && key(egui::Key::F5),
                history_panel_show: ctrl && shift && key(egui::Key::F6),
                layers_panel_show: ctrl && shift && key(egui::Key::F7),
                colors_panel_show: ctrl && shift && key(egui::Key::F8),
                settings_panel_show: ctrl && shift && key(egui::Key::F9),
                tool_key,
                tool_shift: shift,
            }
        });

        if shortcut.select_all {
            self.select_all_selection();
        }
        if shortcut.invert_selection {
            self.invert_selection();
        }
        if shortcut.copy_merged {
            self.copy_merged_to_clipboard();
        }
        if shortcut.escape {
            // Shortcuts run before the text dialog, so Escape would otherwise
            // only hide the dialog and leave the floating text in place.
            // Cancel matches the dialog Cancel button: one step, original restored.
            let cancel_floating_text = self.show_text_dialog && self.paste_transform.is_some();
            let closed_dialog = self.close_transient_dialogs();
            if cancel_floating_text {
                self.cancel_paste_transform();
            } else if !closed_dialog {
                match () {
                    _ if self.dialog.is_some() => self.dialog = None,
                    _ if self.pending.is_some() => self.pending = None,
                    _ if self.paste_transform.is_some() => self.cancel_paste_transform(),
                    _ if self.cancel_magic_wand_live() => {}
                    _ if self.cancel_canvas_transients() => {}
                    _ if self.doc.selection().is_some() => self.deselect(),
                    _ => {}
                }
            }
        }
        if self.tool == Tool::FreeformShape
            && !self.freeform_points.is_empty()
            && ctx.input(|i| i.key_pressed(egui::Key::Enter))
        {
            self.close_freeform_shape();
        }
        if shortcut.close_tab {
            self.close_session(self.active_session);
        }
        if shortcut.next_tab {
            self.select_next_tab();
        }
        if shortcut.previous_tab {
            self.select_previous_tab();
        }
        if let Some(number) = shortcut.tab_number {
            self.select_tab_number(number);
        }
        if shortcut.save_all {
            self.save_all();
        }
        if shortcut.quit {
            self.request_quit(ctx);
        }
        if shortcut.new {
            self.request_new();
        }
        if shortcut.open {
            self.open_dialog(FileDialog::Open);
        }
        // Ctrl+Z while a path is open removes the last point (handled above)
        // and must not also undo the document.
        if shortcut.undo && !path_open {
            self.undo();
        }
        if shortcut.redo {
            self.redo();
        }
        if shortcut.save {
            self.save_current();
        }
        if shortcut.save_as {
            self.save_as_dialog();
        }
        if shortcut.delete {
            self.delete_selection();
        }
        if shortcut.fill_selection_primary && !(path_open && path_backspace) {
            self.fill_selection_with_primary();
        }
        if shortcut.delete_layer {
            self.delete_active_layer();
        }
        if shortcut.zoom_to_selection {
            self.zoom_to_selection();
        }
        if shortcut.invert_alpha {
            self.note_recent_effect(crate::effect_menu::EffectMenuId::InvertAlpha);
            self.request_direct_effect(EffectSpec::InvertAlpha);
        }
        if shortcut.curves_dialog {
            self.note_recent_effect(crate::effect_menu::EffectMenuId::Curves);
            self.open_curves_dialog();
        }
        if shortcut.copy {
            self.copy_active_layer_to_clipboard();
        }
        if shortcut.cut {
            self.cut_active_layer_to_clipboard();
        }
        if shortcut.paste_new_layer {
            self.paste_layer_from_clipboard_new_layer();
        }
        if shortcut.paste_new_image {
            self.paste_clipboard_as_new_image();
        }
        if shortcut.paste {
            self.paste_layer_from_clipboard();
        }
        if shortcut.actual_size {
            self.set_zoom(1.0);
        }
        if shortcut.zoom_in {
            self.zoom_by(1.25);
        }
        if shortcut.zoom_out {
            self.zoom_by(0.8);
        }
        if shortcut.deselect {
            self.deselect();
        }
        if shortcut.delete {
            self.delete_selection();
        }
        if shortcut.crop {
            self.crop_to_selection();
        }
        if shortcut.resize_image {
            self.open_resize_dialog();
        }
        if shortcut.canvas_size {
            self.open_canvas_size_dialog();
        }
        if shortcut.rotate_cw {
            self.rotate_quarter(true);
        }
        if shortcut.rotate_ccw {
            self.rotate_quarter(false);
        }
        if shortcut.flatten {
            self.flatten_document();
        }
        if shortcut.new_layer {
            self.add_layer();
        }
        if shortcut.duplicate_layer {
            self.duplicate_active_layer();
        }
        if shortcut.merge_down {
            self.merge_down_active();
        }
        if shortcut.layer_up {
            self.move_active_layer(1);
        }
        if shortcut.layer_down {
            self.move_active_layer(-1);
        }
        if shortcut.layer_top {
            self.move_active_layer_edge(true);
        }
        if shortcut.layer_bottom {
            self.move_active_layer_edge(false);
        }
        if shortcut.layer_properties {
            self.open_layer_properties_dialog();
        }
        if shortcut.settings_dialog {
            self.show_settings_dialog = true;
        }
        if shortcut.zoom_window {
            self.zoom_to_window();
        }
        if shortcut.toggle_layer_visible {
            self.toggle_active_layer_visibility();
        }
        if shortcut.posterize_dialog {
            self.note_recent_effect(crate::effect_menu::EffectMenuId::Posterize);
            self.open_posterize_dialog();
        }
        if shortcut.sepia {
            self.note_recent_effect(crate::effect_menu::EffectMenuId::Sepia);
            self.apply_effect_to_active_layer(EffectSpec::Sepia);
        }
        if shortcut.invert_colors {
            self.note_recent_effect(crate::effect_menu::EffectMenuId::Invert);
            self.apply_effect_to_active_layer(EffectSpec::Invert);
        }
        if shortcut.repeat_effect {
            self.repeat_last_effect();
        }
        if shortcut.print_dialog {
            self.open_print_dialog();
        }
        if shortcut.levels_dialog {
            self.note_recent_effect(crate::effect_menu::EffectMenuId::Levels);
            self.open_levels_dialog();
        }
        if shortcut.brightness_contrast_dialog {
            self.note_recent_effect(crate::effect_menu::EffectMenuId::BrightnessContrast);
            self.open_brightness_contrast_dialog();
        }
        if shortcut.hue_saturation_dialog {
            self.note_recent_effect(crate::effect_menu::EffectMenuId::HueSaturation);
            self.open_hue_saturation_dialog();
        }
        if shortcut.auto_level {
            self.note_recent_effect(crate::effect_menu::EffectMenuId::AutoLevel);
            self.apply_effect_to_active_layer(EffectSpec::AutoLevel);
        }
        if shortcut.black_and_white_dialog {
            self.note_recent_effect(crate::effect_menu::EffectMenuId::BlackAndWhite);
            self.open_black_and_white_dialog();
        }
        if shortcut.swap_colors {
            self.swap_colors();
        }
        if shortcut.brush_smaller {
            self.adjust_brush_radius(0.8);
        }
        if shortcut.brush_larger {
            self.adjust_brush_radius(1.25);
        }
        if shortcut.tools_panel_toggle {
            self.toggle_panel(PanelKind::Tools);
        }
        if shortcut.history_panel_toggle {
            self.toggle_panel(PanelKind::History);
        }
        if shortcut.layers_panel_toggle {
            self.toggle_panel(PanelKind::Layers);
        }
        if shortcut.colors_panel_toggle {
            self.toggle_panel(PanelKind::Colors);
        }
        if shortcut.tools_panel_show {
            self.show_panel(PanelKind::Tools);
        }
        if shortcut.history_panel_show {
            self.show_panel(PanelKind::History);
        }
        if shortcut.layers_panel_show {
            self.show_panel(PanelKind::Layers);
        }
        if shortcut.colors_panel_show {
            self.show_panel(PanelKind::Colors);
        }
        if shortcut.settings_panel_toggle {
            self.toggle_side_panel();
        }
        if shortcut.settings_panel_show {
            self.set_side_panel_visible(true);
        }
        if let Some(key) = shortcut.tool_key {
            self.select_tool_shortcut(key, shortcut.tool_shift);
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        let import_as_layer = ctx.input(|i| i.modifiers.ctrl || i.modifiers.command);
        for (index, file) in dropped.into_iter().enumerate() {
            let path = file
                .path
                .or_else(|| crate::clipboard::local_path_from_text(&file.name));
            if let Some(path) = path {
                if import_as_layer {
                    self.import_layer_from_path(&path);
                } else if index == 0 {
                    self.request_open_in_active_tab(path);
                } else {
                    // Further files as tabs; a dirty dialog for the
                    // first file stays unchanged.
                    self.load_path(path);
                }
                continue;
            }
            if let Some(bytes) = file.bytes {
                match crate::clipboard::ClipboardImage::from_encoded(&bytes) {
                    Some(image) if import_as_layer => {
                        self.import_clipboard_image_as_layer(&image);
                    }
                    Some(image) => {
                        if let Some(document) = crate::clipboard::document_from_image(&image) {
                            self.open_document_in_tab(
                                document,
                                None,
                                format!("Image \"{}\" opened from drag & drop", file.name),
                            );
                        }
                    }
                    None => {
                        self.status = format!(
                            "Drag & drop: \"{}\" contains no supported image data.",
                            file.name
                        );
                    }
                }
            } else {
                self.status = format!(
                    "Drag & drop of \"{}\": neither a local path/file:// URI nor image data.",
                    file.name
                );
            }
        }
    }

    /// Intercept window close (WM button) when there are unsaved changes.
    fn handle_close_request(&mut self, ctx: &egui::Context) {
        if self.allow_close {
            return;
        }
        if ctx.input(|i| i.viewport().close_requested())
            && self.any_dirty_session()
            && self.pending.is_none()
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.pending = Some(PendingAction::Quit);
        }
    }

    // ------------------------------------------------------------- Tabs

    pub(crate) fn accent_color(&self) -> egui::Color32 {
        egui::Color32::from_rgb(
            self.theme_accent[0],
            self.theme_accent[1],
            self.theme_accent[2],
        )
    }

    /// Sets the egui theme before building the UI.
    pub(crate) fn apply_theme(&self, ctx: &egui::Context) {
        let stamp = (
            self.theme,
            self.theme_accent,
            self.ui_font,
            crate::theme::path_fingerprint(self.custom_font.as_deref()),
        );
        let id = egui::Id::new("vpaint_applied_theme");
        let unchanged = ctx.data(|data| {
            data.get_temp::<(
                crate::settings::Theme,
                [u8; 3],
                crate::settings::UiFont,
                u64,
            )>(id)
        }) == Some(stamp);
        if !unchanged {
            let mut visuals = match self.theme {
                crate::settings::Theme::Sakura => egui::Visuals::light(),
                crate::settings::Theme::Dark => egui::Visuals::dark(),
                crate::settings::Theme::Light => egui::Visuals::light(),
            };
            crate::theme::apply(&mut visuals, self.theme, self.accent_color());
            ctx.set_visuals(visuals);
            ctx.data_mut(|data| data.insert_temp(id, stamp));
        }
        crate::theme::install_ui_font(ctx, self.ui_font, self.custom_font.as_deref());
        crate::theme::install_ui_font_size(ctx, self.ui_font_size);
    }

    /// Root directory in portable mode (None = XDG default).
    pub(crate) fn portable_root(&self) -> Option<&std::path::Path> {
        self.portable.as_ref().map(|paths| paths.root.as_path())
    }

    /// Plugin directory depending on the mode (portable or XDG).
    pub(crate) fn plugin_dir(&self) -> PathBuf {
        crate::plugins::PluginHost::default_dir_in(self.portable_root())
    }

    /// Fresh history with count and memory limits.
    pub(crate) fn fresh_history(&self) -> History {
        let mut history = History::new(self.undo_limit.max(1));
        history.set_memory_limit(undo_memory_limit_bytes(self.undo_memory_mb));
        history
    }

    /// Copy of the active working fields as a session.
    pub(crate) fn snapshot_active_session(&self) -> DocumentSession {
        DocumentSession {
            doc: self.doc.clone(),
            history: self.history.clone(),
            path: self.path.clone(),
            dirty: self.dirty,
            zoom: self.zoom,
            offset: self.offset,
            fit_pending: self.fit_pending,
            name: self.doc.name.clone(),
            paste_transform: self.paste_transform.clone(),
            paste_move_pending: self.paste_move_pending,
            floating_shape: self.floating_shape.clone(),
        }
    }

    /// Writes the active fields back into the session vector.
    pub(crate) fn stash_active_session(&mut self) {
        let mut session = self.snapshot_active_session();
        // On reactivation the tab should be fitted again.
        session.fit_pending = true;
        if let Some(slot) = self.sessions.get_mut(self.active_session) {
            *slot = session;
        } else {
            self.sessions.push(session);
            self.active_session = self.sessions.len().saturating_sub(1);
        }
    }

    /// Takes the active session from the vector into the working fields.
    pub(crate) fn load_active_session(&mut self) {
        let undo_limit = self.undo_limit.max(1);
        let Some(session) = self.sessions.get_mut(self.active_session) else {
            return;
        };
        self.doc = std::mem::replace(&mut session.doc, Document::new(1, 1));
        self.history = std::mem::replace(&mut session.history, History::new(undo_limit));
        self.path = session.path.clone();
        self.dirty = session.dirty;
        self.zoom = session.zoom;
        self.offset = session.offset;
        self.fit_pending = session.fit_pending;
        session.fit_pending = false;
        if !session.name.is_empty() {
            self.doc.name = session.name.clone();
        }
        let paste_transform = session.paste_transform.take();
        let paste_move_pending = session.paste_move_pending;
        let floating_shape = session.floating_shape.take();
        session.paste_move_pending = false;
        self.gpu_dirty = true;
        self.clear_partial_upload();
        self.gpu.invalidate_document_cache();
        self.cancel_canvas_transients();
        // Restore the tab's own uncommitted paste. Dropping it here used to
        // leave the selection marked while the baked preview had already
        // replaced the original layer.
        self.paste_transform = paste_transform;
        self.paste_move_pending = paste_move_pending;
        self.floating_shape = floating_shape;
        self.paste_drag = None;
        if self.paste_transform.is_some() {
            self.tool = Tool::Move;
        }
        self.magic_wand_live = None;
        self.selection_preview = None;
        self.error = None;
        self.status = format!("Tab {}: {}", self.active_session + 1, self.doc.name);
    }

    /// Switches to tab `index` (stashes the active session first).
    pub(crate) fn switch_session(&mut self, index: usize) {
        if index == self.active_session || index >= self.sessions.len() {
            return;
        }
        // Leave the floating paste on this tab. Committing here baked the
        // preview into the layer and, on return, the still-marked selection
        // sat on a document whose original pixels were already gone.
        self.cancel_canvas_transients();
        self.discard_live_effect_preview();
        self.close_transient_dialogs();
        self.stash_active_session();
        self.active_session = index;
        self.load_active_session();
    }

    /// Ctrl+Tab/Ctrl+PgDn: next tab (wrap-around).
    pub(crate) fn select_next_tab(&mut self) {
        let count = self.sessions.len();
        if count > 1 {
            self.switch_session((self.active_session + 1) % count);
        }
    }

    /// Ctrl+Shift+Tab/Ctrl+Shift+PgUp: vorheriger Tab (Wrap-around).
    pub(crate) fn select_previous_tab(&mut self) {
        let count = self.sessions.len();
        if count > 1 {
            self.switch_session((self.active_session + count - 1) % count);
        }
    }

    /// Ctrl+1..8 selects the tab (1-based); Ctrl+9 selects the last tab.
    pub(crate) fn select_tab_number(&mut self, number: usize) {
        let count = self.sessions.len();
        if count == 0 || number == 0 {
            return;
        }
        let index = if number >= 9 {
            count - 1
        } else {
            (number - 1).min(count - 1)
        };
        if index != self.active_session {
            self.switch_session(index);
        }
    }

    /// `true` when the active session is an unused empty document.
    pub(crate) fn active_session_is_unused_empty(&self) -> bool {
        self.path.is_none()
            && !self.dirty
            && !self.history.can_undo()
            && !self.history.can_redo()
            && self.doc.total_layer_count() <= 1
    }

    /// Opens `doc` as a new tab; an unused empty active session is replaced.
    pub(crate) fn open_document_in_tab(
        &mut self,
        mut doc: Document,
        path: Option<PathBuf>,
        status: String,
    ) {
        self.cancel_canvas_transients();
        self.discard_live_effect_preview();
        self.close_transient_dialogs();
        let name = path
            .as_ref()
            .and_then(|path| path.file_stem())
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| doc.name.clone());
        doc.name = name.clone();
        let history = self.fresh_history();
        let session = DocumentSession {
            doc,
            history,
            path,
            dirty: false,
            zoom: self.zoom,
            offset: self.offset,
            fit_pending: true,
            name,
            paste_transform: None,
            paste_move_pending: false,
            floating_shape: None,
        };
        if self.active_session_is_unused_empty() {
            self.sessions[self.active_session] = session;
        } else {
            self.stash_active_session();
            self.sessions.push(session);
            self.active_session = self.sessions.len() - 1;
        }
        self.load_active_session();
        self.status = status;
        self.error = None;
    }

    /// New empty tab (`+`).
    ///
    /// If an image is on the internal copy cache or the system clipboard, the
    /// new document uses that image's pixel size and stays empty (white). The
    /// clipboard pixels are not pasted; Ctrl+Alt+V still opens them as a
    /// document. Without an image, the tab is the usual 1280×800.
    pub(crate) fn new_empty_tab(&mut self) {
        let (width, height, status) = match self.clipboard_image_size() {
            Some((width, height)) => (
                width,
                height,
                format!("New tab {width}×{height} (clipboard size)"),
            ),
            None => (1280, 800, "New tab".to_owned()),
        };
        let mut doc = Document::new(width, height);
        doc.name = "Unnamed".to_owned();
        self.open_document_in_tab(doc, None, status);
    }

    /// Pixel size of the newest clipboard image, if one is available.
    ///
    /// Prefers the in-app copy (it keeps the original mask), then a test/system
    /// clipboard image. Invalid or oversized images are ignored.
    pub(crate) fn clipboard_image_size(&mut self) -> Option<(u32, u32)> {
        let max = vpaint_io::MAX_IMAGE_DIMENSION as usize;
        let size = self
            .copied_from
            .as_ref()
            .map(|copied| (copied.image.width, copied.image.height))
            .or_else(|| {
                self.clipboard_image_override
                    .as_ref()
                    .map(|image| (image.width, image.height))
            })
            .or_else(|| {
                self.read_clipboard_image()
                    .ok()
                    .map(|image| (image.width, image.height))
            });
        size.and_then(|(width, height)| {
            if width == 0 || height == 0 || width > max || height > max {
                None
            } else {
                Some((width as u32, height as u32))
            }
        })
    }

    /// Removes a session without asking.
    pub(crate) fn remove_session(&mut self, index: usize) {
        if index >= self.sessions.len() {
            return;
        }
        self.discard_live_effect_preview();
        self.close_transient_dialogs();
        if index == self.active_session {
            // Closing discards the tab. Cancel rather than commit so an
            // uncommitted paste cannot bake over the layer if this document
            // is still the one about to be shown (last-tab replacement).
            self.cancel_paste_transform();
            self.cancel_canvas_transients();
            self.sessions.remove(index);
            if self.sessions.is_empty() {
                let mut doc = Document::new(1280, 800);
                doc.name = "Unnamed".to_owned();
                self.sessions.push(DocumentSession {
                    doc,
                    history: self.fresh_history(),
                    path: None,
                    dirty: false,
                    zoom: 1.0,
                    offset: egui::Vec2::ZERO,
                    fit_pending: true,
                    name: "Unnamed".to_owned(),
                    paste_transform: None,
                    paste_move_pending: false,
                    floating_shape: None,
                });
                self.active_session = 0;
            } else {
                self.active_session = index.min(self.sessions.len() - 1);
            }
            self.load_active_session();
        } else {
            self.sessions.remove(index);
            if index < self.active_session {
                self.active_session -= 1;
            }
        }
        self.status = "Tab closed".to_owned();
    }

    /// Closes tab `index`; with unsaved changes, via a confirmation dialog.
    pub(crate) fn close_session(&mut self, index: usize) {
        if index >= self.sessions.len() {
            return;
        }
        let dirty = if index == self.active_session {
            self.dirty
        } else {
            self.sessions[index].dirty
        };
        if dirty {
            self.pending = Some(PendingAction::CloseTab(index));
            return;
        }
        self.remove_session(index);
    }

    /// `true` when the active session or another one is unsaved.
    pub(crate) fn any_dirty_session(&self) -> bool {
        self.dirty || self.sessions.iter().any(|session| session.dirty)
    }

    /// Updates the metadata of the active session (after saving).
    pub(crate) fn sync_active_session_metadata(&mut self) {
        if self.sessions.get(self.active_session).is_some() {
            let session = self.snapshot_active_session();
            self.sessions[self.active_session] = session;
        }
    }

    /// Processes path batches from further instances (opens them in new tabs).
    fn drain_instance_messages(&mut self) {
        let Some(receiver) = self.instance_rx.take() else {
            return;
        };
        let mut paths = Vec::new();
        while let Ok(batch) = receiver.try_recv() {
            paths.extend(batch);
        }
        self.instance_rx = Some(receiver);
        for path in paths {
            self.load_path(path);
        }
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let name = self
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.doc.name.clone());
        let title = format!(
            "{}{} — Vulkan Paint",
            if self.dirty { "* " } else { "" },
            name
        );
        if title != self.window_title {
            self.window_title = title.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
    }
}

/// Paint.NET hotkeys whose features do not exist (yet) — deliberately
/// documented instead of silently ignored:
///
/// * Tabs, print, acquire/scanner import.
/// * F5–F8 (panel toggles: there are no dockable panels).
/// * Alt menu access (Alt+underlined letters of the menus).
pub(crate) const UNSUPPORTED_HOTKEY_FEATURES: &[&str] =
    &["Tabs", "Acquire/Scanner", "Alt menu access"];

/// Paint.NET menu shortcut table (v1.51, corrected mapping).
pub(crate) const PAINTNET_MENU_SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl+N", "New document"),
    ("Ctrl+O", "Open"),
    ("Ctrl+S", "Save"),
    ("Ctrl+Shift+S", "Save as"),
    ("Ctrl+W", "Close tab"),
    ("Ctrl+Tab / Ctrl+PgDn", "Next tab"),
    ("Ctrl+Shift+Tab / Ctrl+Shift+PgUp", "Previous tab"),
    ("Ctrl+1..8", "Tab 1–8"),
    ("Ctrl+9", "Last tab"),
    ("Ctrl+Alt+S", "Save all tabs"),
    ("Ctrl+Q", "Beenden"),
    ("Ctrl+Z", "Undo"),
    ("Ctrl+Y", "Redo"),
    ("Ctrl+X", "Cut"),
    ("Ctrl+C", "Copy"),
    ("Ctrl+V", "Paste"),
    ("Ctrl+Shift+V", "Paste into new layer (centered)"),
    ("Ctrl+Alt+V", "Paste into new image"),
    ("Ctrl+Shift+C", "Copy (merged)"),
    ("Delete", "Delete selection"),
    ("Backspace", "Fill selection with primary color"),
    ("Ctrl+A", "Select all"),
    ("Ctrl+D", "Deselect"),
    ("Ctrl+I", "Invert selection"),
    ("Ctrl+Shift+X", "Crop to selection"),
    ("Ctrl+R", "Scale image"),
    ("Ctrl+Shift+R", "Canvas Size"),
    ("Ctrl+H", "Image 90° clockwise"),
    ("Ctrl+G", "Image 90° counterclockwise"),
    ("Ctrl+Shift+F", "Flatten to background"),
    ("Ctrl+Shift+N", "New layer"),
    ("Ctrl+Shift+D", "Duplicate layer"),
    ("Ctrl+M", "Merge down"),
    ("Ctrl+Shift+Delete", "Delete layer"),
    ("Alt+PgUp", "Layer up"),
    ("Alt+PgDn", "Layer down"),
    ("Ctrl+Alt+Shift+PgUp", "Layer to top"),
    ("Ctrl+Alt+Shift+PgDn", "Layer to bottom"),
    ("F4", "Layer Properties"),
    ("Alt+X", "Settings"),
    ("Ctrl+,", "Toggle active layer visibility"),
    ("F5", "Toggle toolbar"),
    ("F6", "Toggle history panel"),
    ("F7", "Toggle layers panel"),
    ("F8", "Toggle colors panel"),
    ("F9", "Toggle settings panel"),
    ("Ctrl+Shift+F5", "Show toolbar"),
    ("Ctrl+Shift+F6", "Show history panel"),
    ("Ctrl+Shift+F7", "Show Layers"),
    ("Ctrl+Shift+F8", "Show colors panel"),
    ("Ctrl+Shift+F9", "Show settings panel"),
    ("Ctrl+F", "Repeat last effect"),
    ("Ctrl+L", "Levels"),
    ("Ctrl+Shift+L", "Auto-Level"),
    ("Ctrl+Shift+G", "Black and white"),
    ("Ctrl+Shift+T", "Brightness/Contrast"),
    ("Ctrl+Shift+U", "Hue/Saturation"),
    ("Ctrl+Shift+M", "Curves"),
    ("Ctrl+Shift+P", "Posterize"),
    ("Ctrl+P", "Print"),
    ("Ctrl+Shift+E", "Sepia"),
    ("Ctrl+Shift+I", "Invert colors"),
    ("Ctrl+Alt+I", "Invert alpha"),
    ("Ctrl+B", "Zoom to window"),
    ("Ctrl+Shift+B", "Zoom to selection"),
    ("Ctrl+0", "Zoom 100 %"),
    ("Ctrl++", "Zoom in"),
    ("Ctrl+-", "Zoom out"),
    ("X", "Swap primary/secondary color"),
    ("[", "Brush smaller"),
    ("]", "Brush bigger"),
];

#[derive(Default, Debug, PartialEq, Eq)]
struct ClipboardShortcutFlags {
    copy: bool,
    copy_merged: bool,
    cut: bool,
    crop: bool,
    paste: bool,
    paste_new_layer: bool,
    paste_new_image: bool,
}

/// Translate egui's clipboard events (and the Key V release that egui-winit
/// still emits for image clipboards) into Paint.NET-style clipboard shortcuts.
fn clipboard_shortcut_flags(
    events: &[egui::Event],
    modifiers: egui::Modifiers,
) -> ClipboardShortcutFlags {
    let copy_event = events
        .iter()
        .any(|event| matches!(event, egui::Event::Copy));
    let cut_event = events.iter().any(|event| matches!(event, egui::Event::Cut));
    let paste_released = events.iter().any(|event| {
        matches!(
            event,
            egui::Event::Key {
                key: egui::Key::V,
                pressed: false,
                ..
            }
        )
    });
    let cmd = modifiers.command;
    let ctrl = modifiers.ctrl || cmd;
    let shift = modifiers.shift;
    let alt = modifiers.alt;
    ClipboardShortcutFlags {
        copy: ctrl && copy_event && !shift,
        copy_merged: ctrl && copy_event && shift,
        cut: ctrl && cut_event && !shift,
        crop: ctrl && cut_event && shift,
        paste: ctrl && !shift && !alt && paste_released,
        paste_new_layer: ctrl && shift && !alt && paste_released,
        paste_new_image: ctrl && alt && !shift && paste_released,
    }
}

#[derive(Default)]
struct Shortcuts {
    undo: bool,
    redo: bool,
    save: bool,
    save_as: bool,
    open: bool,
    new: bool,
    quit: bool,
    close_tab: bool,
    next_tab: bool,
    previous_tab: bool,
    tab_number: Option<usize>,
    save_all: bool,
    delete: bool,
    delete_layer: bool,
    fill_selection_primary: bool,
    escape: bool,
    select_all: bool,
    deselect: bool,
    invert_selection: bool,
    copy_merged: bool,
    actual_size: bool,
    zoom_in: bool,
    zoom_out: bool,
    copy: bool,
    cut: bool,
    paste: bool,
    paste_new_layer: bool,
    paste_new_image: bool,
    resize_image: bool,
    canvas_size: bool,
    crop: bool,
    rotate_cw: bool,
    rotate_ccw: bool,
    flatten: bool,
    new_layer: bool,
    duplicate_layer: bool,
    merge_down: bool,
    layer_up: bool,
    layer_down: bool,
    layer_top: bool,
    layer_bottom: bool,
    layer_properties: bool,
    settings_dialog: bool,
    repeat_effect: bool,
    print_dialog: bool,
    levels_dialog: bool,
    brightness_contrast_dialog: bool,
    hue_saturation_dialog: bool,
    auto_level: bool,
    black_and_white_dialog: bool,
    curves_dialog: bool,
    posterize_dialog: bool,
    sepia: bool,
    invert_colors: bool,
    invert_alpha: bool,
    zoom_window: bool,
    zoom_to_selection: bool,
    toggle_layer_visible: bool,
    swap_colors: bool,
    brush_smaller: bool,
    brush_larger: bool,
    tools_panel_toggle: bool,
    history_panel_toggle: bool,
    layers_panel_toggle: bool,
    colors_panel_toggle: bool,
    settings_panel_toggle: bool,
    tools_panel_show: bool,
    history_panel_show: bool,
    layers_panel_show: bool,
    colors_panel_show: bool,
    settings_panel_show: bool,
    tool_key: Option<char>,
    tool_shift: bool,
}

impl EditorApp {
    /// Borderless windows lose the compositor's resize borders. Provide
    /// invisible edge/corner hit areas using ViewportCommand::BeginResize.
    pub(crate) fn window_resize_handles(&self, ctx: &egui::Context) {
        let screen = ctx.screen_rect();
        let edge = 5.0_f32;
        let corner = 12.0_f32;
        let id_base = egui::Id::new("vpaint_window_resize");
        egui::Area::new(egui::Id::new("vpaint_window_resize_area"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let mut add = |rect: egui::Rect,
                               id: egui::Id,
                               direction: egui::viewport::ResizeDirection,
                               cursor: egui::CursorIcon| {
                    let response = ui.interact(rect, id, egui::Sense::click_and_drag());
                    if response.drag_started() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(direction));
                    }
                    if response.hovered() {
                        ctx.set_cursor_icon(cursor);
                    }
                };
                let (l, r, t0, b) = (screen.left(), screen.right(), screen.top(), screen.bottom());
                // Corners first so they win over the thin edge strips.
                add(
                    egui::Rect::from_min_max(
                        egui::pos2(l, t0),
                        egui::pos2(l + corner, t0 + corner),
                    ),
                    id_base.with("nw"),
                    egui::viewport::ResizeDirection::NorthWest,
                    egui::CursorIcon::ResizeNwSe,
                );
                add(
                    egui::Rect::from_min_max(
                        egui::pos2(r - corner, t0),
                        egui::pos2(r, t0 + corner),
                    ),
                    id_base.with("ne"),
                    egui::viewport::ResizeDirection::NorthEast,
                    egui::CursorIcon::ResizeNeSw,
                );
                add(
                    egui::Rect::from_min_max(egui::pos2(l, b - corner), egui::pos2(l + corner, b)),
                    id_base.with("sw"),
                    egui::viewport::ResizeDirection::SouthWest,
                    egui::CursorIcon::ResizeNeSw,
                );
                add(
                    egui::Rect::from_min_max(egui::pos2(r - corner, b - corner), egui::pos2(r, b)),
                    id_base.with("se"),
                    egui::viewport::ResizeDirection::SouthEast,
                    egui::CursorIcon::ResizeNwSe,
                );
                add(
                    egui::Rect::from_min_max(
                        egui::pos2(l, t0 + corner),
                        egui::pos2(l + edge, b - corner),
                    ),
                    id_base.with("w"),
                    egui::viewport::ResizeDirection::West,
                    egui::CursorIcon::ResizeHorizontal,
                );
                add(
                    egui::Rect::from_min_max(
                        egui::pos2(r - edge, t0 + corner),
                        egui::pos2(r, b - corner),
                    ),
                    id_base.with("e"),
                    egui::viewport::ResizeDirection::East,
                    egui::CursorIcon::ResizeHorizontal,
                );
                add(
                    egui::Rect::from_min_max(
                        egui::pos2(l + corner, t0),
                        egui::pos2(r - corner, t0 + edge),
                    ),
                    id_base.with("n"),
                    egui::viewport::ResizeDirection::North,
                    egui::CursorIcon::ResizeVertical,
                );
                add(
                    egui::Rect::from_min_max(
                        egui::pos2(l + corner, b - edge),
                        egui::pos2(r - corner, b),
                    ),
                    id_base.with("s"),
                    egui::viewport::ResizeDirection::South,
                    egui::CursorIcon::ResizeVertical,
                );
            });
    }
}

impl eframe::App for EditorApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_update_check();
        self.poll_update_install();
        self.poll_ai_colorize();
        self.tick_animation();
        self.apply_theme(ctx);
        self.drain_instance_messages();
        self.handle_shortcuts(ctx);
        self.refresh_floating_shape();
        self.handle_close_request(ctx);
        self.handle_dropped_files(ctx);

        // Update the GPU texture before drawing; mutations from the
        // previous frame are now visible.
        let dirty = std::mem::take(&mut self.gpu_dirty);
        let partial = self
            .take_partial_upload()
            .map(|(layer_id, rect)| vpaint_gpu::PartialUpload { layer_id, rect });
        let display = if dirty && (self.softproof || self.onion_skin) {
            let display = self.enhanced_display_source();
            display
        } else {
            None
        };
        self.texture_id = self.gpu.texture(
            ctx,
            dirty,
            &self.doc,
            partial,
            display.as_ref(),
            self.vector_zoom,
        );
        if dirty {
            self.refresh_layer_thumbnails(ctx);
        }

        self.tab_bar(ctx);
        self.menu_bar(ctx);
        self.toolbar(ctx);
        self.side_panel(ctx);
        self.timeline(ctx);
        self.status_bar(ctx);
        self.tick_visualizer(ctx);
        self.visualizer_strip(ctx);
        self.canvas(ctx);
        self.side_ruler_extension(ctx);
        self.floating_panels(ctx);
        self.show_windows(ctx);
        self.update_notice_banner(ctx);
        self.window_resize_handles(ctx);
        crate::theme::solid_slider_handles(ctx, self.theme, self.accent_color());
        self.finish_live_effect_preview();
        self.update_title(ctx);
        self.persist_settings_if_needed();
    }

    fn on_exit(&mut self) {
        self.shutdown_ai_colorize();
        self.audio.stop();
        crate::settings::save_in(&self.current_settings(), self.portable_root());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_update_notice_only_for_available_update() {
        let available = "status: update-available\nupstream_commit: 1234567890abcdef1234567890abcdef12345678\ninstalled_commit: fedcba0987654321fedcba0987654321fedcba09\n";
        let notice = update_notice_from_check_output(available).expect("notice");
        assert!(notice.contains("Update available: 1234567890ab"));
        assert!(notice.contains("installed fedcba098765"));
        let local_ahead = "status: update-available\nsource_state: ahead\nsource_commit: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\nupstream_commit: 1234567890abcdef1234567890abcdef12345678\ninstalled_commit: fedcba0987654321fedcba0987654321fedcba09\n";
        let notice = update_notice_from_check_output(local_ahead).expect("local notice");
        assert!(notice.contains("Update available: aaaaaaaaaaaa"));
        assert!(update_notice_from_check_output("status: up-to-date\n").is_none());
        assert!(update_notice_from_check_output("status: not-installed\n").is_none());
        assert!(update_notice_from_check_output("Error: fetch failed\n").is_none());
    }

    #[test]
    fn update_install_notice_requires_a_status_line() {
        let updated = update_install_notice_from_stdout("status: updated\n").expect("updated");
        assert!(updated.contains("restart"));
        let current = update_install_notice_from_stdout("status: up-to-date\n").expect("current");
        assert!(current.contains("up to date"));
        assert!(current.contains("No restart"));
        assert!(update_install_notice_from_stdout("").is_err());
        assert!(update_install_notice_from_stdout("status: diverged\n").is_err());
    }

    /// Test helper: tool key via the Paint.NET table.
    fn tool_from_key(key: egui::Key) -> Option<Tool> {
        tool_key_char(key).and_then(Tool::from_shortcut)
    }

    #[test]
    fn clipboard_shortcuts_use_egui_events_and_image_paste_release() {
        let ctrl = egui::Modifiers {
            command: true,
            ctrl: true,
            ..Default::default()
        };
        let ctrl_shift = egui::Modifiers {
            shift: true,
            ..ctrl
        };
        let ctrl_alt = egui::Modifiers { alt: true, ..ctrl };
        let paste_release = egui::Event::Key {
            key: egui::Key::V,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: ctrl,
        };
        let copy = clipboard_shortcut_flags(&[egui::Event::Copy], ctrl);
        assert!(copy.copy && !copy.copy_merged);
        let copy_shift = clipboard_shortcut_flags(&[egui::Event::Copy], ctrl_shift);
        assert!(copy_shift.copy_merged && !copy_shift.copy);
        let cut = clipboard_shortcut_flags(&[egui::Event::Cut], ctrl);
        assert!(cut.cut && !cut.crop);
        let crop = clipboard_shortcut_flags(&[egui::Event::Cut], ctrl_shift);
        assert!(crop.crop && !crop.cut);
        let paste = clipboard_shortcut_flags(&[paste_release.clone()], ctrl);
        assert!(paste.paste && !paste.paste_new_layer && !paste.paste_new_image);
        let new_layer = clipboard_shortcut_flags(&[paste_release.clone()], ctrl_shift);
        assert!(new_layer.paste_new_layer && !new_layer.paste);
        let new_image = clipboard_shortcut_flags(&[paste_release], ctrl_alt);
        assert!(new_image.paste_new_image && !new_image.paste);
        let plain = clipboard_shortcut_flags(&[egui::Event::Copy], egui::Modifiers::default());
        assert!(!plain.copy && !plain.copy_merged);
        let plain = clipboard_shortcut_flags(&[egui::Event::Cut], egui::Modifiers::default());
        assert!(!plain.cut && !plain.crop);
    }

    fn key_input(key: egui::Key, modifiers: egui::Modifiers) -> egui::RawInput {
        egui::RawInput {
            modifiers,
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        }
    }

    #[test]
    fn path_ctrl_z_and_backspace_remove_a_point_instead_of_document_undo() {
        let ctx = egui::Context::default();
        let mut app = crate::app::EditorApp::test_new(Document::new(32, 16));
        app.tool = Tool::Path;
        app.record_before_labeled("marker");
        let history = app.history.undo_len();
        app.add_path_point(Point::new(2, 2));
        app.add_path_point(Point::new(10, 8));
        app.add_path_point(Point::new(20, 4));
        app.path_text = "AB".to_owned();
        let pixels = app.doc.active_layer().surface.clone();
        let command = egui::Modifiers {
            command: true,
            ctrl: true,
            ..Default::default()
        };
        let _ = ctx.run(key_input(egui::Key::Z, command), |ctx| {
            app.handle_shortcuts(ctx)
        });
        assert_eq!(
            app.path_points.len(),
            2,
            "Ctrl+Z removes only the last point"
        );
        assert_eq!(app.tool, Tool::Path, "Ctrl+Z must not switch tools");
        assert_eq!(app.path_text, "AB");
        assert_eq!(
            app.history.undo_len(),
            history,
            "document undo must not run"
        );
        assert_eq!(app.doc.active_layer().surface, pixels);

        let _ = ctx.run(
            key_input(egui::Key::Backspace, egui::Modifiers::default()),
            |ctx| app.handle_shortcuts(ctx),
        );
        assert_eq!(app.path_points.len(), 1);
        assert_eq!(app.history.undo_len(), history);

        // With no open path, Ctrl+Z is the document undo again.
        app.clear_path_points();
        let _ = ctx.run(key_input(egui::Key::Z, command), |ctx| {
            app.handle_shortcuts(ctx)
        });
        assert!(app.history.undo_len() < history);
    }

    #[test]
    fn escape_and_document_switches_cancel_uncommitted_paths() {
        let ctx = egui::Context::default();
        let mut app = crate::app::EditorApp::test_new(Document::new(4, 4));
        app.tool = Tool::Path;
        assert!(app.add_path_point(Point::new(1, 1)));
        assert!(app.add_path_point(Point::new(2, 2)));
        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            }],
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| app.handle_shortcuts(ctx));
        assert!(app.path_points.is_empty());
        assert_eq!(app.history.undo_len(), 0);
        assert!(!app.dirty);

        let mut app = crate::app::EditorApp::test_new(Document::new(80, 40));
        app.text_position = Point::new(4, 4);
        app.text_params = crate::app::TextParams {
            text: "Hi".to_owned(),
            size: 18.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        app.show_text_dialog = true;
        app.stamp_text();
        assert!(app.paste_transform.is_some());
        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            }],
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| app.handle_shortcuts(ctx));
        assert!(!app.show_text_dialog);
        assert!(app.paste_transform.is_none());
        assert!(
            app.doc
                .active_layer()
                .surface
                .pixels()
                .iter()
                .all(|p| *p == Rgba8::WHITE)
        );
        assert_eq!(app.history.undo_len(), 0);

        assert!(app.add_path_point(Point::new(1, 1)));
        app.dirty = true; // ensure opening creates a second tab instead of replacing this one
        app.new_empty_tab();
        assert!(app.path_points.is_empty());
        assert!(app.add_path_point(Point::new(1, 1)));
        app.switch_session(0);
        assert!(app.path_points.is_empty());
    }

    #[test]
    fn shape_f_o_keys_toggle_live_without_ending_geometry() {
        let ctx = egui::Context::default();
        let mut app = crate::app::EditorApp::test_new(Document::new(12, 12));
        app.tool = Tool::RectangleShape;
        app.drag = Some(DragState::Shape {
            start: Point::new(1, 1),
            current: Point::new(8, 8),
        });
        let press = |key| egui::RawInput {
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let _ = ctx.run(press(egui::Key::O), |ctx| app.handle_shortcuts(ctx));
        assert_eq!(app.shape_style, ShapeStyle::Outline);
        assert!(matches!(app.drag, Some(DragState::Shape { .. })));
        let _ = ctx.run(press(egui::Key::F), |ctx| app.handle_shortcuts(ctx));
        assert_eq!(app.shape_style, ShapeStyle::Filled);
        assert!(matches!(app.drag, Some(DragState::Shape { .. })));
        app.drag = None;
        app.tool = Tool::FreeformShape;
        app.freeform_points = vec![Point::new(1, 1), Point::new(5, 1), Point::new(3, 6)];
        let _ = ctx.run(press(egui::Key::O), |ctx| app.handle_shortcuts(ctx));
        assert_eq!(app.shape_style, ShapeStyle::Outline);
        assert_eq!(app.freeform_points.len(), 3);
    }

    #[test]
    fn raw_input_reaches_clipboard_handler_and_never_double_pastes() {
        let ctrl = egui::Modifiers {
            command: true,
            ctrl: true,
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let mut app = crate::app::EditorApp::test_new(Document::new(4, 4));
        app.doc
            .set_selection(Some(vpaint_core::Selection::rectangle(
                4,
                4,
                Rect::new(1, 1, 2, 2),
            )));
        // A toolbar/button focus is not a TextEdit and must not block.
        let toolbar_focus = egui::Id::new("test_rectangle_select_button");
        ctx.memory_mut(|memory| memory.request_focus(toolbar_focus));
        let mut observed = ClipboardShortcutFlags::default();
        let _ = ctx.run(
            egui::RawInput {
                modifiers: ctrl,
                events: vec![egui::Event::Copy],
                ..Default::default()
            },
            |ctx| {
                observed =
                    ctx.input(|input| clipboard_shortcut_flags(&input.events, input.modifiers));
                app.handle_shortcuts(ctx);
            },
        );
        assert!(observed.copy && !observed.copy_merged);
        assert!(
            app.copied_from.is_some()
                || app.status.contains("Copied")
                || app.status.contains("Clipboard"),
            "Copy event did not reach the action: {}",
            app.status
        );

        let press = egui::Event::Key {
            key: egui::Key::V,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: ctrl,
        };
        let release = egui::Event::Key {
            key: egui::Key::V,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: ctrl,
        };
        let _ = ctx.run(
            egui::RawInput {
                modifiers: ctrl,
                // Text paste is deliberately ignored; only release fires.
                events: vec![press, egui::Event::Paste("ignored".to_owned()), release],
                ..Default::default()
            },
            |ctx| app.handle_shortcuts(ctx),
        );
        assert!(
            app.paste_transform.is_some() || app.status.starts_with("Paste"),
            "V release did not reach paste: {}",
            app.status
        );
        assert!(
            app.history.undo_len() <= 1,
            "press + text + release double-pasted"
        );
    }

    #[test]
    fn resize_dialog_keeps_aspect_ratio() {
        let mut state = ResizeDialogState::new(1280, 800);
        assert_eq!((state.width, state.height), (1280, 800));
        assert_eq!(state.filter, ResampleFilter::Bilinear);
        assert!(state.keep_aspect);

        state.width_changed(640);
        assert_eq!((state.width, state.height), (640, 400));

        state.height_changed(200);
        assert_eq!((state.width, state.height), (320, 200));

        // Lock off: the other edge stays unchanged.
        state.set_keep_aspect(false);
        state.width_changed(100);
        assert_eq!((state.width, state.height), (100, 200));

        // Lock on again: height follows the current width.
        state.set_keep_aspect(true);
        assert_eq!(state.width, 100);
        assert_eq!(state.height, 63); // round(100 / 1.6) in f32

        // Portrait: the ratio is preserved.
        let mut portrait = ResizeDialogState::new(500, 1000);
        portrait.width_changed(250);
        assert_eq!((portrait.width, portrait.height), (250, 500));
    }

    #[test]
    fn resize_dialog_clamps_dimensions_and_validates() {
        let mut state = ResizeDialogState::new(1000, 500);
        assert_eq!(
            state.request(),
            Some((1000, 500, ResampleFilter::Bilinear, 96.0, 96.0))
        );

        state.width_changed(0);
        assert_eq!((state.width, state.height), (1, 1));

        state.width_changed(u32::MAX);
        assert_eq!(state.width, vpaint_io::MAX_IMAGE_DIMENSION);
        assert!(state.is_valid());

        let invalid = ResizeDialogState {
            width: 0,
            ..state.clone()
        };
        assert!(!invalid.is_valid());
        assert!(invalid.request().is_none());
    }

    #[test]
    fn merge_down_requires_same_visibility_and_non_bottom_layer() {
        let doc = sample_group_document();
        let layers = doc.layers();
        // A group child: cannot be resolved via merge down.
        assert!(can_merge_down_path(layers, &[2, 0]).is_some());
        // Bottommost top-level layer: never possible.
        assert!(can_merge_down_path(layers, &[0]).is_some());
        // A valid upper layer: possible.
        assert!(can_merge_down_path(layers, &[1]).is_none());
        assert!(can_merge_down_path(layers, &[2]).is_none());

        // Mixed visibility is blocked (WYSIWYG).
        let mut doc = sample_group_document();
        doc.layers_mut()[2].visible = false;
        assert!(can_merge_down_path(doc.layers(), &[2]).is_some());

        // Only the upper/lower neighbors count, not the neighbors below them.
        let mut doc = Document::new(4, 4);
        doc.add_layer("Top");
        doc.layers_mut()[1].visible = false;
        assert!(can_merge_down_path(doc.layers(), &[1]).is_some());
    }

    /// Test document: Background + Top + group (child A, child B), child A active.
    fn sample_group_document() -> Document {
        let mut doc = Document::new(4, 4);
        doc.add_layer("Top");
        let group = doc.add_group("Group");
        doc.add_layer_to_group(group, "Child A");
        doc.add_layer_to_group(group, "Child B");
        assert!(doc.set_active_path(&[group, 0]));
        doc
    }

    #[test]
    fn layer_tree_rows_orders_indents_and_marks_selection() {
        let doc = sample_group_document();
        let rows = layer_tree_rows(&doc, &BTreeSet::new());
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0].path, vec![2]);
        assert_eq!(rows[0].id, doc.layers()[2].id, "Group ID");
        assert!(rows[0].is_group);
        assert_eq!(rows[0].depth, 0);
        assert_eq!(rows[0].child_count, 2);
        assert_eq!(rows[0].name, "Group");
        assert_eq!(rows[1].path, vec![2, 1]);
        assert_eq!(rows[1].id, doc.layers()[2].children()[1].id);
        assert_eq!(rows[1].depth, 1);
        assert_eq!(rows[1].name, "Child B");
        assert_eq!(rows[2].path, vec![2, 0]);
        assert_eq!(rows[2].id, doc.layers()[2].children()[0].id);
        assert!(rows[2].selected);
        assert_eq!(rows[3].path, vec![1]);
        assert_eq!(rows[3].id, doc.layers()[1].id);
        assert_eq!(rows[4].path, vec![0]);
        assert_eq!(rows[4].id, doc.layers()[0].id);
        assert!(!rows[0].selected);

        // A collapsed group hides the children.
        let mut collapsed = BTreeSet::new();
        collapsed.insert(2);
        let rows = layer_tree_rows(&doc, &collapsed);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].path, vec![2]);
        assert!(rows[0].group_collapsed);
        assert!(rows.iter().all(|row| row.path.len() == 1));
    }

    #[test]
    fn layer_path_resolution_reads_and_writes_children() {
        let mut doc = sample_group_document();
        assert_eq!(
            layer_at_path(&doc, &[2, 1]).map(|layer| layer.name.as_str()),
            Some("Child B")
        );
        assert_eq!(
            layer_at_path(&doc, &[2]).map(|layer| layer.name.as_str()),
            Some("Group")
        );
        assert!(layer_at_path(&doc, &[2, 9]).is_none());
        assert!(layer_at_path(&doc, &[9]).is_none());

        if let Some(child) = layer_at_path_mut(&mut doc, &[2, 0]) {
            child.visible = false;
        }
        assert!(!doc.layers()[2].children()[0].visible);
        assert!(doc.layers()[2].visible);
        assert!(doc.set_active_path(&[2, 1]));
        assert_eq!(doc.active_layer().name, "Child B");
    }

    #[test]
    fn group_actions_are_enabled_for_sensible_paths_only() {
        let doc = sample_group_document();
        let layers = doc.layers();

        // Wrap/unwrap only on top-level bitmaps or groups.
        assert!(can_group_path(layers, &[1]));
        assert!(!can_group_path(layers, &[2]));
        assert!(!can_group_path(layers, &[2, 0]));
        assert!(can_ungroup_path(layers, &[2]));
        assert!(!can_ungroup_path(layers, &[1]));
        assert!(!can_ungroup_path(layers, &[2, 0]));

        // Add a child / move into a group.
        assert!(can_add_child_to_path(layers, &[2]));
        assert!(!can_add_child_to_path(layers, &[1]));
        assert!(can_move_into_group_path(layers, &[1]));
        assert!(!can_move_into_group_path(layers, &[2]));
        assert!(!can_move_into_group_path(layers, &[2, 0]));

        // Delete/duplicate.
        assert!(can_delete_path(layers, &[0]));
        assert!(can_delete_path(layers, &[2, 0]));
        assert!(!can_delete_path(layers, &[2, 9]));
        assert!(can_duplicate_path(&[1]));
        assert!(!can_duplicate_path(&[2, 0]));

        // Reorder bounds (index 0 = bottom).
        assert!(can_move_path_up(layers, &[0]));
        assert!(!can_move_path_up(layers, &[2]));
        assert!(!can_move_path_down(layers, &[0]));
        assert!(can_move_path_down(layers, &[2]));
        // Children: child 0 is below, child 1 is above.
        assert!(can_move_path_up(layers, &[2, 0]));
        assert!(!can_move_path_up(layers, &[2, 1]));
        assert!(!can_move_path_down(layers, &[2, 0]));
        assert!(can_move_path_down(layers, &[2, 1]));

        // A single document layer must not be deleted.
        let single = Document::new(4, 4);
        assert!(!can_delete_path(single.layers(), &[0]));
    }

    #[test]
    fn tool_shortcuts_map_paint_dotnet_keys_and_groups() {
        // Eindeutige Paint.NET-Tasten.
        for (key, tool) in [
            (egui::Key::B, Tool::Brush),
            (egui::Key::E, Tool::Eraser),
            (egui::Key::F, Tool::Fill),
            (egui::Key::G, Tool::Gradient),
            (egui::Key::P, Tool::Pencil),
            (egui::Key::L, Tool::CloneStamp),
            (egui::Key::R, Tool::Recolor),
            (egui::Key::K, Tool::Eyedropper),
            (egui::Key::T, Tool::Text),
            (egui::Key::Z, Tool::Zoom),
            (egui::Key::H, Tool::Pan),
        ] {
            let character = tool_key_char(key).expect("tool key");
            assert_eq!(Tool::from_shortcut(character), Some(tool));
            assert_eq!(tool.shortcut(), Some(character));
        }

        // Group keys return the first entry.
        assert_eq!(tool_key_char(egui::Key::S), Some('s'));
        assert_eq!(Tool::from_shortcut('s'), Some(Tool::RectSelect));
        assert_eq!(Tool::from_shortcut('o'), Some(Tool::LineShape));
        assert_eq!(Tool::from_shortcut('m'), Some(Tool::Move));

        // Old keys (U/I/W) are no longer tool shortcuts.
        assert_eq!(tool_key_char(egui::Key::U), None);
        assert_eq!(tool_key_char(egui::Key::I), None);
        assert_eq!(tool_key_char(egui::Key::W), None);
        assert_eq!(Tool::from_shortcut('u'), None);

        // Group S: Rect → Lasso → Ellipse → Magic Wand (and backwards).
        assert_eq!(
            Tool::RectSelect.shortcut_cycle(false),
            Some(Tool::LassoSelect)
        );
        assert_eq!(
            Tool::LassoSelect.shortcut_cycle(false),
            Some(Tool::EllipseSelect)
        );
        assert_eq!(
            Tool::EllipseSelect.shortcut_cycle(false),
            Some(Tool::MagicWand)
        );
        assert_eq!(
            Tool::MagicWand.shortcut_cycle(false),
            Some(Tool::RectSelect)
        );
        assert_eq!(Tool::RectSelect.shortcut_cycle(true), Some(Tool::MagicWand));

        // Group O: Line → Curve → Rectangle → Ellipse → Freeform Shape.
        assert_eq!(
            Tool::LineShape.shortcut_cycle(false),
            Some(Tool::CurveShape)
        );
        assert_eq!(
            Tool::CurveShape.shortcut_cycle(false),
            Some(Tool::RectangleShape)
        );
        assert_eq!(
            Tool::RectangleShape.shortcut_cycle(false),
            Some(Tool::EllipseShape)
        );
        assert_eq!(
            Tool::EllipseShape.shortcut_cycle(false),
            Some(Tool::FreeformShape)
        );
        assert_eq!(
            Tool::FreeformShape.shortcut_cycle(false),
            Some(Tool::RoundedRect)
        );
        assert_eq!(
            Tool::LineShape.shortcut_cycle(true),
            Some(Tool::RoundedRect)
        );

        // Group M: Move → Move Selection.
        assert_eq!(Tool::Move.shortcut_cycle(false), Some(Tool::MoveSelection));
        assert_eq!(Tool::MoveSelection.shortcut_cycle(false), Some(Tool::Move));
        assert_eq!(Tool::MoveSelection.shortcut_cycle(true), Some(Tool::Move));

        // The key list is unique and covers all 14 single keys.
        let mut keys = TOOL_SHORTCUT_KEYS.to_vec();
        keys.sort_by_key(|key| format!("{key:?}"));
        keys.dedup_by_key(|key| format!("{key:?}"));
        assert_eq!(keys.len(), TOOL_SHORTCUT_KEYS.len());
    }

    #[test]
    fn text_params_clamp_size_and_keep_color() {
        let params = TextParams {
            text: "Hallo\nWelt".to_owned(),
            size: f32::NAN,
            color: Rgba8::opaque(10, 20, 30),
            ..TextParams::default()
        };
        let clean = params.sanitized();
        assert_eq!(clean.size, 32.0);
        assert_eq!(clean.text, "Hallo\nWelt");
        assert_eq!(clean.color, Rgba8::opaque(10, 20, 30));

        let too_big = TextParams {
            size: 10_000.0,
            ..TextParams::default()
        };
        assert_eq!(too_big.sanitized().size, crate::text::MAX_TEXT_SIZE);
        let too_small = TextParams {
            size: 0.0,
            ..TextParams::default()
        };
        assert_eq!(too_small.sanitized().size, crate::text::MIN_TEXT_SIZE);
    }

    #[test]
    fn canvas_anchor_grid_covers_all_anchors() {
        // Corners, edges and the center sit at the expected grid positions.
        assert_eq!(canvas_anchor_grid_index(CanvasAnchor::TopLeft), Some(0));
        assert_eq!(canvas_anchor_grid_index(CanvasAnchor::Top), Some(1));
        assert_eq!(canvas_anchor_grid_index(CanvasAnchor::Left), Some(3));
        assert_eq!(canvas_anchor_grid_index(CanvasAnchor::Center), Some(4));
        assert_eq!(canvas_anchor_grid_index(CanvasAnchor::BottomRight), Some(8));

        let anchors: Vec<CanvasAnchor> = CANVAS_ANCHOR_GRID.iter().flatten().copied().collect();
        assert_eq!(anchors.len(), 9);
        for (index, anchor) in anchors.iter().enumerate() {
            assert_eq!(canvas_anchor_grid_index(*anchor), Some(index));
        }

        // Each cell is a different anchor and the labels are unique.
        let mut labels: Vec<&str> = anchors.iter().map(|a| canvas_anchor_label(*a)).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), anchors.len());
    }

    #[test]
    fn canvas_size_dialog_clamps_and_validates() {
        let state = CanvasSizeDialogState::new(0, 99_999);
        assert_eq!(state.width, 1);
        assert_eq!(state.height, vpaint_io::MAX_IMAGE_DIMENSION);
        assert_eq!(state.anchor, CanvasAnchor::Center);
        assert_eq!(state.fill, Rgba8::TRANSPARENT);
        assert!(state.is_valid());
        assert_eq!(
            state.request(),
            Some((
                1,
                vpaint_io::MAX_IMAGE_DIMENSION,
                CanvasAnchor::Center,
                Rgba8::TRANSPARENT
            ))
        );

        // The chosen background color goes into the request (including alpha).
        let mut colored = CanvasSizeDialogState::new(10, 10);
        colored.fill = Rgba8::new(1, 2, 3, 128);
        colored.anchor = CanvasAnchor::TopLeft;
        assert_eq!(
            colored.request(),
            Some((10, 10, CanvasAnchor::TopLeft, Rgba8::new(1, 2, 3, 128)))
        );

        let invalid = CanvasSizeDialogState { width: 0, ..state };
        assert!(!invalid.is_valid());
        assert!(invalid.request().is_none());
    }

    #[test]
    fn layer_transform_enabled_logic() {
        let doc = sample_group_document();
        let layers = doc.layers();

        // Bitmap layers (top-level and group child) can be transformed.
        assert!(can_transform_layer(layers, &[1]));
        assert!(can_transform_layer(layers, &[2, 0]));
        assert!(can_transform_layer(layers, &[2, 1]));
        // Groups and invalid paths cannot.
        assert!(!can_transform_layer(layers, &[2]));
        assert!(!can_transform_layer(layers, &[2, 9]));
        assert!(!can_transform_layer(layers, &[9]));
        assert!(!can_transform_layer(layers, &[]));
    }

    #[test]
    fn rotation_dialog_clamps_and_zero_is_noop() {
        assert_eq!(sanitize_rotation_degrees(f32::NAN), 0.0);
        assert_eq!(sanitize_rotation_degrees(f32::INFINITY), 0.0);
        assert_eq!(sanitize_rotation_degrees(200.0), 180.0);
        assert_eq!(sanitize_rotation_degrees(-200.0), -180.0);
        assert_eq!(sanitize_rotation_degrees(45.04), 45.0);
        assert_eq!(sanitize_rotation_degrees(45.06), 45.1);

        assert!(rotation_is_noop(0.0));
        assert!(rotation_is_noop(0.04));
        assert!(rotation_is_noop(-0.0));
        assert!(!rotation_is_noop(0.1));
        assert!(!rotation_is_noop(-0.1));
        assert!(!rotation_is_noop(90.0));
        assert!(!rotation_is_noop(180.0));
    }

    #[test]
    fn gradient_tool_shortcut_parameters_and_enabled() {
        // Shortcut G and core consistency.
        assert_eq!(tool_from_key(egui::Key::G), Some(Tool::Gradient));
        assert_eq!(Tool::Gradient.shortcut(), Some('g'));
        assert_eq!(Tool::from_shortcut('g'), Some(Tool::Gradient));
        assert!(!Tool::Gradient.is_selection());

        // Enabled: only bitmap layers (top-level and group child), not groups.
        let doc = sample_group_document();
        assert!(can_paint_bitmap_layer(doc.layers(), &[1]));
        assert!(can_paint_bitmap_layer(doc.layers(), &[2, 0]));
        assert!(!can_paint_bitmap_layer(doc.layers(), &[2]));
        assert!(!can_paint_bitmap_layer(doc.layers(), &[2, 9]));

        // A degenerate drag is defined (the core then fills with the start color).
        assert!(gradient_is_degenerate(Point::new(5, 5), Point::new(5, 5)));
        assert!(!gradient_is_degenerate(Point::new(0, 0), Point::new(3, 4)));

        // Labels for the panel selection are unique.
        assert_ne!(
            gradient_kind_label(GradientKind::Linear),
            gradient_kind_label(GradientKind::Radial)
        );
    }

    #[test]
    fn curve_graph_mapping_and_nearest_point() {
        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(100.0, 100.0));
        let points = curve_graph_points(rect, &crate::effects::CURVES_IDENTITY);
        // Identity: (0,255),(64,192),(128,128) and so on -> screen points.
        assert!((points[0].x - 10.0).abs() < 1e-3);
        assert!((points[0].y - 120.0).abs() < 1e-3);
        assert!((points[2].x - (10.0 + 100.0 * 128.0 / 255.0)).abs() < 1e-3);
        assert!((points[2].y - (120.0 - 100.0 * 128.0 / 255.0)).abs() < 1e-3);
        assert!((points[4].x - 110.0).abs() < 1e-3);
        assert!((points[4].y - 20.0).abs() < 1e-3);

        // y-Position -> Kurvenwert (geklemmt).
        assert_eq!(curve_graph_value_from_y(rect, 120.0), 0);
        assert_eq!(curve_graph_value_from_y(rect, 20.0), 255);
        assert_eq!(curve_graph_value_from_y(rect, 70.0), 128);
        assert_eq!(curve_graph_value_from_y(rect, 500.0), 0);
        assert_eq!(curve_graph_value_from_y(rect, -500.0), 255);

        // Nearest control point by x (including clamping at the edge).
        assert_eq!(curves_nearest_index(rect, egui::pos2(10.0, 70.0)), 0);
        assert_eq!(curves_nearest_index(rect, egui::pos2(35.0, 70.0)), 1);
        assert_eq!(curves_nearest_index(rect, egui::pos2(60.0, 70.0)), 2);
        assert_eq!(curves_nearest_index(rect, egui::pos2(85.0, 70.0)), 3);
        assert_eq!(curves_nearest_index(rect, egui::pos2(110.0, 70.0)), 4);
        assert_eq!(curves_nearest_index(rect, egui::pos2(-100.0, 70.0)), 0);
        assert_eq!(curves_nearest_index(rect, egui::pos2(500.0, 70.0)), 4);
    }
    #[test]
    fn clone_stroke_offset_state_and_enabled() {
        // Offset = anchor - first destination; the source of the first point == the anchor.
        let anchor = Point::new(100, 50);
        let first = Point::new(70, 20);
        let offset = clone_stroke_offset(anchor, first);
        assert_eq!(offset, Point::new(30, 30));
        assert_eq!(clone_source_position(first, offset), anchor);
        // Later destinations keep the offset.
        assert_eq!(
            clone_source_position(Point::new(71, 21), offset),
            Point::new(101, 51)
        );

        // State: no anchor means no source, with an anchor it is ready.
        assert!(!clone_source_ready(None));
        assert!(clone_source_ready(Some(Point::ZERO)));

        // Enabled: only bitmap layers (groups block).
        let doc = sample_group_document();
        assert!(can_paint_bitmap_layer(doc.layers(), &[1]));
        assert!(can_paint_bitmap_layer(doc.layers(), &[2, 0]));
        assert!(!can_paint_bitmap_layer(doc.layers(), &[2]));

        // Tool-Mapping (Paint.NET): L -> CloneStamp.
        assert_eq!(Tool::CloneStamp.shortcut(), Some('l'));
        assert_eq!(Tool::from_shortcut('l'), Some(Tool::CloneStamp));
        assert_eq!(tool_from_key(egui::Key::L), Some(Tool::CloneStamp));
        assert!(Tool::CloneStamp.is_paint());
    }
    #[test]
    fn history_labels_and_navigation_steps() {
        // Every effect spec yields a non-empty “Effect: …” label.
        for spec in EffectSpec::ALL {
            let label = effect_history_label(&spec);
            assert!(
                label.starts_with("Effect: "),
                "unexpected effect label: {label}"
            );
            assert!(label.len() > "Effect: ".len());
        }
        assert_eq!(brush_history_label(BrushKind::Paint), "Brush stroke");
        assert_eq!(brush_history_label(BrushKind::Erase), "Eraser");

        // A click on the index-th entry performs index+1 steps.
        assert_eq!(undo_steps_for_entry(0), 1);
        assert_eq!(undo_steps_for_entry(3), 4);
        assert_eq!(redo_steps_for_entry(0), 1);
        assert_eq!(redo_steps_for_entry(2), 3);
    }
    #[test]
    fn pdf_dialog_parameters_and_enabled() {
        // Seitenformat-Labels.
        assert_eq!(pdf_page_label(vpaint_io::PdfPageSize::A4), "A4");
        assert_eq!(pdf_page_label(vpaint_io::PdfPageSize::Letter), "Letter");
        assert_eq!(
            pdf_page_label(vpaint_io::PdfPageSize::ImageSize),
            "Image size"
        );

        // Rand: NaN -> Default, geklemmt 0..=144 pt.
        assert_eq!(sanitize_pdf_margin(f32::NAN), DEFAULT_PDF_MARGIN_PT);
        assert_eq!(sanitize_pdf_margin(-10.0), 0.0);
        assert_eq!(sanitize_pdf_margin(999.0), MAX_PDF_MARGIN_PT);

        // Options: A4/Letter with a margin, image size without a margin.
        let options = pdf_options(vpaint_io::PdfPageSize::A4, 12.0);
        assert_eq!(options.margin_pt, 12.0);
        let options = pdf_options(vpaint_io::PdfPageSize::ImageSize, 30.0);
        assert_eq!(options.margin_pt, 0.0);

        // Export button: enabled only with a path and a non-empty document.
        let doc = Document::new(4, 4);
        assert!(!pdf_export_ready(None, &doc));
        assert!(!pdf_export_ready(Some(Path::new("")), &doc));
        assert!(pdf_export_ready(Some(Path::new("/tmp/export.pdf")), &doc));
    }
    #[test]
    fn pdf_export_options_produce_valid_pdf() {
        let mut doc = Document::new(4, 4);
        doc.active_layer_mut()
            .surface
            .fill(Rgba8::opaque(10, 20, 30));
        let dir = std::env::temp_dir().join(format!("vpaint-pdf-ui-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("test.pdf");
        vpaint_io::save_pdf(&doc, &path, pdf_options(vpaint_io::PdfPageSize::A4, 12.0))
            .expect("pdf export");
        let bytes = std::fs::read(&path).expect("read pdf");
        assert!(bytes.starts_with(b"%PDF-1.4"), "PDF-Header fehlt");
        assert!(bytes.windows(5).any(|window| window == b"%%EOF"));
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn layer_transform_dialog_parameters_and_noop() {
        // Scale: NaN/Inf -> 1, clamped 0.1..=4, rounded to 0.01.
        assert_eq!(sanitize_layer_scale(f32::NAN), 1.0);
        assert_eq!(sanitize_layer_scale(f32::INFINITY), 1.0);
        assert_eq!(sanitize_layer_scale(-5.0), 0.1);
        assert_eq!(sanitize_layer_scale(0.0), 0.1);
        assert_eq!(sanitize_layer_scale(99.0), 4.0);
        assert!((sanitize_layer_scale(1.234) - 1.23).abs() < 1e-6);

        // Angle uses the existing rounding/clamping (-180..=180, 0.1°).
        assert_eq!(sanitize_rotation_degrees(45.04), 45.0);
        assert_eq!(sanitize_rotation_degrees(-999.0), -180.0);

        // No-op: angle 0 (also rounded) and scale 1 (also rounded).
        assert!(layer_transform_is_noop(0.0, 1.0));
        assert!(layer_transform_is_noop(0.04, 1.0));
        assert!(layer_transform_is_noop(0.0, 1.001));
        assert!(!layer_transform_is_noop(45.0, 1.0));
        assert!(!layer_transform_is_noop(0.0, 0.5));

        // Enabled logic: bitmap layers yes, group no.
        let doc = sample_group_document();
        assert!(can_transform_layer(doc.layers(), &[1]));
        assert!(can_transform_layer(doc.layers(), &[2, 0]));
        assert!(!can_transform_layer(doc.layers(), &[2]));
    }
    #[test]
    fn checkerboard_and_settings_helpers() {
        // Cell size scales with zoom and stays defined.
        assert!((checker_screen_cell_size(8, 1.0) - 8.0).abs() < 1e-6);
        assert!((checker_screen_cell_size(8, 2.0) - 16.0).abs() < 1e-6);
        assert!((checker_screen_cell_size(8, 0.01) - 0.5).abs() < 1e-6);
        assert_eq!(checker_screen_cell_size(0, 1.0), 1.0);
        assert_eq!(checker_screen_cell_size(999, 1.0), 128.0);

        // Reset values match the settings defaults.
        let (limit, checkerboard, checker_size, show_grid, grid_size, show_rulers, undo_memory_mb) =
            reset_settings_values();
        assert_eq!(limit, crate::settings::DEFAULT_UNDO_LIMIT);
        assert_eq!(checkerboard, crate::settings::DEFAULT_CHECKERBOARD);
        assert_eq!(checker_size, crate::settings::DEFAULT_CHECKER_SIZE);
        assert_eq!(show_grid, crate::settings::DEFAULT_SHOW_GRID);
        assert_eq!(grid_size, crate::settings::DEFAULT_GRID_SIZE);
        assert_eq!(show_rulers, crate::settings::DEFAULT_SHOW_RULERS);
        assert_eq!(undo_memory_mb, crate::settings::DEFAULT_UNDO_MEMORY_MB);

        // The undo limit is applied to history headlessly.
        let history = History::new(limit);
        assert_eq!(history.limit(), limit);
        assert_eq!(history.limit().clamp(1, 256), limit);
    }
    #[test]
    fn partial_upload_union_reset_and_validation() {
        let mut doc = Document::new(8, 8);
        doc.add_layer("Top");
        doc.set_active_index(0);
        let top_id = doc.layers()[0].id;
        let other_id = doc.layers()[1].id;
        let mut app = EditorApp::test_new(doc);

        // Two rects are merged into their union.
        app.accumulate_partial_upload(Some(Rect::new(0, 0, 2, 2)));
        app.accumulate_partial_upload(Some(Rect::new(2, 2, 3, 3)));
        assert_eq!(
            app.gpu_partial_upload,
            Some((top_id, Rect::new(0, 0, 5, 5)))
        );

        // Taking it validates the active top-level bitmap and consumes the rect.
        assert_eq!(
            app.take_partial_upload(),
            Some((top_id, Rect::new(0, 0, 5, 5)))
        );
        assert!(app.gpu_partial_upload.is_none());

        // A wrong layer id is dropped (full upload).
        app.gpu_partial_upload = Some((other_id, Rect::new(0, 0, 2, 2)));
        assert!(app.take_partial_upload().is_none());

        // Clear/other mutations reset partial.
        app.accumulate_partial_upload(Some(Rect::new(1, 1, 1, 1)));
        app.clear_partial_upload();
        assert!(app.gpu_partial_upload.is_none());
        app.accumulate_partial_upload(Some(Rect::new(1, 1, 1, 1)));
        app.record_before_labeled("Test mutation");
        assert!(
            app.gpu_partial_upload.is_none(),
            "other mutations must delete partially"
        );

        // Empty/missing rects are ignored.
        app.accumulate_partial_upload(None);
        assert!(app.gpu_partial_upload.is_none());
        app.accumulate_partial_upload(Some(Rect::new(0, 0, 0, 0)));
        assert!(app.gpu_partial_upload.is_none());
    }

    #[test]
    fn partial_upload_disabled_for_group_and_group_child() {
        let mut doc = Document::new(8, 8);
        let group = doc.add_group("Group");
        doc.add_layer_to_group(group, "Kind").expect("child");
        assert!(doc.set_active_path(&[group]));
        let mut app = EditorApp::test_new(doc);

        app.accumulate_partial_upload(Some(Rect::new(0, 0, 2, 2)));
        assert!(
            app.gpu_partial_upload.is_none(),
            "group disables partial uploads"
        );

        assert!(app.doc.set_active_path(&[group, 0]));
        app.accumulate_partial_upload(Some(Rect::new(0, 0, 2, 2)));
        assert!(
            app.gpu_partial_upload.is_none(),
            "group child disables partial uploads"
        );
    }
    #[test]
    fn grid_and_ruler_helpers() {
        // Grid lines: multiples of grid_size, including the range bounds.
        assert_eq!(grid_lines_doc(0, 100, 32), vec![0, 32, 64, 96]);
        assert_eq!(grid_lines_doc(-40, -1, 32), vec![-32]);
        assert_eq!(grid_lines_doc(5, 10, 4), vec![8]);
        assert_eq!(grid_lines_doc(0, 0, 32), vec![0]);
        // Extremely many lines are capped (no infinite loop).
        assert!(grid_lines_doc(0, 1_000_000, 1).len() <= 4096);

        // Ruler step: at least 50 screen pixels per tick.
        assert_eq!(ruler_step_doc(1.0, 50.0), 50);
        assert_eq!(ruler_step_doc(4.0, 50.0), 20);
        assert_eq!(ruler_step_doc(0.5, 50.0), 100);
        assert_eq!(ruler_step_doc(f32::NAN, 50.0), 50);
        assert_eq!(ruler_step_doc(1.0, f32::NAN), 50);

        // Ticks/labels in the visible area.
        assert_eq!(ruler_ticks(0, 120, 50), vec![0, 50, 100]);
        assert!(ruler_ticks(120, 0, 50).contains(&50));
        assert_eq!(ruler_label(1280), "1280");
        assert_eq!(ruler_label(-32), "-32");
        assert_eq!(RULER_THICKNESS, 18.0);
    }
    #[test]
    fn dpi_helpers_and_dialog_defaults() {
        // Default/Clamp/NaN.
        assert_eq!(sanitize_dpi(96.0), 96.0);
        assert_eq!(sanitize_dpi(0.0), 1.0);
        assert_eq!(sanitize_dpi(-4.0), 1.0);
        assert_eq!(sanitize_dpi(5000.0), 1000.0);
        assert_eq!(sanitize_dpi(f32::NAN), 96.0);
        assert_eq!(sanitize_dpi(f32::INFINITY), 96.0);

        // Statusbar-Formatierung.
        assert_eq!(format_dpi(96.0, 96.0), "96×96 DPI");
        assert_eq!(format_dpi(300.0, 150.0), "300×150 DPI");
        assert_eq!(format_dpi(300.5, 72.26), "300.5×72.3 DPI");

        // Resize dialog: DPI default 96, with_dpi sanitized, request contains DPI.
        let state = ResizeDialogState::new(10, 5);
        assert_eq!((state.dpi_x, state.dpi_y), (96.0, 96.0));
        let state = ResizeDialogState::with_dpi(10, 5, 300.0, 0.0);
        assert_eq!((state.dpi_x, state.dpi_y), (300.0, 1.0));
        assert_eq!(
            state.request(),
            Some((10, 5, ResampleFilter::Bilinear, 300.0, 1.0))
        );
        let mut state = ResizeDialogState::new(4, 4);
        state.set_dpi(f32::NAN, 150.0);
        assert_eq!((state.dpi_x, state.dpi_y), (96.0, 150.0));

        // The new-document dialog starts at 96×96 DPI.
        let app = EditorApp::test_new(Document::new(8, 8));
        assert_eq!((app.new_dpi_x, app.new_dpi_y), (96.0, 96.0));
    }
    #[test]
    fn layer_name_sanitizing_and_info_rows() {
        assert_eq!(
            sanitize_layer_name("  Layer 1  ").as_deref(),
            Some("Layer 1")
        );
        assert_eq!(sanitize_layer_name("   "), None);
        assert_eq!(sanitize_layer_name(""), None);
        let long = "x".repeat(300);
        let sanitized = sanitize_layer_name(&long).expect("name");
        assert_eq!(sanitized.chars().count(), 128);

        assert_eq!(format_active_path(&[]), "(none)");
        assert_eq!(format_active_path(&[0]), "Layer 1");
        assert_eq!(format_active_path(&[2, 1]), "Layer 3 / child 2");

        let mut doc = Document::new_with_dpi(8, 6, 300.0, 150.0);
        doc.add_layer("Top");
        doc.set_selection(Some(vpaint_core::selection::Selection::rectangle(
            8,
            6,
            Rect::new(1, 2, 3, 4),
        )));
        let rows = image_info_rows(&doc, "Vulkan · Test");
        let find = |label: &str| {
            rows.iter()
                .find(|(key, _)| *key == label)
                .map(|(_, value)| value.as_str())
                .unwrap_or("")
        };
        assert_eq!(find("Dimensions"), "8×6 px");
        assert_eq!(find("Resolution"), "300×150 DPI");
        assert_eq!(find("Layers"), "2 top-level, 2 total");
        assert_eq!(find("Active path"), "Layer 2");
        assert_eq!(find("Selection"), "3×4 at (1, 2)");
        assert_eq!(find("GPU backend"), "Vulkan · Test");

        // Without a selection.
        doc.set_selection(None);
        let rows = image_info_rows(&doc, "CPU");
        assert_eq!(
            rows.iter()
                .find(|(key, _)| *key == "Selection")
                .map(|(_, value)| value.as_str()),
            Some("no selection")
        );

        // Dialog state: defaults and takeover from the layer.
        let state = LayerPropertiesState::default();
        assert!(state.path.is_empty());
        assert!(state.visible);
        assert_eq!(state.opacity, 1.0);
        assert_eq!(state.blend, BlendMode::Normal);
        let layer = &doc.layers()[0];
        let state = LayerPropertiesState::from_layer(&[0], layer);
        assert_eq!(state.name, layer.name);
        assert_eq!(state.path, vec![0]);
        assert!(state.sanitized_name().is_some());
    }
    #[test]
    fn pdn_file_dialog_has_title_and_hint() {
        assert_eq!(FileDialog::SavePdn.title(), "Save as Paint.NET (.pdn)");
        assert!(FileDialog::SavePdn.hint().contains(".pdn"));
        // Other dialog titles stay unchanged.
        assert_eq!(FileDialog::ExportPdf.title(), "Export as PDF");
    }
    #[test]
    fn recolor_tool_mapping_sampling_and_enabled() {
        // Tool-Mapping: R -> Recolor.
        assert_eq!(tool_from_key(egui::Key::R), Some(Tool::Recolor));
        assert_eq!(Tool::Recolor.shortcut(), Some('r'));
        assert_eq!(Tool::from_shortcut('r'), Some(Tool::Recolor));
        assert!(Tool::Recolor.is_paint());

        // Sampling inside/outside the layer.
        let mut doc = Document::new(4, 1);
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 0), Rgba8::opaque(10, 20, 30));
        let mut app = EditorApp::test_new(doc);
        app.sample_recolor_target(Point::new(1, 0));
        assert_eq!(app.recolor_target, Some(Rgba8::opaque(10, 20, 30)));
        app.recolor_target = None;
        app.sample_recolor_target(Point::new(9, 0));
        assert!(app.recolor_target.is_none(), "outside does not sample");
        assert!(app.status.contains("outside"));

        // Enabled logic: bitmap yes, group no.
        let doc = sample_group_document();
        assert!(can_paint_bitmap_layer(doc.layers(), &[1]));
        assert!(can_paint_bitmap_layer(doc.layers(), &[2, 0]));
        assert!(!can_paint_bitmap_layer(doc.layers(), &[2]));
        assert_eq!(DEFAULT_RECOLOR_TOLERANCE, 24);
    }
    #[test]
    fn undo_memory_settings_and_formatting() {
        // MiB -> bytes with clamp 64..=8192.
        assert_eq!(undo_memory_limit_bytes(1024), 1024 * 1024 * 1024);
        assert_eq!(
            undo_memory_limit_bytes(1),
            undo_memory_limit_bytes(crate::settings::MIN_UNDO_MEMORY_MB)
        );
        assert_eq!(
            undo_memory_limit_bytes(99_999),
            undo_memory_limit_bytes(crate::settings::MAX_UNDO_MEMORY_MB)
        );

        // Formatting/display.
        assert_eq!(format_mib(0), "0.0 MiB");
        assert_eq!(format_mib(1536 * 1024), "1.5 MiB");
        assert_eq!(
            history_memory_text(0, undo_memory_limit_bytes(1024)),
            "0.0 MiB / 1024.0 MiB"
        );
        assert_eq!(history_memory_text(0, 0), "0.0 MiB / unlimited");

        // Formatting of the compressed display.
        assert_eq!(history_compressed_text(0), "0 compressed");
        assert_eq!(history_compressed_text(3), "3 compressed");

        // Startup: default limit and empty usage.
        let mut app = EditorApp::test_new(Document::new(4, 4));
        assert_eq!(app.undo_memory_mb, crate::settings::DEFAULT_UNDO_MEMORY_MB);
        assert_eq!(app.history.memory_usage(), 0);
        assert_eq!(
            app.history.memory_limit(),
            undo_memory_limit_bytes(crate::settings::DEFAULT_UNDO_MEMORY_MB)
        );
        assert_eq!(app.history.compressed_count(), 0);
        app.record_before_labeled("Test");
        assert!(
            app.history.memory_usage() > 0,
            "history must report memory after an entry"
        );

        // Headless limit: compression/eviction keeps the byte limit, and the
        // display stays consistent (compressed entries <= undo entries).
        app.history.set_memory_limit(64 * 1024);
        for index in 0..20 {
            app.record_before_labeled(format!("Step {index}"));
        }
        assert!(
            app.history.memory_usage() <= app.history.memory_limit(),
            "memory usage must stay below the limit"
        );
        assert!(app.history.compressed_count() <= app.history.undo_len());
        assert_eq!(
            history_compressed_text(app.history.compressed_count()),
            format!("{} compressed", app.history.compressed_count())
        );
    }
    #[test]
    fn plugin_host_starts_empty_in_tests_and_dialog_needs_effect() {
        let mut app = EditorApp::test_new(Document::new(4, 4));
        assert!(app.plugin_host.is_empty());
        assert!(app.plugin_host.effects().is_empty());
        assert!(app.plugin_host.errors().is_empty());
        assert!(app.plugin_dialog.is_none());

        // Without a loaded effect the dialog stays closed.
        app.open_plugin_dialog(0);
        assert!(app.plugin_dialog.is_none());
        app.reset_plugin_params();
        assert!(app.plugin_params.is_empty());
    }
    #[test]
    fn history_click_mapping_is_one_based() {
        // A click on undo/redo index k performs k+1 steps.
        assert_eq!(undo_steps_for_entry(0), 1);
        assert_eq!(undo_steps_for_entry(1), 2);
        assert_eq!(undo_steps_for_entry(7), 8);
        assert_eq!(redo_steps_for_entry(0), 1);
        assert_eq!(redo_steps_for_entry(1), 2);
        assert_eq!(redo_steps_for_entry(7), 8);
        // Saturating, no overflow.
        assert_eq!(undo_steps_for_entry(usize::MAX), usize::MAX);
        assert_eq!(redo_steps_for_entry(usize::MAX), usize::MAX);
    }
    #[test]
    fn selection_outline_uses_true_boundary_segments() {
        // Rectangle selection 2×1: six unit edges (domino).
        let selection = vpaint_core::selection::Selection::rectangle(4, 3, Rect::new(0, 0, 2, 1));
        let outline = selection_outline_screen(&selection, |point| {
            egui::pos2(point.x as f32, point.y as f32)
        });
        assert_eq!(outline.len(), 6);
        for [start, end] in &outline {
            // Axis-aligned and length 1 in pixel-corner coordinates.
            assert!(
                (start.x == end.x && (start.y - end.y).abs() == 1.0)
                    || (start.y == end.y && (start.x - end.x).abs() == 1.0),
                "no unit pixel edge: {start:?}..{end:?}"
            );
        }
        // Offset mapping is applied.
        let shifted = selection_outline_screen(&selection, |point| {
            egui::pos2(point.x as f32 + 10.0, point.y as f32 + 20.0)
        });
        assert_eq!(shifted.len(), 6);
        assert!(
            shifted
                .iter()
                .all(|[a, b]| a.x >= 10.0 && a.y >= 20.0 && b.x >= 10.0)
        );

        // Full 2×2 area: only the outer edge (8 edges), no inner edges.
        let full = vpaint_core::selection::Selection::rectangle(2, 2, Rect::new(0, 0, 2, 2));
        let full_outline =
            selection_outline_screen(&full, |point| egui::pos2(point.x as f32, point.y as f32));
        assert_eq!(full_outline.len(), 8);

        // An empty selection stays without segments.
        let empty = vpaint_core::selection::Selection::rectangle(0, 0, Rect::new(0, 0, 0, 0));
        assert!(
            selection_outline_screen(&empty, |point| {
                egui::pos2(point.x as f32, point.y as f32)
            })
            .is_empty()
        );
    }

    #[test]
    fn file_dialog_extensions_and_browser_helpers() {
        // Endungen je Dialog.
        assert!(FileDialog::Open.extensions().contains(&"vpaint"));
        assert!(FileDialog::Open.extensions().contains(&"png"));
        assert!(FileDialog::ImportLayer.extensions().contains(&"gif"));
        assert_eq!(FileDialog::ExportPdf.extensions(), &["pdf"]);
        assert_eq!(FileDialog::SavePdn.extensions(), &["pdn"]);
        assert!(!FileDialog::ExportPdf.extensions().contains(&"png"));

        // Filter: folders always, files only with a matching extension.
        assert!(browser_entry_visible("unterordner", true, &["png"]));
        assert!(browser_entry_visible("image.png", false, &["png"]));
        assert!(browser_entry_visible("IMAGE.PNG", false, &["png"]));
        assert!(!browser_entry_visible("note.txt", false, &["png"]));
        assert!(!browser_entry_visible("no_extension", false, &["png"]));

        // Directory listing: folders first, then the filter, sorted.
        let dir = std::env::temp_dir().join(format!("vpaint-browser-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Unterordner")).expect("mkdir");
        std::fs::write(dir.join("b.png"), b"x").expect("write");
        std::fs::write(dir.join("a.PNG"), b"x").expect("write");
        std::fs::write(dir.join("note.txt"), b"x").expect("write");
        let entries = browser_entries_for_dir(&dir, &["png"]).expect("read dir");
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Unterordner", "a.PNG", "b.png"]
        );
        assert!(entries[0].is_dir);

        // Pfad-Helfer.
        assert_eq!(
            browser_file_name(std::path::Path::new("/tmp/a/b.png")),
            "b.png"
        );
        assert_eq!(
            browser_parent_dir(std::path::Path::new("/tmp/a/b.png")),
            Some(std::path::PathBuf::from("/tmp/a"))
        );
        assert_eq!(
            browser_target_path(std::path::Path::new("/tmp"), "b.png"),
            std::path::PathBuf::from("/tmp/b.png")
        );
        assert_eq!(
            browser_target_path(std::path::Path::new("/tmp"), "/abs/c.png"),
            std::path::PathBuf::from("/abs/c.png")
        );

        // Error cases return text instead of panicking.
        let missing = dir.join("does-not-exist");
        assert!(browser_entries_for_dir(&missing, &["png"]).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recent_folders_track_vkpaint_dialogs_and_settings() {
        let root = std::env::temp_dir().join(format!("vpaint-recent-dirs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let first = root.join("first");
        let second = root.join("second");
        std::fs::create_dir_all(&first).expect("mkdir first");
        std::fs::create_dir_all(&second).expect("mkdir second");
        let mut app = EditorApp::test_new(Document::new(4, 4));
        app.open_dialog(FileDialog::Open);
        app.browser_navigate(first.clone(), FileDialog::Open);
        app.browser_navigate(second.clone(), FileDialog::Open);
        app.browser_navigate(first.clone(), FileDialog::Open);
        assert_eq!(
            app.recent_dirs,
            vec![
                crate::settings::normalize_dir(&first),
                crate::settings::normalize_dir(&second),
            ]
        );
        // A saved file records its parent without duplicating it.
        app.remember_recent(&first.join("saved.vpaint"));
        assert_eq!(app.recent_dirs.len(), 2);
        assert_eq!(app.recent_dirs[0], crate::settings::normalize_dir(&first));
        assert_eq!(app.current_settings().recent_dirs, app.recent_dirs);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn save_format_switches_extensions_and_defaults_to_png() {
        assert_eq!(SaveFormat::from_filename("image.png"), SaveFormat::Png);
        assert_eq!(SaveFormat::from_filename("image.JPEG"), SaveFormat::Jpeg);
        assert_eq!(
            SaveFormat::from_filename("projekt.vpaint"),
            SaveFormat::Vpaint
        );
        assert_eq!(SaveFormat::from_filename("no-extension"), SaveFormat::Png);
        assert_eq!(
            save_filename_with_format("image.jpeg", SaveFormat::Png),
            "image.png"
        );
        assert_eq!(
            save_filename_with_format("projekt", SaveFormat::Vpaint),
            "projekt.vpaint"
        );
        assert_eq!(
            save_filename_with_format("image.png", SaveFormat::Pdn),
            "image.pdn"
        );
        assert!(SaveFormat::EXPORT.contains(&SaveFormat::Png));
        assert!(!SaveFormat::EXPORT.contains(&SaveFormat::Vpaint));
        assert!(SaveFormat::SAVE_ALL.contains(&SaveFormat::Vpaint));
    }

    #[test]
    fn file_dialog_browser_defaults_and_errors() {
        let mut app = EditorApp::test_new(Document::new(4, 4));
        app.open_dialog(FileDialog::SaveAs);
        assert_eq!(app.dialog, Some(FileDialog::SaveAs));
        assert!(
            app.browser_filename.ends_with(".png"),
            "SaveAs-Default: {}",
            app.browser_filename
        );
        assert_eq!(app.browser_dir, home_dir());
        assert!(app.browser_entries.iter().all(|entry| {
            entry.is_dir
                || FileDialog::SaveAs
                    .extensions()
                    .iter()
                    .any(|ext| entry.name.to_lowercase().ends_with(&format!(".{ext}")))
        }));

        app.open_dialog(FileDialog::SavePdn);
        assert!(app.browser_filename.ends_with(".pdn"));

        // Unreadable directory: error in the browser, no panic.
        app.browser_dir = std::path::PathBuf::from("/nonexistent/vpaint-browser");
        app.refresh_browser(FileDialog::Open);
        assert!(app.browser_entries.is_empty());
        assert!(app.browser_error.is_some());
        app.browser_filename.clear();
        app.browser_submit(FileDialog::Open);
        assert!(app.browser_error.is_some());
        assert_eq!(app.dialog, Some(FileDialog::SavePdn));
    }
    #[test]
    fn pencil_and_freeform_tool_mapping_and_options() {
        // Shortcuts (Paint.NET): P = Pencil, K = Eyedropper; freeform in the
        // O group (Line → Rectangle → Ellipse → Freeform Shape).
        assert_eq!(tool_from_key(egui::Key::P), Some(Tool::Pencil));
        assert_eq!(tool_from_key(egui::Key::K), Some(Tool::Eyedropper));
        assert_eq!(Tool::Pencil.shortcut(), Some('p'));
        assert_eq!(Tool::FreeformShape.shortcut(), Some('o'));
        assert_eq!(Tool::from_shortcut('p'), Some(Tool::Pencil));
        assert_eq!(Tool::from_shortcut('k'), Some(Tool::Eyedropper));
        assert_eq!(Tool::from_shortcut('o'), Some(Tool::LineShape));
        assert!(Tool::Pencil.is_paint());
        assert!(Tool::FreeformShape.is_shape());
        assert!(!Tool::Pencil.is_selection());

        // Freeform parameters: fill/stroke width.
        assert!(freeform_fill_enabled(ShapeStyle::Filled));
        assert!(!freeform_fill_enabled(ShapeStyle::Outline));
        assert_eq!(freeform_stroke_width(8.0), 8.0);
        assert_eq!(freeform_stroke_width(0.0), 1.0);
        assert_eq!(freeform_stroke_width(999.0), 64.0);
        assert_eq!(freeform_stroke_width(f32::NAN), 1.0);
    }
    #[test]
    fn paint_dotnet_tool_cycle_zoom_pan_and_unsupported_docs() {
        // Group cycle <1 s: S cycles from Rectangle to Lasso (and back with Shift).
        let mut app = EditorApp::test_new(Document::new(8, 8));
        app.tool = Tool::RectSelect;
        app.select_tool_shortcut('s', false);
        assert_eq!(
            app.tool,
            Tool::RectSelect,
            "first press selects group first"
        );
        app.select_tool_shortcut('s', false);
        assert_eq!(app.tool, Tool::LassoSelect, "second press cycles");
        app.select_tool_shortcut('s', true);
        assert_eq!(app.tool, Tool::RectSelect, "Shift cycles backwards");

        // M group: Move → Move Selection.
        app.tool = Tool::Move;
        app.select_tool_shortcut('m', false);
        app.select_tool_shortcut('m', false);
        assert_eq!(app.tool, Tool::MoveSelection);

        // A single key switches directly.
        app.tool = Tool::Brush;
        app.select_tool_shortcut('p', false);
        assert_eq!(app.tool, Tool::Pencil);

        // Zoom/Pan-Helfer.
        app.canvas_rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 300.0));
        app.zoom = 1.0;
        app.offset = egui::Vec2::ZERO;
        app.pan_by(egui::vec2(10.0, -5.0));
        assert_eq!(app.offset, egui::vec2(10.0, -5.0));
        app.zoom_tool_at(egui::pos2(200.0, 150.0), 2.0);
        assert!((app.zoom - 2.0).abs() < 1e-6);
        assert_ne!(app.offset, egui::vec2(10.0, -5.0));

        // Unsupported Paint.NET features are documented.
        assert!(!UNSUPPORTED_HOTKEY_FEATURES.is_empty());
        assert!(UNSUPPORTED_HOTKEY_FEATURES.contains(&"Tabs"));
        assert!(UNSUPPORTED_HOTKEY_FEATURES.contains(&"Acquire/Scanner"));
    }
    #[test]
    fn zoom_to_selection_and_remaining_hotkey_support() {
        let mut app = EditorApp::test_new(Document::new(200, 100));
        app.canvas_rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(800.0, 600.0));
        app.zoom = 1.0;
        app.offset = egui::Vec2::ZERO;
        app.doc
            .set_selection(Some(vpaint_core::Selection::rectangle(
                200,
                100,
                Rect::new(50, 20, 40, 20),
            )));
        assert!(app.zoom_to_selection());
        assert!(app.zoom > 1.0, "selection must be zoomed in");
        assert!(app.status.contains("Zoom to selection"));
        // The selection center lands in the canvas center.
        let center = egui::pos2(400.0, 300.0);
        let mapped = app.doc_to_screen(Point::new(70, 30));
        assert!(
            (mapped.x - center.x).abs() <= app.zoom,
            "x-Mitte: {mapped:?}"
        );
        assert!(
            (mapped.y - center.y).abs() <= app.zoom,
            "y-Mitte: {mapped:?}"
        );

        // Without a selection: no zoom, status.
        let mut app = EditorApp::test_new(Document::new(10, 10));
        assert!(!app.zoom_to_selection());
        assert!(app.status.contains("no selection"));

        // Trimmed unsupported list: new hotkeys count as supported.
        for removed in [
            "Zoom to selection",
            "Ctrl+Shift+Delete",
            "Ctrl+Shift+G/T/M",
            "Ctrl+Alt+I",
            "Alt+Shift+PgUp/PgDn",
        ] {
            assert!(
                !UNSUPPORTED_HOTKEY_FEATURES.contains(&removed),
                "{removed} must no longer count as unsupported"
            );
        }
        assert!(UNSUPPORTED_HOTKEY_FEATURES.contains(&"Tabs"));
        assert!(UNSUPPORTED_HOTKEY_FEATURES.contains(&"Acquire/Scanner"));
    }
    #[test]
    fn vector_zoom_mode_changes_display_only_and_preserves_mapping() {
        let mut app = EditorApp::test_new(Document::new(20, 10));
        app.canvas_rect =
            egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(400.0, 300.0));
        app.zoom = 3.25;
        app.offset = egui::vec2(17.0, -9.0);
        let before = app.doc.composite();
        let zoom = app.zoom;
        let offset = app.offset;
        let pointer = egui::pos2(123.0, 145.0);
        let mapped = app.screen_to_doc_float(pointer);
        let ui_zoom = egui::Context::default().zoom_factor();
        app.set_vector_zoom(true, crate::settings::VectorZoomMode::Vectorize);
        assert!(app.vector_zoom);
        assert_eq!(
            app.vector_zoom_mode,
            crate::settings::VectorZoomMode::Vectorize
        );
        assert_eq!(
            app.current_settings().vector_zoom_mode,
            crate::settings::VectorZoomMode::Vectorize
        );
        assert!(app.settings_dirty);
        assert_eq!(app.doc.composite(), before);
        assert_eq!(app.zoom, zoom);
        assert_eq!(app.offset, offset);
        assert_eq!(app.screen_to_doc_float(pointer), mapped);
        assert_eq!(ui_zoom, 1.0, "mode selection does not alter UI zoom");
        let ctx = egui::Context::default();
        let original = egui::TextureId::Managed(77);
        let enhanced = app.vector_zoom_cache.texture(
            &ctx,
            &app.doc,
            Some(original),
            app.zoom,
            crate::image_zoom::ImageFilter::from_settings(app.vector_zoom, app.vector_zoom_mode),
            crate::image_zoom::DisplayRevision::default(),
            None,
        );
        assert_ne!(enhanced, Some(original), "Vectorize uses its own texture");
        app.set_vector_zoom(true, crate::settings::VectorZoomMode::Smooth);
        assert_eq!(
            app.vector_zoom_mode,
            crate::settings::VectorZoomMode::Smooth
        );
        app.set_vector_zoom(false, crate::settings::VectorZoomMode::Smooth);
        assert!(!app.vector_zoom);
        let off = app.vector_zoom_cache.texture(
            &ctx,
            &app.doc,
            Some(original),
            app.zoom,
            crate::image_zoom::ImageFilter::from_settings(app.vector_zoom, app.vector_zoom_mode),
            crate::image_zoom::DisplayRevision::default(),
            None,
        );
        assert_eq!(off, Some(original), "Off keeps the original texture");
        assert_eq!(app.doc.composite(), before);
        assert_eq!(app.zoom, zoom);
        assert_eq!(app.offset, offset);
        assert_eq!(app.screen_to_doc_float(pointer), mapped);
    }

    #[test]
    fn live_effect_preview_updates_restores_and_applies_once() {
        // Throttle-Helfer: 30 fps (~50 ms).
        let now = std::time::Instant::now();
        assert!(!live_effect_preview_due(
            now,
            now + std::time::Duration::from_millis(49)
        ));
        assert!(live_effect_preview_due(
            now,
            now + LIVE_EFFECT_PREVIEW_INTERVAL
        ));

        let mut doc = Document::new(8, 8);
        doc.active_layer_mut().surface = Surface::new(8, 8, Rgba8::opaque(120, 120, 120));
        let mut app = EditorApp::test_new(doc);
        assert!(app.show_effect_preview);
        let base = app.doc.active_layer().surface.clone();
        let history_before = app.history.undo_len();

        let spec1 = EffectSpec::BrightnessContrast {
            brightness: 0.3,
            contrast: 1.0,
        };
        app.update_live_effect_preview(spec1);
        assert!(app.live_effect_preview.is_some());
        assert_ne!(
            app.doc.active_layer().surface,
            base,
            "live preview must change the canvas"
        );
        assert_eq!(app.history.undo_len(), history_before, "no history entry");
        assert!(!app.dirty, "preview must not count as save-diverged");
        assert!(app.gpu_dirty, "canvas must be recomposed");

        // Same spec: no further update.
        let surface_after_first = app.doc.active_layer().surface.clone();
        app.update_live_effect_preview(spec1);
        assert_eq!(app.doc.active_layer().surface, surface_after_first);

        // A different spec inside the throttle window is dropped.
        let spec2 = EffectSpec::BrightnessContrast {
            brightness: -0.4,
            contrast: 1.0,
        };
        app.update_live_effect_preview(spec2);
        assert_eq!(app.doc.active_layer().surface, surface_after_first);

        // After the wait the new spec is applied on the base.
        std::thread::sleep(std::time::Duration::from_millis(60));
        app.update_live_effect_preview(spec2);
        assert_ne!(app.doc.active_layer().surface, base);
        assert_ne!(app.doc.active_layer().surface, surface_after_first);
        assert_eq!(app.history.undo_len(), history_before);

        // Discard restores the base.
        app.discard_live_effect_preview();
        assert!(app.live_effect_preview.is_none());
        assert_eq!(app.doc.active_layer().surface, base);
        assert_eq!(app.history.undo_len(), history_before);

        // Explain hook: an open dialog + Escape/window-close restores.
        app.update_live_effect_preview(spec1);
        app.show_brightness_contrast = true;
        app.finish_live_effect_preview();
        assert!(app.live_effect_preview.is_some());
        app.show_brightness_contrast = false;
        app.finish_live_effect_preview();
        assert!(app.live_effect_preview.is_none());
        assert_eq!(app.doc.active_layer().surface, base);

        // Apply: drop the preview, then exactly one history step.
        app.update_live_effect_preview(spec1);
        app.apply_effect_to_active_layer(spec1);
        assert!(app.live_effect_preview.is_none());
        assert_eq!(app.history.undo_len(), history_before + 1);
        assert!(app.dirty);
        assert_ne!(app.doc.active_layer().surface, base);

        // Preview off: no live change.
        let mut app = EditorApp::test_new(Document::new(4, 4));
        app.show_effect_preview = false;
        let base = app.doc.active_layer().surface.clone();
        app.update_live_effect_preview(spec1);
        assert!(app.live_effect_preview.is_none());
        assert_eq!(app.doc.active_layer().surface, base);
    }
    #[test]
    fn paint_dotnet_shortcut_table_is_corrected_and_conflict_free() {
        // No duplicate combinations.
        let mut combos: Vec<&str> = PAINTNET_MENU_SHORTCUTS
            .iter()
            .map(|(combo, _)| *combo)
            .collect();
        combos.sort_unstable();
        let unique = combos.len();
        combos.dedup();
        assert_eq!(combos.len(), unique, "shortcut combinations must be unique");

        let action = |combo: &str| {
            PAINTNET_MENU_SHORTCUTS
                .iter()
                .find(|(keys, _)| *keys == combo)
                .map(|(_, action)| *action)
        };
        // Corrected rotation: Ctrl+H/Ctrl+G instead of flip.
        assert_eq!(action("Ctrl+H"), Some("Image 90° clockwise"));
        assert_eq!(action("Ctrl+G"), Some("Image 90° counterclockwise"));
        assert_eq!(
            action("Ctrl+Shift+H"),
            None,
            "Flip hat keinen Shortcut mehr"
        );
        // Anpassungen.
        assert_eq!(action("Ctrl+Shift+G"), Some("Black and white"));
        assert_eq!(action("Ctrl+Shift+T"), Some("Brightness/Contrast"));
        assert_eq!(action("Ctrl+Shift+U"), Some("Hue/Saturation"));
        assert_eq!(action("Ctrl+Shift+L"), Some("Auto-Level"));
        assert_eq!(action("Ctrl+Shift+M"), Some("Curves"));
        assert_eq!(action("Ctrl+Shift+P"), Some("Posterize"));
        assert_eq!(action("Ctrl+Shift+E"), Some("Sepia"));
        assert_eq!(action("Ctrl+P"), Some("Print"));
        assert_eq!(action("Ctrl+Shift+I"), Some("Invert colors"));
        assert_eq!(action("Ctrl+Alt+I"), Some("Invert alpha"));
        assert_eq!(action("Ctrl+L"), Some("Levels"));
        // Zoom/window/layers.
        assert_eq!(action("Ctrl+B"), Some("Zoom to window"));
        assert_eq!(action("Ctrl+Shift+B"), Some("Zoom to selection"));
        assert_eq!(action("F4"), Some("Layer Properties"));
        assert_eq!(action("Alt+X"), Some("Settings"));
        assert_eq!(action("Ctrl+,"), Some("Toggle active layer visibility"));
        assert_eq!(action("Ctrl+Alt+Shift+PgUp"), Some("Layer to top"));
        assert_eq!(action("Ctrl+Alt+Shift+PgDn"), Some("Layer to bottom"));
        assert_eq!(action("Ctrl+Shift+Delete"), Some("Delete layer"));
        assert_eq!(action("Ctrl+W"), Some("Close tab"));
        assert_eq!(action("Ctrl+Tab / Ctrl+PgDn"), Some("Next tab"));
        assert_eq!(
            action("Ctrl+Shift+Tab / Ctrl+Shift+PgUp"),
            Some("Previous tab")
        );
        assert_eq!(action("Ctrl+Alt+S"), Some("Save all tabs"));
        assert_eq!(action("Ctrl+Q"), Some("Beenden"));

        // Zoom window helper.
        let mut app = EditorApp::test_new(Document::new(8, 8));
        app.fit_pending = false;
        app.zoom_to_window();
        assert!(app.fit_pending);
        assert!(app.status.contains("Zoom to window"));

        // Unsupported list exactly: tabs, print, acquire, F5–F8, Alt menus.
        assert_eq!(UNSUPPORTED_HOTKEY_FEATURES.len(), 3);
        assert!(UNSUPPORTED_HOTKEY_FEATURES.contains(&"Tabs"));
        assert!(!UNSUPPORTED_HOTKEY_FEATURES.contains(&"F5–F8 (Panel-Toggles)"));
        assert!(!UNSUPPORTED_HOTKEY_FEATURES.contains(&"Print"));
    }
    #[test]
    fn panel_toggles_defaults_reset_and_persistence() {
        let mut app = EditorApp::test_new(Document::new(4, 4));
        for panel in PanelKind::ALL {
            assert!(app.panel_visible(panel), "Defaults: all panels visible");
        }

        // F5–F8 toggle (each false, then true again).
        for panel in PanelKind::ALL {
            app.toggle_panel(panel);
            assert!(!app.panel_visible(panel), "{panel:?} must be hidden");
        }
        assert!(!app.show_tools_panel);
        assert!(!app.show_history_panel);
        assert!(!app.show_layers_panel);
        assert!(!app.show_colors_panel);
        assert!(app.status.contains("hidden"));

        // Ctrl+Shift+F5–F8 reliably shows a panel.
        for panel in PanelKind::ALL {
            app.show_panel(panel);
            assert!(app.panel_visible(panel), "{panel:?} must be visible");
        }

        // Persistence: flags land in settings and survive a roundtrip.
        app.toggle_panel(PanelKind::History);
        app.toggle_panel(PanelKind::Colors);
        let settings = app.current_settings();
        assert!(!settings.show_history_panel);
        assert!(!settings.show_colors_panel);
        assert!(settings.show_tools_panel);
        assert!(settings.show_layers_panel);
        let json = serde_json::to_vec(&settings).expect("json");
        let loaded: crate::settings::PersistedSettings =
            serde_json::from_slice(&json).expect("parse");
        assert!(!loaded.show_history_panel);
        assert!(!loaded.show_colors_panel);

        // The table contains F5–F8 toggles and the unsupported list without F5–F8.
        assert!(
            PAINTNET_MENU_SHORTCUTS
                .iter()
                .any(|(keys, _)| *keys == "F5")
        );
        assert!(
            PAINTNET_MENU_SHORTCUTS
                .iter()
                .any(|(keys, _)| *keys == "Ctrl+Shift+F8")
        );
        assert!(!UNSUPPORTED_HOTKEY_FEATURES.contains(&"F5–F8 (Panel-Toggles)"));
    }
    #[test]
    fn window_menu_toggles_settings_panel_and_all_panels() {
        let mut app = EditorApp::test_new(Document::new(4, 4));
        assert!(app.show_side_panel);
        for panel in PanelKind::ALL {
            assert!(app.panel_visible(panel));
        }

        app.toggle_side_panel();
        assert!(!app.show_side_panel);
        assert!(app.status.contains("Settings panel"));
        assert!(app.status.contains("hidden"));
        app.set_side_panel_visible(true);
        assert!(app.show_side_panel);
        assert!(app.status.contains("visible"));

        app.set_all_panels_visible(false);
        for panel in PanelKind::ALL {
            assert!(!app.panel_visible(panel));
        }
        assert!(!app.show_side_panel);
        let hidden = app.current_settings();
        assert!(!hidden.show_tools_panel);
        assert!(!hidden.show_history_panel);
        assert!(!hidden.show_layers_panel);
        assert!(!hidden.show_colors_panel);
        assert!(!hidden.show_side_panel);
        let json = serde_json::to_vec(&hidden).expect("json");
        let loaded: crate::settings::PersistedSettings =
            serde_json::from_slice(&json).expect("parse");
        assert!(!loaded.show_side_panel);
        assert!(!loaded.show_tools_panel);

        app.set_all_panels_visible(true);
        for panel in PanelKind::ALL {
            assert!(app.panel_visible(panel));
        }
        assert!(app.show_side_panel);
        let shown = app.current_settings();
        assert!(shown.show_side_panel);
        assert!(shown.show_colors_panel);

        let action = |combo: &str| {
            PAINTNET_MENU_SHORTCUTS
                .iter()
                .find(|(keys, _)| *keys == combo)
                .map(|(_, action)| *action)
        };
        assert_eq!(action("F9"), Some("Toggle settings panel"));
        assert_eq!(action("Ctrl+Shift+F9"), Some("Show settings panel"));
        assert_eq!(action("Alt+X"), Some("Settings"));
        assert_ne!(action("F9"), action("Alt+X"));
    }

    #[test]
    fn floating_design_and_panel_geometry_flow_into_current_settings() {
        let mut app = EditorApp::test_new(Document::new(4, 4));
        app.set_window_design(crate::settings::WindowDesign::Floating);
        let rect = crate::settings::PanelWindowRect::new(40.0, 60.0, 280.0, 360.0);
        app.set_panel_rect(PanelKind::Tools, rect);
        let settings = app.current_settings();
        assert_eq!(
            settings.window_design,
            crate::settings::WindowDesign::Floating
        );
        assert_eq!(settings.panel_geometry[PanelKind::Tools as usize], rect);
        assert!(app.settings_dirty);
        assert!(app.window_design.uses_floating_panels());

        app.set_window_design(crate::settings::WindowDesign::Radial);
        assert!(app.status.contains("Window design: Radial"));
        assert_eq!(
            app.radial_pages, [0; 5],
            "choosing Radial must not auto-open anything"
        );
        let radial = app.current_settings();
        assert_eq!(radial.window_design, crate::settings::WindowDesign::Radial);
        assert!(app.window_design.uses_floating_panels());
        let json = serde_json::to_vec(&radial).expect("json");
        let loaded: crate::settings::PersistedSettings =
            serde_json::from_slice(&json).expect("parse");
        assert_eq!(loaded.window_design, crate::settings::WindowDesign::Radial);
        assert_eq!(loaded.panel_geometry[PanelKind::Tools as usize], rect);
        app.set_window_design(crate::settings::WindowDesign::Docked);
        assert!(!app.window_design.uses_floating_panels());

        app.settings_dirty = false;
        app.set_panel_rect(PanelKind::Tools, rect);
        assert!(!app.settings_dirty, "identical geometry is a no-op");
    }

    #[test]
    fn radial_settings_are_live_coherent_and_resettable() {
        let mut app = EditorApp::test_new(Document::new(4, 4));
        app.set_radial_outer_radius(200.0);
        assert_eq!(app.radial_outer_radius, 200.0);
        assert!(
            app.panel_geometry
                .iter()
                .all(|rect| rect.width == 432.0 && rect.height == 432.0)
        );
        app.set_radial_click_button(crate::settings::RadialClickButton::Right);
        app.set_radial_palette(vec![Rgba8::RED, Rgba8::RED, Rgba8::BLUE]);
        assert_eq!(
            app.effective_radial_palette(),
            vec![Rgba8::RED, Rgba8::BLUE]
        );
        let saved = app.current_settings();
        assert_eq!(
            saved.radial_click_button,
            crate::settings::RadialClickButton::Right
        );
        assert_eq!(saved.radial_palette, Some(vec![[255, 0, 0], [0, 0, 255]]));

        app.reset_radial_settings();
        assert_eq!(
            app.radial_outer_radius,
            crate::settings::DEFAULT_RADIAL_OUTER_RADIUS
        );
        assert_eq!(
            app.radial_click_button,
            crate::settings::RadialClickButton::Left
        );
        assert!(app.radial_palette.is_none());
        assert_eq!(app.effective_radial_palette(), crate::color_ui::PALETTE);
    }

    #[test]
    fn brush_presets_apply_and_custom_presets_are_saved() {
        let mut app = EditorApp::test_new(Document::new(4, 4));
        app.apply_brush_preset(2);
        assert!(app.brush.airbrush);
        assert_eq!(app.brush_preset_name, "Airbrush");
        app.brush.radius = 17.0;
        app.brush_preset_name = "Mine".to_owned();
        app.save_brush_preset();
        assert!(
            app.current_settings()
                .brush_presets
                .iter()
                .any(|preset| preset.name == "Mine" && preset.radius == 17.0)
        );
        app.save_brush_preset();
        assert_eq!(
            app.brush_presets
                .iter()
                .filter(|preset| preset.name == "Mine")
                .count(),
            1
        );
    }

    fn ctrl_v(app: &mut EditorApp) {
        let ctx = egui::Context::default();
        let ctrl = egui::Modifiers {
            command: true,
            ctrl: true,
            ..Default::default()
        };
        let release = egui::Event::Key {
            key: egui::Key::V,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: ctrl,
        };
        let _ = ctx.run(
            egui::RawInput {
                modifiers: ctrl,
                events: vec![release],
                ..Default::default()
            },
            |ctx| app.handle_shortcuts(ctx),
        );
    }

    #[test]
    fn plus_tab_uses_clipboard_image_size_without_pasting_pixels() {
        let mut app = EditorApp::test_new(Document::new(4, 4));
        app.dirty = true;
        app.new_empty_tab();
        assert_eq!((app.doc.width(), app.doc.height()), (1280, 800));
        assert!(
            app.doc
                .active_layer()
                .surface
                .pixels()
                .iter()
                .all(|pixel| *pixel == Rgba8::WHITE)
        );

        app.switch_session(0);
        let image = crate::clipboard::ClipboardImage::new(5, 3, vec![9; 5 * 3 * 4]).expect("image");
        app.copied_from = crate::clipboard::ClipboardCopy::new(image, None);
        app.new_empty_tab();
        assert_eq!((app.doc.width(), app.doc.height()), (5, 3));
        assert_eq!(app.doc.name, "Unnamed");
        assert!(
            app.doc
                .active_layer()
                .surface
                .pixels()
                .iter()
                .all(|pixel| *pixel == Rgba8::WHITE)
        );
        assert!(app.paste_transform.is_none());
        assert!(app.status.contains("clipboard size"), "{}", app.status);
    }

    #[test]
    fn uncommitted_ctrl_v_survives_tab_switch_without_erasing_background() {
        let mut app = EditorApp::test_new(Document::new(8, 6));
        app.doc.name = "Source".to_owned();
        for y in 0..6 {
            for x in 0..8 {
                app.doc.active_layer_mut().surface.set(
                    Point::new(x, y),
                    Rgba8::new((x * 20) as u8, (y * 30) as u8, 40, 255),
                );
            }
        }
        let background = app.doc.active_layer().surface.clone();
        app.dirty = true;
        app.new_empty_tab();
        app.doc.name = "Other".to_owned();
        app.switch_session(0);

        let mut bytes = vec![0u8; 2 * 2 * 4];
        bytes[0..4].copy_from_slice(&[255, 0, 0, 0]);
        bytes[4..8].copy_from_slice(&[255, 0, 0, 255]);
        bytes[8..12].copy_from_slice(&[0, 255, 0, 128]);
        bytes[12..16].copy_from_slice(&[0, 0, 255, 255]);
        let image = crate::clipboard::ClipboardImage::new(2, 2, bytes).expect("image");
        app.stage_clipboard_image(image);
        ctrl_v(&mut app);
        assert!(
            app.paste_transform.is_some(),
            "Ctrl+V must start a floating paste: {}",
            app.status
        );
        assert!(app.doc.selection().is_some());
        let undo_len = app.history.undo_len();
        assert_eq!(undo_len, 1);
        let outside = Point::new(7, 5);
        assert_eq!(
            app.doc.active_layer().surface.get(outside),
            background.get(outside)
        );

        app.move_paste_by(1.0, 1.0);
        app.switch_session(1);
        assert!(app.paste_transform.is_none());
        assert_eq!(app.doc.name, "Other");
        app.switch_session(0);
        assert_eq!(app.doc.name, "Source");
        assert!(
            app.paste_transform.is_some(),
            "returning must restore the uncommitted paste"
        );
        assert!(app.doc.selection().is_some(), "paste stays marked");
        assert_eq!(app.history.undo_len(), undo_len);
        assert_eq!(
            app.doc.active_layer().surface.get(outside),
            background.get(outside),
            "tab switch must not erase the original layer"
        );
        assert_eq!(
            app.doc.active_layer().surface.get(Point::ZERO),
            background.get(Point::ZERO),
            "a transparent pasted pixel must not punch out the background"
        );

        app.undo();
        assert!(app.paste_transform.is_none());
        assert_eq!(app.doc.active_layer().surface.pixels(), background.pixels());
        assert_eq!(app.history.undo_len(), 0);
    }

    #[test]
    fn sessions_stash_load_and_keep_separate_history() {
        let mut app = EditorApp::test_new(Document::new(4, 4));
        assert_eq!(app.sessions.len(), 1);
        assert_eq!(app.active_session, 0);

        // Session A gets a history entry and its own name.
        app.doc.name = "A".to_owned();
        app.record_before_labeled("A1");
        app.doc
            .active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::opaque(10, 0, 0));
        let zoom_a = app.zoom;

        // New tab (the active session is no longer unused → a new tab).
        app.new_empty_tab();
        assert_eq!(app.sessions.len(), 2);
        assert_eq!(app.active_session, 1);
        assert_eq!(app.doc.name, "Unnamed");
        assert_eq!(app.history.undo_len(), 0);
        app.doc.name = "B".to_owned();
        app.record_before_labeled("B1");
        let _ = app.doc.add_layer("B layer");

        // Back to A: document + history separate, zoom/offset loaded.
        app.switch_session(0);
        assert_eq!(app.doc.name, "A");
        assert_eq!(app.history.undo_len(), 1);
        assert_eq!(app.history.undo_label(), Some("A1"));
        assert!((app.zoom - zoom_a).abs() < 1e-6);
        assert!(app.gpu_dirty);

        // Undo in A does not change B.
        app.undo();
        app.switch_session(1);
        assert_eq!(app.doc.name, "B");
        assert_eq!(app.doc.total_layer_count(), 2);
        assert_eq!(app.history.undo_len(), 1);
        assert_eq!(app.history.undo_label(), Some("B1"));
    }

    #[test]
    fn sessions_new_open_close_and_last_tab() {
        // An unused empty session is replaced by “New”.
        let mut app = EditorApp::test_new(Document::new(4, 4));
        app.new_empty_tab();
        assert_eq!(app.sessions.len(), 1);

        // A used session is kept when opening new.
        app.record_before_labeled("X");
        app.new_empty_tab();
        assert_eq!(app.sessions.len(), 2);

        // A dirty tab closes only via a prompt.
        app.dirty = true;
        app.close_session(1);
        assert_eq!(app.sessions.len(), 2);
        assert!(matches!(app.pending, Some(PendingAction::CloseTab(1))));
        app.pending = None;

        // A non-dirty tab closes directly.
        app.dirty = false;
        app.remove_session(1);
        assert_eq!(app.sessions.len(), 1);
        assert_eq!(app.active_session, 0);

        // Closing the last tab → a new empty document.
        app.remove_session(0);
        assert_eq!(app.sessions.len(), 1);
        assert_eq!(app.active_session, 0);
        assert_eq!(app.doc.name, "Unnamed");
        assert_eq!(app.history.undo_len(), 0);

        // any_dirty_session considers stashed tabs.
        app.record_before_labeled("Y");
        app.new_empty_tab();
        app.dirty = true;
        assert!(app.any_dirty_session());
    }

    #[test]
    fn session_save_updates_name_path_and_dirty() {
        let mut app = EditorApp::test_new(Document::new(4, 4));
        app.record_before_labeled("Change");
        app.dirty = true;
        let dir = std::env::temp_dir().join(format!("vpaint-tab-save-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let path = dir.join("tab.doc.png");
        app.save_to(&path);
        assert!(app.error.is_none(), "Error: {:?}", app.error);
        assert!(!app.dirty);
        assert_eq!(app.path.as_deref(), Some(path.as_path()));
        assert_eq!(app.doc.name, "tab.doc");
        let session = &app.sessions[app.active_session];
        assert_eq!(session.path.as_deref(), Some(path.as_path()));
        assert_eq!(session.name, "tab.doc");
        assert!(!session.dirty);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn print_dialog_defaults_commands_and_temp_paths() {
        // Defaults: A4 / 18 pt / 1 copy.
        let defaults = PrintDialogState::default();
        assert_eq!(defaults.page, vpaint_io::PdfPageSize::A4);
        assert_eq!(defaults.margin, DEFAULT_PRINT_MARGIN_PT);
        assert_eq!(defaults.copies, 1);

        // Sanitizing: margin 0..=100 (NaN -> default), copies 1..=99.
        let clamped = PrintDialogState {
            page: vpaint_io::PdfPageSize::Letter,
            margin: 999.0,
            copies: 0,
        }
        .sanitized();
        assert_eq!(clamped.margin, MAX_PRINT_MARGIN_PT);
        assert_eq!(clamped.copies, MIN_PRINT_COPIES);
        let nan = PrintDialogState {
            margin: f32::NAN,
            copies: 500,
            ..PrintDialogState::default()
        }
        .sanitized();
        assert_eq!(nan.margin, DEFAULT_PRINT_MARGIN_PT);
        assert_eq!(nan.copies, MAX_PRINT_COPIES);
        assert_eq!(sanitize_print_margin(-5.0), MIN_PRINT_MARGIN_PT);

        // lp command: separate arguments, no shell.
        let pdf = std::path::PathBuf::from("/tmp/my image.pdf");
        let (program, args) = print_command(3, &pdf);
        assert_eq!(program, "lp");
        assert_eq!(args, vec!["-n", "3", "/tmp/my image.pdf"]);
        let (program, args) = print_command(0, &pdf);
        assert_eq!(program, "lp");
        assert_eq!(args[1], "1", "copies are clamped");
        assert!(
            !args
                .iter()
                .any(|arg| arg.contains("-c") || arg.contains(';'))
        );

        // Preview command.
        let (program, args) = preview_command(&pdf);
        assert_eq!(program, "xdg-open");
        assert_eq!(args, vec!["/tmp/my image.pdf"]);

        // Unique temp path in the temp directory.
        let path = unique_temp_pdf_path();
        assert_eq!(path.parent(), Some(std::env::temp_dir().as_path()));
        assert!(path.to_string_lossy().contains("vpaint-print"));
        assert_eq!(path.extension().and_then(|ext| ext.to_str()), Some("pdf"));

        // Opening the dialog sets the defaults.
        let mut app = EditorApp::test_new(Document::new(4, 4));
        app.open_print_dialog();
        assert!(app.show_print_dialog);
        assert_eq!(app.print_state, PrintDialogState::default());
    }
    #[test]
    fn curve_tool_mapping_bend_sanitizing_and_preview() {
        // The O group contains CurveShape; the table entry stays LineShape.
        assert_eq!(tool_key_char(egui::Key::O), Some('o'));
        assert_eq!(Tool::from_shortcut('o'), Some(Tool::LineShape));
        assert!(Tool::CurveShape.is_shape());
        assert!(!Tool::CurveShape.is_paint());
        assert_eq!(Tool::CurveShape.shortcut(), Some('o'));
        assert_eq!(Tool::CurveShape.label(), "Curve");
        assert_eq!(Tool::COUNT, 33);
        assert_eq!(Tool::from_shortcut('c'), Some(Tool::Crop));
        assert_eq!(Tool::from_shortcut('n'), Some(Tool::Smudge));
        assert_eq!(tool_key_char(egui::Key::C), Some('c'));
        assert_eq!(tool_key_char(egui::Key::Q), Some('q'));

        // Bend: NaN -> 0, clamp ±2.
        assert_eq!(sanitize_curve_bend(f32::NAN), 0.0);
        assert_eq!(sanitize_curve_bend(99.0), 2.0);
        assert_eq!(sanitize_curve_bend(-99.0), -2.0);
        assert_eq!(sanitize_curve_bend(0.75), 0.75);

        // Control point: midpoint + normal; bend 0 = straight.
        let (cx, cy) = curve_control_point(Point::new(0, 0), Point::new(10, 0), 0.0);
        assert!((cx - 5.0).abs() < 1e-5 && cy.abs() < 1e-5);
        let (cx, cy) = curve_control_point(Point::new(0, 0), Point::new(10, 0), 1.0);
        assert!((cx - 5.0).abs() < 1e-5);
        assert!(
            cy > 0.0,
            "positive curvature toward the positive normal side"
        );
        let (cx0, cy0) = curve_control_point(Point::new(7, 7), Point::new(7, 7), 1.5);
        assert_eq!((cx0, cy0), (7.0, 7.0));

        // Preview polyline: includes endpoints, at least 16 segments, bend 0 is straight.
        let points = curve_preview_points(Point::new(0, 0), Point::new(20, 0), 0.0);
        assert!(points.len() >= 17);
        assert_eq!(points.first(), Some(&Point::new(0, 0)));
        assert_eq!(points.last(), Some(&Point::new(20, 0)));
        assert!(points.iter().all(|point| point.y == 0));
        let bent = curve_preview_points(Point::new(0, 0), Point::new(20, 0), 1.0);
        assert!(bent.iter().any(|point| point.y > 0));
    }
    #[test]
    fn text_params_family_default_and_sanitize() {
        let defaults = TextParams::default();
        assert_eq!(defaults.family, crate::text::default_family());
        assert_eq!(defaults.family, "DejaVu Sans");
        let empty = TextParams {
            family: "  ".to_owned(),
            size: f32::NAN,
            ..TextParams::default()
        }
        .sanitized();
        assert_eq!(empty.family, "DejaVu Sans");
        let trimmed = TextParams {
            family: "  Liberation Sans  ".to_owned(),
            ..TextParams::default()
        }
        .sanitized();
        assert_eq!(trimmed.family, "Liberation Sans");
    }
    #[test]
    fn tab_navigation_wraps_and_selects_by_number() {
        let mut app = EditorApp::test_new(Document::new(4, 4));
        app.record_before_labeled("A");
        app.new_empty_tab();
        app.record_before_labeled("B");
        app.new_empty_tab();
        assert_eq!(app.sessions.len(), 3);
        assert_eq!(app.active_session, 2);

        // Ctrl+Tab: Wrap zu Tab 0.
        app.select_next_tab();
        assert_eq!(app.active_session, 0);
        // Ctrl+Shift+Tab: wrap to the last tab.
        app.select_previous_tab();
        assert_eq!(app.active_session, 2);
        // Ctrl+1..8 (1-based) and Ctrl+9 (last).
        app.select_tab_number(1);
        assert_eq!(app.active_session, 0);
        app.select_tab_number(2);
        assert_eq!(app.active_session, 1);
        app.select_tab_number(9);
        assert_eq!(app.active_session, 2);
        app.select_tab_number(99);
        assert_eq!(app.active_session, 2);
        app.select_tab_number(0);
        assert_eq!(app.active_session, 2);

        // A single tab: no change, no panic.
        let mut single = EditorApp::test_new(Document::new(4, 4));
        single.select_next_tab();
        single.select_previous_tab();
        assert_eq!(single.active_session, 0);
    }

    #[test]
    fn save_all_saves_pathed_dirty_tabs_and_collects_errors() {
        let dir = std::env::temp_dir().join(format!("vpaint-save-all-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let good_path = dir.join("good.vpaint");
        let bad_path = dir.join("fehlt").join("kaputt.vpaint");

        let mut app = EditorApp::test_new(Document::new(3, 3));
        app.open_document_in_tab(
            Document::new(3, 3),
            Some(good_path.clone()),
            "good".to_owned(),
        );
        app.dirty = true;
        app.new_empty_tab();
        app.dirty = true; // unnamed, unsaved tab
        app.open_document_in_tab(
            Document::new(3, 3),
            Some(bad_path.clone()),
            "bad".to_owned(),
        );
        app.dirty = true;
        app.record_before_labeled("C");
        let history_before = app.history.undo_len();

        app.save_all();
        assert!(good_path.is_file(), "tab with path must be saved");
        assert!(!app.sessions[0].dirty);
        assert_eq!(app.sessions[0].name, "good");
        assert!(app.sessions[1].dirty, "unnamed tab stays unsaved");
        assert!(app.sessions[2].dirty, "failed tab stays dirty");
        assert!(app.status.contains("1 saved"), "{}", app.status);
        assert!(app.status.contains("1 unnamed"));
        assert!(app.status.contains("1 errors"));
        assert!(app.error.is_some());
        assert!(
            app.error
                .as_deref()
                .unwrap_or_default()
                .contains("kaputt.vpaint")
        );
        assert_eq!(app.history.undo_len(), history_before, "no history change");
        assert_eq!(app.active_session, 2);

        // All clean: 0/0/0.
        app.dirty = false;
        for session in &mut app.sessions {
            session.dirty = false;
        }
        app.save_all();
        assert!(app.status.contains("0 saved"));
        assert!(app.status.contains("0 unnamed"));
        assert!(app.status.contains("0 errors"));
        assert!(app.error.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn selection_transform_dialog_state_defaults_clamps_identity() {
        let defaults = SelectionTransformDialogState::default();
        assert_eq!(defaults.scale_x_percent, 100.0);
        assert_eq!(defaults.scale_y_percent, 100.0);
        assert_eq!(defaults.angle_degrees, 0.0);
        assert!(defaults.is_identity());

        let clamped = SelectionTransformDialogState {
            scale_x_percent: 9999.0,
            scale_y_percent: 1.0,
            angle_degrees: 999.0,
        }
        .sanitized();
        assert_eq!(clamped.scale_x_percent, SELECTION_TRANSFORM_MAX_PERCENT);
        assert_eq!(clamped.scale_y_percent, SELECTION_TRANSFORM_MIN_PERCENT);
        assert_eq!(clamped.angle_degrees, SELECTION_TRANSFORM_MAX_ANGLE);

        let nan = SelectionTransformDialogState {
            scale_x_percent: f32::NAN,
            scale_y_percent: f32::NAN,
            angle_degrees: f32::NAN,
        }
        .sanitized();
        assert_eq!(nan.scale_x_percent, 100.0);
        assert_eq!(nan.scale_y_percent, 100.0);
        assert_eq!(nan.angle_degrees, 0.0);
        assert!(nan.is_identity());

        assert!(
            !SelectionTransformDialogState {
                scale_x_percent: 200.0,
                ..SelectionTransformDialogState::default()
            }
            .is_identity()
        );
        assert!(
            !SelectionTransformDialogState {
                angle_degrees: 90.0,
                ..SelectionTransformDialogState::default()
            }
            .is_identity()
        );
        // 0° is identity (the slider is limited to −180..180°).
    }
    #[test]
    fn theme_defaults_visuals_toggle_and_settings_roundtrip() {
        let ctx = egui::Context::default();
        let mut app = EditorApp::test_new(Document::new(4, 4));
        assert_eq!(
            app.theme,
            crate::settings::Theme::Sakura,
            "default is Sakura"
        );
        assert_eq!(
            crate::settings::Theme::default(),
            crate::settings::Theme::Sakura
        );

        app.apply_theme(&ctx);
        assert!(!ctx.style().visuals.dark_mode, "Sakura-Visuals");
        app.theme = crate::settings::Theme::Light;
        app.apply_theme(&ctx);
        assert!(!ctx.style().visuals.dark_mode, "Light-Visuals");
        app.theme = crate::settings::Theme::Dark;
        app.apply_theme(&ctx);
        assert!(ctx.style().visuals.dark_mode);

        // The theme lands in settings, but changes neither the document nor history.
        let history_before = app.history.undo_len();
        app.theme = crate::settings::Theme::Light;
        assert_eq!(app.current_settings().theme, crate::settings::Theme::Light);
        assert_eq!(app.history.undo_len(), history_before);
        assert!(!app.dirty);
        assert_eq!(
            crate::settings::Theme::ALL
                .iter()
                .map(|theme| theme.label())
                .collect::<Vec<_>>(),
            vec!["Sakura", "Dark", "Light"]
        );

        // Starting values from settings (Light).
        let settings = crate::settings::PersistedSettings {
            theme: crate::settings::Theme::Light,
            ..crate::settings::PersistedSettings::default()
        };
        let ctx = egui::Context::default();
        let app = EditorApp::from_loaded(
            Document::new(4, 4),
            GpuBridge::test_stub(),
            None,
            None,
            "Test".to_owned(),
            None,
            settings,
            &ctx,
        );
        assert_eq!(app.theme, crate::settings::Theme::Light);
    }
}
