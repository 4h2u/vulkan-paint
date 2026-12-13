//! Anwendungszustand des Editors und eframe-Integration.

use std::path::PathBuf;

use eframe::egui;
use vpaint_core::{
    CanvasAnchor, Document, History, Point, Rgba8, SelectionCombineMode, ShapeStyle, Surface, Tool,
    brush::{BrushKind, BrushSettings},
    surface::ResampleFilter,
};

use crate::{
    actions,
    effects::{
        BlurParams, BrightnessContrastParams, EdgeDetectParams, EmbossParams, LevelsParams,
        NoiseParams, PixelateParams, PosterizeParams, SharpenParams, ThresholdParams,
    },
    gpu::GpuBridge,
    selection_ui::DEFAULT_FEATHER_RADIUS,
};

pub(crate) const MIN_ZOOM: f32 = 0.05;
pub(crate) const MAX_ZOOM: f32 = 32.0;
pub(crate) const HISTORY_LIMIT: usize = 64;

/// Einfacher Datei-Dialog ohne native Dateiauswahl (kein `rfd`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileDialog {
    Open,
    SaveAs,
    Export,
}

impl FileDialog {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Open => "Datei öffnen",
            Self::SaveAs => "Speichern unter",
            Self::Export => "Als Bild exportieren",
        }
    }

    pub(crate) fn hint(self) -> &'static str {
        match self {
            Self::Open => "Pfad zu .png/.jpg/.jpeg/.webp/.bmp/.gif oder .vpaint (Enter = öffnen)",
            Self::SaveAs => {
                ".vpaint speichert das Projekt (Layer), andere Endungen exportieren ein Bild (Enter = speichern)"
            }
            Self::Export => "Zielpfad für ein Bild, Standardendung .png (Enter = exportieren)",
        }
    }
}

/// Aktion, die wegen ungespeicherter Änderungen noch bestätigt werden muss.
#[derive(Clone, Debug)]
pub(crate) enum PendingAction {
    New,
    Open(PathBuf),
    Quit,
}

/// Laufender Pinselstrich.
pub(crate) struct Stroke {
    pub(crate) last: Point,
    pub(crate) kind: BrushKind,
    pub(crate) color: Rgba8,
}

/// Laufende Drag-Operation auf dem Canvas.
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
        layer: usize,
        base: Surface,
        recorded: bool,
    },
    Shape {
        start: Point,
        current: Point,
    },
}

/// Parameter des Text-Dialogs; Rasterisierung siehe [`crate::text`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextParams {
    pub(crate) text: String,
    pub(crate) size: f32,
    pub(crate) color: Rgba8,
}

impl Default for TextParams {
    fn default() -> Self {
        Self {
            text: String::new(),
            size: 32.0,
            color: Rgba8::WHITE,
        }
    }
}

impl TextParams {
    /// Klemmt die Größe in den unterstützten Bereich, ersetzt NaN.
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
        }
    }
}

/// Zustand des Dialogs „Bild skalieren…“.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ResizeDialogState {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) keep_aspect: bool,
    pub(crate) filter: ResampleFilter,
    /// Breite/Höhe beim Öffnen des Dialogs; Basis für den Seitenverhältnis-Lock.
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
            aspect: width as f32 / height as f32,
        }
    }

    /// Gültige Bildkante: 1..=`vpaint_io::MAX_IMAGE_DIMENSION`.
    pub(crate) fn clamp_dimension(value: u32) -> u32 {
        value.clamp(1, vpaint_io::MAX_IMAGE_DIMENSION)
    }

    /// Breite setzen; bei aktivem Lock wird die Höhe aus dem Seitenverhältnis
    /// nachgezogen.
    pub(crate) fn width_changed(&mut self, width: u32) {
        self.width = Self::clamp_dimension(width);
        if self.keep_aspect {
            let height = (self.width as f32 / self.aspect).round().max(1.0) as u32;
            self.height = Self::clamp_dimension(height);
        }
    }

    /// Höhe setzen; bei aktivem Lock wird die Breite nachgezogen.
    pub(crate) fn height_changed(&mut self, height: u32) {
        self.height = Self::clamp_dimension(height);
        if self.keep_aspect {
            let width = (self.height as f32 * self.aspect).round().max(1.0) as u32;
            self.width = Self::clamp_dimension(width);
        }
    }

    /// Seitenverhältnis-Lock umschalten; beim Einschalten wird die aktuelle
    /// Breite beibehalten und die Höhe angepasst.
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

    pub(crate) fn request(&self) -> Option<(u32, u32, ResampleFilter)> {
        self.is_valid()
            .then_some((self.width, self.height, self.filter))
    }
}

/// Prüft, ob Merge Down für `index` möglich ist.
///
/// `None` = möglich. `Some(grund)` = nicht möglich, weil
///
/// * die aktive Ebene die unterste ist (bzw. der Index ungültig ist), oder
/// * obere und untere Ebene eine unterschiedliche Sichtbarkeit haben — dann
///   liefert `Document::merge_down` `false`, weil eine gemergte Ebene nur ein
///   `visible`-Flag hat (WYSIWYG).
///
/// `visibility[i]` ist das `visible`-Flag von Ebene `i` (Index 0 = unterste).
pub(crate) fn merge_down_block_reason(index: usize, visibility: &[bool]) -> Option<&'static str> {
    if index == 0 || index >= visibility.len() {
        return Some("die aktive Ebene ist die unterste");
    }
    if visibility[index] != visibility[index - 1] {
        return Some("obere und untere Ebene haben unterschiedliche Sichtbarkeit");
    }
    None
}

/// Werkzeug per Tastenkürzel (B/E/M/F/I/W).
pub(crate) fn tool_from_key(key: egui::Key) -> Option<Tool> {
    match key {
        egui::Key::B => Some(Tool::Brush),
        egui::Key::E => Some(Tool::Eraser),
        egui::Key::M => Some(Tool::Move),
        egui::Key::F => Some(Tool::Fill),
        egui::Key::I => Some(Tool::Eyedropper),
        egui::Key::W => Some(Tool::MagicWand),
        egui::Key::U => Some(Tool::RectangleShape),
        egui::Key::O => Some(Tool::EllipseShape),
        egui::Key::L => Some(Tool::LineShape),
        egui::Key::T => Some(Tool::Text),
        _ => None,
    }
}

/// Deutscher Anzeigename einer Form-Option (für Statusmeldungen).
pub(crate) fn shape_style_label(style: ShapeStyle) -> &'static str {
    match style {
        ShapeStyle::Filled => "gefüllt",
        ShapeStyle::Outline => "Kontur",
    }
}

// ------------------------------------------------- Canvas-Größe / Rotation

/// 3×3-Raster der Canvas-Anker (Zeile × Spalte) für den Dialog.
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

/// Index im 3×3-Raster (`row * 3 + col`), falls der Anchor enthalten ist.
#[cfg(test)]
pub(crate) fn canvas_anchor_grid_index(anchor: CanvasAnchor) -> Option<usize> {
    CANVAS_ANCHOR_GRID
        .iter()
        .flatten()
        .position(|candidate| *candidate == anchor)
}

/// Deutscher Anzeigename eines Canvas-Ankers.
pub(crate) fn canvas_anchor_label(anchor: CanvasAnchor) -> &'static str {
    match anchor {
        CanvasAnchor::TopLeft => "Oben links",
        CanvasAnchor::Top => "Oben",
        CanvasAnchor::TopRight => "Oben rechts",
        CanvasAnchor::Left => "Links",
        CanvasAnchor::Center => "Mitte",
        CanvasAnchor::Right => "Rechts",
        CanvasAnchor::BottomLeft => "Unten links",
        CanvasAnchor::Bottom => "Unten",
        CanvasAnchor::BottomRight => "Unten rechts",
    }
}

/// Zustand des Dialogs „Canvas-Größe…“.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CanvasSizeDialogState {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) anchor: CanvasAnchor,
}

impl CanvasSizeDialogState {
    pub(crate) fn new(width: u32, height: u32) -> Self {
        Self {
            width: Self::clamp_dimension(width),
            height: Self::clamp_dimension(height),
            anchor: CanvasAnchor::Center,
        }
    }

    pub(crate) fn clamp_dimension(value: u32) -> u32 {
        value.clamp(1, vpaint_io::MAX_IMAGE_DIMENSION)
    }

    pub(crate) fn is_valid(&self) -> bool {
        let max = vpaint_io::MAX_IMAGE_DIMENSION;
        (1..=max).contains(&self.width) && (1..=max).contains(&self.height)
    }

    pub(crate) fn request(&self) -> Option<(u32, u32, CanvasAnchor)> {
        self.is_valid()
            .then_some((self.width, self.height, self.anchor))
    }
}

/// Winkel auf `-180..=180` klemmen, auf 0,1° runden; NaN/Inf -> 0.
pub(crate) fn sanitize_rotation_degrees(degrees: f32) -> f32 {
    if degrees.is_finite() {
        (degrees.clamp(-180.0, 180.0) * 10.0).round() / 10.0
    } else {
        0.0
    }
}

/// `0°` (nach Rundung) ist ein No-op: kein Undo-Schritt.
pub(crate) fn rotation_is_noop(degrees: f32) -> bool {
    sanitize_rotation_degrees(degrees).abs() < 0.05
}

pub(crate) struct EditorApp {
    pub(crate) doc: Document,
    pub(crate) history: History,
    pub(crate) gpu: GpuBridge,
    pub(crate) texture_id: Option<egui::TextureId>,

    pub(crate) tool: Tool,
    pub(crate) brush: BrushSettings,
    pub(crate) color: Rgba8,
    pub(crate) color2: Rgba8,

    /// Form-Optionen für Rechteck/Ellipse/Linie.
    pub(crate) shape_style: ShapeStyle,
    pub(crate) shape_stroke_width: f32,
    /// Text-Werkzeug: Dialog, Parameter und Klickposition.
    pub(crate) show_text_dialog: bool,
    pub(crate) text_params: TextParams,
    pub(crate) text_position: Point,

    pub(crate) zoom: f32,
    /// Bildschirmoffset der Dokument-Origin relativ zu `canvas_rect.min`.
    pub(crate) offset: egui::Vec2,
    pub(crate) canvas_rect: egui::Rect,
    pub(crate) fit_pending: bool,

    pub(crate) dirty: bool,
    pub(crate) gpu_dirty: bool,
    pub(crate) path: Option<PathBuf>,

    pub(crate) stroke: Option<Stroke>,
    pub(crate) drag: Option<DragState>,
    pub(crate) cursor_doc: Option<Point>,

    pub(crate) status: String,
    pub(crate) error: Option<String>,

    pub(crate) dialog: Option<FileDialog>,
    pub(crate) path_input: String,
    pub(crate) new_width: u32,
    pub(crate) new_height: u32,
    pub(crate) show_new_dialog: bool,
    pub(crate) pending: Option<PendingAction>,
    pub(crate) show_about: bool,
    pub(crate) show_shortcuts: bool,
    /// Helligkeit/Kontrast-Dialog offen (Effekte-Menü).
    pub(crate) show_brightness_contrast: bool,
    pub(crate) effect_params: BrightnessContrastParams,
    /// Gauß-Blur-Dialog offen (Effekte-Menü).
    pub(crate) show_blur_dialog: bool,
    pub(crate) blur_params: BlurParams,
    /// Dialog „Bild skalieren…“ offen (Bild-Menü).
    pub(crate) show_resize_dialog: bool,
    pub(crate) resize_state: ResizeDialogState,
    /// Levels-Dialog offen (Effekte-Menü).
    pub(crate) show_levels_dialog: bool,
    pub(crate) levels_params: LevelsParams,
    /// Posterize-Dialog offen (Effekte-Menü).
    pub(crate) show_posterize_dialog: bool,
    pub(crate) posterize_params: PosterizeParams,
    /// Pixelate-Dialog offen (Effekte-Menü).
    pub(crate) show_pixelate_dialog: bool,
    pub(crate) pixelate_params: PixelateParams,
    /// Kanten-Dialog offen (Effekte-Menü).
    pub(crate) show_edge_detect_dialog: bool,
    pub(crate) edge_detect_params: EdgeDetectParams,
    /// Schwellenwert-Dialog offen (Effekte-Menü).
    pub(crate) show_threshold_dialog: bool,
    pub(crate) threshold_params: ThresholdParams,
    /// Rauschen-Dialog offen (Effekte-Menü).
    pub(crate) show_noise_dialog: bool,
    pub(crate) noise_params: NoiseParams,
    /// Schärfen-Dialog offen (Effekte-Menü).
    pub(crate) show_sharpen_dialog: bool,
    pub(crate) sharpen_params: SharpenParams,
    /// Relief-Dialog offen (Effekte-Menü).
    pub(crate) show_emboss_dialog: bool,
    pub(crate) emboss_params: EmbossParams,
    /// Feather-Dialog offen (Auswahl weichzeichnen).
    pub(crate) show_feather_dialog: bool,
    pub(crate) feather_radius: f32,
    /// Zauberstab-Parameter (Toleranz 0..=255, Contiguous oder global).
    pub(crate) magic_wand_tolerance: u8,
    pub(crate) magic_wand_contiguous: bool,
    /// Dialog „Canvas-Größe…“ offen (Bild-Menü).
    pub(crate) show_canvas_size_dialog: bool,
    pub(crate) canvas_size_state: CanvasSizeDialogState,
    /// Dialog „Drehen…“ (freie Rotation) offen.
    pub(crate) show_rotate_dialog: bool,
    pub(crate) rotate_degrees: f32,
    /// Modus zum Kombinieren neuer Auswahlen mit der bestehenden.
    pub(crate) selection_mode: SelectionCombineMode,

    /// Verhindert, dass ein Slider-Drag viele History-Einträge erzeugt.
    pub(crate) opacity_edit: bool,
    /// Erlaubt das Schließen des Fensters (nach bestätigtem Verwerfen).
    pub(crate) allow_close: bool,
    pub(crate) window_title: String,
}

impl EditorApp {
    pub(crate) fn new(cc: &eframe::CreationContext<'_>, initial: Option<PathBuf>) -> Self {
        let mut doc = Document::new(1280, 800);
        doc.name = "Unbenannt".to_owned();
        let mut path = None;
        let mut status = "Bereit. Datei per CLI, Drag&Drop oder Datei-Menü öffnen.".to_owned();
        let mut error = None;

        if let Some(p) = initial {
            match actions::load_document(&p) {
                Ok(loaded) => {
                    doc = loaded;
                    status = format!("Geöffnet: {}", p.display());
                    path = Some(p);
                }
                Err(err) => {
                    error = Some(format!("Öffnen fehlgeschlagen ({}): {err:#}", p.display()));
                }
            }
        }

        let mut gpu = GpuBridge::new(cc, &doc);
        let texture_id = gpu.texture(&cc.egui_ctx, false, &doc);

        Self {
            doc,
            history: History::new(HISTORY_LIMIT),
            gpu,
            texture_id,
            tool: Tool::Brush,
            brush: BrushSettings::default(),
            color: Rgba8::BLACK,
            color2: Rgba8::WHITE,
            shape_style: ShapeStyle::Filled,
            shape_stroke_width: 2.0,
            show_text_dialog: false,
            text_params: TextParams::default(),
            text_position: Point::ZERO,
            zoom: 1.0,
            offset: egui::Vec2::ZERO,
            canvas_rect: egui::Rect::from_min_size(
                egui::pos2(150.0, 40.0),
                egui::vec2(900.0, 700.0),
            ),
            fit_pending: true,
            dirty: false,
            gpu_dirty: true,
            path,
            stroke: None,
            drag: None,
            cursor_doc: None,
            status,
            error,
            dialog: None,
            path_input: String::new(),
            new_width: 1280,
            new_height: 800,
            show_new_dialog: false,
            pending: None,
            show_about: false,
            show_shortcuts: false,
            show_brightness_contrast: false,
            effect_params: BrightnessContrastParams::default(),
            show_blur_dialog: false,
            blur_params: BlurParams::default(),
            show_resize_dialog: false,
            resize_state: ResizeDialogState::new(1280, 800),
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
            show_feather_dialog: false,
            feather_radius: DEFAULT_FEATHER_RADIUS,
            magic_wand_tolerance: 24,
            magic_wand_contiguous: true,
            show_canvas_size_dialog: false,
            canvas_size_state: CanvasSizeDialogState::new(1280, 800),
            show_rotate_dialog: false,
            rotate_degrees: 0.0,
            selection_mode: SelectionCombineMode::Replace,
            opacity_edit: false,
            allow_close: false,
            window_title: String::new(),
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

    /// Öffnet „Bild skalieren…“ mit der aktuellen Dokumentgröße.
    pub(crate) fn open_resize_dialog(&mut self) {
        self.resize_state = ResizeDialogState::new(self.doc.width(), self.doc.height());
        self.show_resize_dialog = true;
    }

    /// Öffnet den Feather-Dialog für die aktuelle Auswahl.
    pub(crate) fn open_feather_dialog(&mut self) {
        self.show_feather_dialog = true;
    }

    /// Öffnet „Canvas-Größe…“ mit der aktuellen Dokumentgröße.
    pub(crate) fn open_canvas_size_dialog(&mut self) {
        self.canvas_size_state = CanvasSizeDialogState::new(self.doc.width(), self.doc.height());
        self.show_canvas_size_dialog = true;
    }

    /// Öffnet „Drehen…“ mit 0°.
    pub(crate) fn open_rotate_dialog(&mut self) {
        self.rotate_degrees = 0.0;
        self.show_rotate_dialog = true;
    }

    /// Öffnet den Text-Dialog an einer Canvas-Position (Klick mit T).
    pub(crate) fn open_text_dialog(&mut self, position: Point) {
        self.text_position = position;
        self.text_params = TextParams {
            color: self.color,
            ..TextParams::default()
        };
        self.show_text_dialog = true;
    }

    /// Schließt alle transienten (nicht-modalen) Dialoge; `true`, wenn einer
    /// offen war. Genutzt von Esc.
    fn close_transient_dialogs(&mut self) -> bool {
        let any = self.show_brightness_contrast
            || self.show_blur_dialog
            || self.show_resize_dialog
            || self.show_levels_dialog
            || self.show_posterize_dialog
            || self.show_pixelate_dialog
            || self.show_edge_detect_dialog
            || self.show_threshold_dialog
            || self.show_noise_dialog
            || self.show_sharpen_dialog
            || self.show_emboss_dialog
            || self.show_feather_dialog
            || self.show_canvas_size_dialog
            || self.show_rotate_dialog
            || self.show_text_dialog;
        if any {
            self.show_brightness_contrast = false;
            self.show_blur_dialog = false;
            self.show_resize_dialog = false;
            self.show_levels_dialog = false;
            self.show_posterize_dialog = false;
            self.show_pixelate_dialog = false;
            self.show_edge_detect_dialog = false;
            self.show_threshold_dialog = false;
            self.show_noise_dialog = false;
            self.show_sharpen_dialog = false;
            self.show_emboss_dialog = false;
            self.show_feather_dialog = false;
            self.show_canvas_size_dialog = false;
            self.show_rotate_dialog = false;
            self.show_text_dialog = false;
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

    pub(crate) fn doc_to_screen(&self, p: Point) -> egui::Pos2 {
        let (x, y) = crate::ops::doc_to_screen_math(
            (p.x as f32, p.y as f32),
            (self.canvas_rect.min.x, self.canvas_rect.min.y),
            (self.offset.x, self.offset.y),
            self.zoom,
        );
        egui::pos2(x, y)
    }

    pub(crate) fn screen_rect(&self, rect: vpaint_core::geom::Rect) -> egui::Rect {
        egui::Rect::from_min_max(
            self.doc_to_screen(Point::new(rect.x, rect.y)),
            self.doc_to_screen(Point::new(rect.right(), rect.bottom())),
        )
    }

    // ------------------------------------------------------- Eingabe-Hooks

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        let shortcut = ctx.input(|i| {
            let cmd = i.modifiers.command;
            let shift = i.modifiers.shift;
            let key = |k| i.key_pressed(k);
            Shortcuts {
                undo: cmd && !shift && key(egui::Key::Z),
                redo: (cmd && shift && key(egui::Key::Z)) || (cmd && key(egui::Key::Y)),
                save: cmd && !shift && key(egui::Key::S),
                save_as: cmd && shift && key(egui::Key::S),
                open: cmd && key(egui::Key::O),
                new: cmd && key(egui::Key::N),
                quit: cmd && key(egui::Key::Q),
                delete: key(egui::Key::Delete),
                escape: key(egui::Key::Escape),
                actual_size: cmd && key(egui::Key::Num0),
                zoom_in: !cmd && key(egui::Key::Plus),
                zoom_out: !cmd && key(egui::Key::Minus),
                tool: if cmd {
                    None
                } else {
                    [
                        egui::Key::B,
                        egui::Key::E,
                        egui::Key::M,
                        egui::Key::F,
                        egui::Key::I,
                        egui::Key::W,
                        egui::Key::U,
                        egui::Key::O,
                        egui::Key::L,
                        egui::Key::T,
                    ]
                    .into_iter()
                    .find(|candidate| key(*candidate))
                    .and_then(tool_from_key)
                },
            }
        });

        if shortcut.escape {
            let closed_dialog = self.close_transient_dialogs();
            if !closed_dialog {
                match () {
                    _ if self.dialog.is_some() => self.dialog = None,
                    _ if self.pending.is_some() => self.pending = None,
                    _ if self.doc.selection().is_some() => self.deselect(),
                    _ => {
                        self.stroke = None;
                        self.drag = None;
                    }
                }
            }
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
        if shortcut.undo {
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
        if shortcut.actual_size {
            self.set_zoom(1.0);
        }
        if shortcut.zoom_in {
            self.zoom_by(1.25);
        }
        if shortcut.zoom_out {
            self.zoom_by(0.8);
        }
        if let Some(tool) = shortcut.tool {
            self.tool = tool;
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if let Some(file) = dropped.into_iter().next() {
            match file.path {
                Some(path) => self.request_open(path),
                None => {
                    self.status = format!(
                        "Drag&Drop von „{}“ ohne lokalen Pfad wird nicht unterstützt.",
                        file.name
                    );
                }
            }
        }
    }

    /// Fenster-Schließen (WM-Button) bei ungespeicherten Änderungen abfangen.
    fn handle_close_request(&mut self, ctx: &egui::Context) {
        if self.allow_close {
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) && self.dirty && self.pending.is_none() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.pending = Some(PendingAction::Quit);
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

#[derive(Default)]
struct Shortcuts {
    undo: bool,
    redo: bool,
    save: bool,
    save_as: bool,
    open: bool,
    new: bool,
    quit: bool,
    delete: bool,
    escape: bool,
    actual_size: bool,
    zoom_in: bool,
    zoom_out: bool,
    tool: Option<Tool>,
}

impl eframe::App for EditorApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_shortcuts(ctx);
        self.handle_close_request(ctx);
        self.handle_dropped_files(ctx);

        // GPU-Textur vor dem Zeichnen aktualisieren; Mutationen aus dem
        // vorherigen Frame sind jetzt sichtbar.
        let dirty = std::mem::take(&mut self.gpu_dirty);
        self.texture_id = self.gpu.texture(ctx, dirty, &self.doc);

        self.menu_bar(ctx);
        self.toolbar(ctx);
        self.side_panel(ctx);
        self.status_bar(ctx);
        self.canvas(ctx);
        self.show_windows(ctx);
        self.update_title(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

        // Lock aus: andere Kante bleibt unverändert.
        state.set_keep_aspect(false);
        state.width_changed(100);
        assert_eq!((state.width, state.height), (100, 200));

        // Lock wieder an: Höhe folgt der aktuellen Breite.
        state.set_keep_aspect(true);
        assert_eq!(state.width, 100);
        assert_eq!(state.height, 63); // round(100 / 1.6) in f32

        // Hochformat: Verhältnis bleibt erhalten.
        let mut portrait = ResizeDialogState::new(500, 1000);
        portrait.width_changed(250);
        assert_eq!((portrait.width, portrait.height), (250, 500));
    }

    #[test]
    fn resize_dialog_clamps_dimensions_and_validates() {
        let mut state = ResizeDialogState::new(1000, 500);
        assert_eq!(state.request(), Some((1000, 500, ResampleFilter::Bilinear)));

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
        // Unterste Ebene bzw. ungültiger Index: nie möglich.
        assert!(merge_down_block_reason(0, &[true, true]).is_some());
        assert!(merge_down_block_reason(3, &[true, true]).is_some());

        // Gleiche Sichtbarkeit: möglich.
        assert!(merge_down_block_reason(1, &[true, true]).is_none());
        assert!(merge_down_block_reason(2, &[true, true, true]).is_none());
        assert!(merge_down_block_reason(1, &[false, false]).is_none());

        // Gemischte Sichtbarkeit: blockiert (WYSIWYG).
        assert!(merge_down_block_reason(1, &[true, false]).is_some());
        assert!(merge_down_block_reason(1, &[false, true]).is_some());

        // Die Prüfung bezieht sich nur auf obere/untere Nachbarn.
        assert!(merge_down_block_reason(2, &[true, false, false]).is_none());
        assert!(merge_down_block_reason(2, &[false, false, true]).is_some());
        assert!(merge_down_block_reason(2, &[true, true, false]).is_some());
    }

    #[test]
    fn tool_shortcuts_map_paint_and_magic_wand() {
        assert_eq!(tool_from_key(egui::Key::B), Some(Tool::Brush));
        assert_eq!(tool_from_key(egui::Key::E), Some(Tool::Eraser));
        assert_eq!(tool_from_key(egui::Key::M), Some(Tool::Move));
        assert_eq!(tool_from_key(egui::Key::F), Some(Tool::Fill));
        assert_eq!(tool_from_key(egui::Key::I), Some(Tool::Eyedropper));
        assert_eq!(tool_from_key(egui::Key::W), Some(Tool::MagicWand));
        assert_eq!(tool_from_key(egui::Key::U), Some(Tool::RectangleShape));
        assert_eq!(tool_from_key(egui::Key::O), Some(Tool::EllipseShape));
        assert_eq!(tool_from_key(egui::Key::L), Some(Tool::LineShape));
        assert_eq!(tool_from_key(egui::Key::T), Some(Tool::Text));
        assert_eq!(tool_from_key(egui::Key::A), None);

        // Der Core meldet dasselbe Kürzel, damit Toolbar-Tooltips passen.
        assert_eq!(Tool::MagicWand.shortcut(), Some('w'));
        assert_eq!(Tool::from_shortcut('w'), Some(Tool::MagicWand));
        assert!(Tool::MagicWand.is_selection());

        // Shape-/Text-Tools: Core-Shortcuts U/O/L/T.
        for (key, tool, shortcut) in [
            (egui::Key::U, Tool::RectangleShape, 'u'),
            (egui::Key::O, Tool::EllipseShape, 'o'),
            (egui::Key::L, Tool::LineShape, 'l'),
            (egui::Key::T, Tool::Text, 't'),
        ] {
            assert_eq!(tool_from_key(key), Some(tool));
            assert_eq!(tool.shortcut(), Some(shortcut));
            assert_eq!(Tool::from_shortcut(shortcut), Some(tool));
            assert!(!tool.is_selection());
        }
    }

    #[test]
    fn text_params_clamp_size_and_keep_color() {
        let params = TextParams {
            text: "Hallo\nWelt".to_owned(),
            size: f32::NAN,
            color: Rgba8::opaque(10, 20, 30),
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
        // Ecken, Kanten und Mitte liegen an den erwarteten Rasterpositionen.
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

        // Jede Zelle ein anderer Anchor und eindeutige deutsche Labels.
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
        assert!(state.is_valid());
        assert_eq!(
            state.request(),
            Some((1, vpaint_io::MAX_IMAGE_DIMENSION, CanvasAnchor::Center))
        );

        let invalid = CanvasSizeDialogState { width: 0, ..state };
        assert!(!invalid.is_valid());
        assert!(invalid.request().is_none());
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
}
