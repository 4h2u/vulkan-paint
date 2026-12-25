//! “Sakura Editorial / Tokyo Atelier”: washi-paper surfaces, bordeaux ink,
//! visible Japanese motifs (Seigaiha waves, cherry branch, Ensō, cat,
//! illustration) and vertical kanji accents behind the controls.

use eframe::egui;

use crate::settings::{Theme, UiFont};

/// Kernpalette (Tokyo Atelier): Kirschrot, Rosé, Sumi-Tinte.
#[cfg(test)]
pub(crate) const BURGUNDY: egui::Color32 = egui::Color32::from_rgb(0x7a, 0x17, 0x3a);
#[cfg(test)]
pub(crate) const ROSE: egui::Color32 = egui::Color32::from_rgb(0xe7, 0xa3, 0xb4);
pub(crate) const INK: egui::Color32 = egui::Color32::from_rgb(0x3d, 0x27, 0x30);

/// Extended Japanese palette for accents and the color palette.
pub(crate) const SAKURA: egui::Color32 = egui::Color32::from_rgb(0xf6, 0xc1, 0xcf);
pub(crate) const MATCHA: egui::Color32 = egui::Color32::from_rgb(0x8a, 0x9a, 0x5b);
pub(crate) const YAMABUKI: egui::Color32 = egui::Color32::from_rgb(0xd9, 0xa6, 0x2e);
pub(crate) const FUJI: egui::Color32 = egui::Color32::from_rgb(0x8a, 0x7b, 0xa8);
pub(crate) const WASHI: egui::Color32 = egui::Color32::from_rgb(0xfa, 0xf6, 0xee);

fn ui_accent(ui: &egui::Ui) -> egui::Color32 {
    ui.visuals().selection.stroke.color
}

pub(crate) fn surface_fill(theme: Theme) -> egui::Color32 {
    match theme {
        Theme::Dark => egui::Color32::from_gray(26),
        Theme::Light => egui::Color32::from_gray(244),
        Theme::Sakura => egui::Color32::from_rgb(0xff, 0xf7, 0xf9),
    }
}

pub(crate) fn toolbar_fill(theme: Theme) -> egui::Color32 {
    match theme {
        Theme::Dark => egui::Color32::from_gray(14),
        Theme::Light => egui::Color32::from_gray(226),
        Theme::Sakura => egui::Color32::from_rgb(0xfb, 0xe7, 0xea),
    }
}

fn text_color(theme: Theme) -> egui::Color32 {
    match theme {
        Theme::Dark => egui::Color32::WHITE,
        Theme::Light => egui::Color32::from_rgb(28, 32, 36),
        Theme::Sakura => INK,
    }
}

fn track_fill(theme: Theme) -> egui::Color32 {
    match theme {
        Theme::Dark => egui::Color32::from_gray(40),
        Theme::Light => egui::Color32::from_gray(214),
        Theme::Sakura => egui::Color32::from_rgb(0xf2, 0xdc, 0xe1),
    }
}

fn field_fill(theme: Theme) -> egui::Color32 {
    match theme {
        Theme::Dark => egui::Color32::from_gray(18),
        Theme::Light => egui::Color32::from_gray(236),
        Theme::Sakura => egui::Color32::from_rgb(0xff, 0xfa, 0xfb),
    }
}

fn flat_widget(fill: egui::Color32, fg: egui::Color32) -> egui::style::WidgetVisuals {
    egui::style::WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: egui::Color32::TRANSPARENT,
        bg_stroke: egui::Stroke::NONE,
        corner_radius: egui::CornerRadius::same(5),
        fg_stroke: egui::Stroke::new(1.0_f32, fg),
        expansion: 0.0,
    }
}

/// Flattens the egui visuals and sets the theme accent. `dark_mode` is kept.
pub(crate) fn apply(visuals: &mut egui::Visuals, theme: Theme, accent: egui::Color32) {
    let text = text_color(theme);
    let surface = surface_fill(theme);
    let field = field_fill(theme);
    let track = track_fill(theme);
    visuals.panel_fill = surface;
    visuals.window_fill = surface;
    visuals.faint_bg_color = surface;
    visuals.extreme_bg_color = field;
    visuals.code_bg_color = field;
    visuals.hyperlink_color = accent;
    visuals.warn_fg_color = egui::Color32::from_rgb(255, 196, 64);
    visuals.error_fg_color = egui::Color32::from_rgb(255, 96, 96);
    visuals.window_stroke = egui::Stroke::NONE;
    visuals.window_corner_radius = egui::CornerRadius::same(8);
    visuals.menu_corner_radius = egui::CornerRadius::same(8);
    visuals.selection.bg_fill = egui::Color32::TRANSPARENT;
    visuals.selection.stroke = egui::Stroke::new(2.0_f32, accent);
    visuals.widgets.noninteractive = flat_widget(surface, text);
    // gray_out mixes onto weak_bg_fill. The same color as the text leaves
    // weak and disabled text white instead of graying it out.
    visuals.widgets.noninteractive.weak_bg_fill = text;
    visuals.widgets.inactive = flat_widget(track, text);
    visuals.widgets.hovered = flat_widget(track, accent);
    visuals.widgets.active = flat_widget(track, accent);
    visuals.widgets.open = flat_widget(track, accent);
    if theme == Theme::Sakura {
        visuals.widgets.noninteractive.weak_bg_fill = egui::Color32::from_rgb(0x6b, 0x4a, 0x56);
        visuals.widgets.noninteractive.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(0xf2, 0xdc, 0xe1));
    }
}

pub(crate) fn toolbar_frame(style: &egui::Style, theme: Theme) -> egui::Frame {
    egui::Frame::side_top_panel(style)
        .fill(toolbar_fill(theme))
        .stroke(egui::Stroke::NONE)
}

pub(crate) fn surface_frame(style: &egui::Style, theme: Theme) -> egui::Frame {
    egui::Frame::side_top_panel(style)
        .fill(surface_fill(theme))
        .stroke(egui::Stroke::NONE)
}

/// Right bar on the same surface as the toolbar, not on panel_fill.
pub(crate) fn use_toolbar_fill(ui: &mut egui::Ui, theme: Theme) {
    let fill = toolbar_fill(theme);
    let visuals = ui.visuals_mut();
    visuals.panel_fill = fill;
    visuals.faint_bg_color = fill;
    visuals.widgets.noninteractive.bg_fill = fill;
}

const SAKURA_FONT: &[u8] = include_bytes!("../../../assets/ShipporiMincho-Regular.ttf");
const LATO_THIN: &[u8] = include_bytes!("../../../assets/Lato-Thin.ttf");
const LATO_LIGHT: &[u8] = include_bytes!("../../../assets/Lato-Light.ttf");
const LATO_REGULAR: &[u8] = include_bytes!("../../../assets/Lato-Regular.ttf");
const DEJAVU_SANS: &[u8] = include_bytes!("../../../assets/DejaVuSans.ttf");
const DEJAVU_SANS_BOLD: &[u8] = include_bytes!("../../../assets/DejaVuSans-Bold.ttf");
const SAKURA_BRANCH: &[u8] = include_bytes!("../../../assets/sakura-branch.png");
const SAKURA_ENSO: &[u8] = include_bytes!("../../../assets/enso-circle.png");
const SAKURA_CAT: &[u8] = include_bytes!("../../../assets/sakura-cat.png");
const SAKURA_SEIGAIHA: &[u8] = include_bytes!("../../../assets/sakura-seigaiha.png");
const SAKURA_ILLUSTRATION: &[u8] = include_bytes!("../../../assets/sakura-illustration.png");

/// Registers the bundled UI fonts and sets the chosen family as the
/// primary proportional font. Shippori Mincho stays as the Japanese fallback
/// so 朝/桜/設定 never appear as tofu.
pub(crate) fn install_ui_font(
    ctx: &egui::Context,
    ui_font: UiFont,
    custom_font: Option<&std::path::Path>,
) {
    let id = egui::Id::new("vpaint_ui_font_installed");
    let stamp = (ui_font, path_fingerprint(custom_font));
    if ctx.data(|data| data.get_temp::<(UiFont, u64)>(id)) == Some(stamp) {
        return;
    }
    let mut fonts = egui::FontDefinitions::default();
    for (name, bytes) in [
        ("lato-thin", LATO_THIN),
        ("lato-light", LATO_LIGHT),
        ("lato-regular", LATO_REGULAR),
        ("dejavu-sans", DEJAVU_SANS),
        ("dejavu-sans-bold", DEJAVU_SANS_BOLD),
        ("shippori-mincho", SAKURA_FONT),
    ] {
        fonts
            .font_data
            .insert(name.to_owned(), egui::FontData::from_static(bytes).into());
    }
    let mut selected = match ui_font {
        UiFont::LatoThin => "lato-thin",
        UiFont::LatoLight => "lato-light",
        UiFont::LatoRegular => "lato-regular",
        UiFont::DejaVuSans => "dejavu-sans",
        UiFont::ShipporiMincho => "shippori-mincho",
    };
    if let Some(bytes) = custom_font.and_then(|path| std::fs::read(path).ok()) {
        fonts.font_data.insert(
            "custom-ui-font".to_owned(),
            egui::FontData::from_owned(bytes).into(),
        );
        selected = "custom-ui-font";
    }
    let defaults = fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .clone();
    let mut family = vec![selected.to_owned()];
    if selected != "shippori-mincho" {
        family.push("shippori-mincho".to_owned());
    }
    if selected != "dejavu-sans" {
        family.push("dejavu-sans".to_owned());
    }
    for name in defaults {
        if !family.contains(&name) {
            family.push(name);
        }
    }
    fonts
        .families
        .insert(egui::FontFamily::Proportional, family);
    // Radial menus need a robust, readable font regardless of the user's
    // chosen (possibly very thin) UI font.
    fonts.families.insert(
        egui::FontFamily::Name("vpaint-radial".into()),
        vec![
            "lato-regular".to_owned(),
            "dejavu-sans".to_owned(),
            "shippori-mincho".to_owned(),
        ],
    );
    // Bold hotkey segments in dialog buttons. DejaVu has a real bold face;
    // egui's `strong()` alone cannot synthesize weight for the bundled Lato
    // Thin/Light/Regular files.
    fonts.families.insert(
        egui::FontFamily::Name("vpaint-bold".into()),
        vec![
            "dejavu-sans-bold".to_owned(),
            "dejavu-sans".to_owned(),
            "shippori-mincho".to_owned(),
        ],
    );
    ctx.set_fonts(fonts);
    ctx.data_mut(|data| data.insert_temp(id, stamp));
}

pub(crate) fn scaled_font_size(base: f32, configured: f32) -> f32 {
    base * configured.clamp(12.0, 30.0) / 18.0
}
pub(crate) fn install_ui_font_size(ctx: &egui::Context, configured: f32) {
    let size = configured.clamp(12.0, 30.0);
    let id = egui::Id::new("vpaint_ui_font_size");
    if ctx.data(|data| data.get_temp::<f32>(id)) == Some(size) {
        return;
    }
    let defaults = egui::Style::default();
    let mut style = (*ctx.style()).clone();
    for (name, font) in &mut style.text_styles {
        if let Some(base) = defaults.text_styles.get(name) {
            font.size = scaled_font_size(base.size, size);
        }
    }
    ctx.set_style(style);
    ctx.data_mut(|data| data.insert_temp(id, size));
}

pub(crate) fn configured_ui_font_size(ctx: &egui::Context) -> f32 {
    ctx.data(|data| data.get_temp::<f32>(egui::Id::new("vpaint_ui_font_size")))
        .unwrap_or(18.0)
        .clamp(12.0, 30.0)
}

pub(crate) fn path_fingerprint(path: Option<&std::path::Path>) -> u64 {
    let Some(path) = path else {
        return 0;
    };
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in path.as_os_str().as_encoded_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash | 1
}

fn motif_texture_opts(
    ctx: &egui::Context,
    name: &'static str,
    bytes: &[u8],
    options: egui::TextureOptions,
) -> Option<egui::TextureHandle> {
    let id = egui::Id::new(("vpaint_sakura_texture", name));
    if let Some(texture) = ctx.data(|data| data.get_temp::<egui::TextureHandle>(id)) {
        return Some(texture);
    }
    let decoded = image::load_from_memory(bytes).ok()?.to_rgba8();
    let size = [decoded.width() as usize, decoded.height() as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, decoded.as_raw());
    let texture = ctx.load_texture(name, image, options);
    ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
    Some(texture)
}

fn motif_texture(
    ctx: &egui::Context,
    name: &'static str,
    bytes: &[u8],
) -> Option<egui::TextureHandle> {
    motif_texture_opts(ctx, name, bytes, egui::TextureOptions::LINEAR)
}

/// Seigaiha waves as a tiled texture (decoded once, repeat wrap).
fn seigaiha_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    motif_texture_opts(
        ctx,
        "sakura-seigaiha",
        SAKURA_SEIGAIHA,
        egui::TextureOptions {
            wrap_mode: egui::TextureWrapMode::Repeat,
            ..egui::TextureOptions::LINEAR
        },
    )
}

/// Tiling Seigaiha wave in a rect (paint behind everything else).
pub(crate) fn paint_seigaiha(
    painter: &egui::Painter,
    ctx: &egui::Context,
    rect: egui::Rect,
    tile: f32,
    opacity: u8,
) {
    if rect.width() < 8.0 || rect.height() < 8.0 {
        return;
    }
    let Some(texture) = seigaiha_texture(ctx) else {
        return;
    };
    let tile = tile.max(16.0);
    let uv = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(rect.width() / tile, rect.height() / tile),
    );
    painter.image(
        texture.id(),
        rect,
        uv,
        egui::Color32::from_white_alpha(opacity),
    );
}

fn motif_image(ui: &egui::Ui, name: &'static str, bytes: &[u8], rect: egui::Rect, opacity: u8) {
    let Some(texture) = motif_texture(ui.ctx(), name, bytes) else {
        return;
    };
    egui::Image::from_texture((texture.id(), rect.size()))
        .tint(egui::Color32::from_white_alpha(opacity))
        .paint_at(ui, rect);
}

/// Vertically set kanji as a design accent on a panel edge.
/// `top_down`: glyph flow from top to bottom (a line rotated by -90°).
fn vertical_kanji(ui: &egui::Ui, text: &str, right_edge: bool, color: egui::Color32) {
    let rect = ui.max_rect();
    if rect.height() < 140.0 || rect.width() < 40.0 {
        return;
    }
    let font = egui::FontId::proportional(20.0);
    let x = if right_edge {
        rect.right() - 15.0
    } else {
        rect.left() + 15.0
    };
    let y = rect.top() + 132.0;
    let angle = std::f32::consts::FRAC_PI_2;
    let id = egui::Id::new(("vpaint_vertical_kanji", text, color));
    let galley = if let Some(galley) = ui
        .ctx()
        .data(|data| data.get_temp::<std::sync::Arc<egui::Galley>>(id))
    {
        galley
    } else {
        let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
        ui.ctx()
            .data_mut(|data| data.insert_temp(id, galley.clone()));
        galley
    };
    let mut shape = egui::epaint::TextShape::new(egui::pos2(x, y), galley, color);
    shape.angle = angle;
    ui.painter().add(egui::Shape::Text(shape));
}

/// Decorates app chrome only. The canvas deliberately never calls this.
pub(crate) fn paint_panel_motif(ui: &mut egui::Ui, theme: Theme, settings_panel: bool) {
    if theme != Theme::Sakura {
        return;
    }
    let rect = ui.max_rect();
    if rect.width() < 42.0 || rect.height() < 90.0 {
        return;
    }
    let accent = ui_accent(ui);
    // Seigaiha wave band at the top panel edge (clearly visible).
    let band = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), 84.0));
    paint_seigaiha(ui.painter(), ui.ctx(), band, 72.0, 58);
    if settings_panel {
        let enso = (rect.width() * 0.38).clamp(72.0, 128.0);
        let enso_rect = egui::Rect::from_min_size(
            egui::pos2(rect.right() - enso - 4.0, rect.top() + 34.0),
            egui::vec2(enso, enso),
        );
        motif_image(ui, "sakura-enso", SAKURA_ENSO, enso_rect, 82);
        ui.painter().text(
            enso_rect.center(),
            egui::Align2::CENTER_CENTER,
            "朝",
            egui::FontId::proportional(enso * 0.42),
            egui::Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 110),
        );

        // Ukiyo-e illustration as a narrow column at the right edge.
        let ill_width = (rect.width() * 0.34).clamp(72.0, 150.0);
        let ill_size = egui::vec2(ill_width, ill_width * 768.0 / 520.0);
        let ill_rect = egui::Rect::from_min_size(
            egui::pos2(
                rect.right() - ill_width,
                (rect.center().y - ill_size.y / 2.0).clamp(
                    rect.top() + 170.0,
                    (rect.bottom() - ill_size.y - 150.0).max(rect.top() + 170.0),
                ),
            ),
            ill_size,
        );
        motif_image(ui, "sakura-illustration", SAKURA_ILLUSTRATION, ill_rect, 66);

        let cat_width = (rect.width() * 0.70).clamp(90.0, 190.0);
        let cat_size = egui::vec2(cat_width, cat_width * 423.0 / 360.0);
        let cat_rect = egui::Rect::from_min_size(rect.right_bottom() - cat_size, cat_size);
        motif_image(ui, "sakura-cat", SAKURA_CAT, cat_rect, 108);
        vertical_kanji(
            ui,
            "設定",
            false,
            egui::Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 96),
        );
    } else {
        let branch_width = (rect.width() * 1.45).clamp(100.0, 290.0);
        let branch_size = egui::vec2(branch_width, branch_width * 2.0 / 3.0);
        let branch_rect = egui::Rect::from_min_size(
            egui::pos2(rect.left() - 12.0, rect.bottom() - branch_size.y),
            branch_size,
        );
        motif_image(ui, "sakura-branch", SAKURA_BRANCH, branch_rect, 96);
        vertical_kanji(
            ui,
            "道具",
            true,
            egui::Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 96),
        );
    }
}

fn bounded_heading_right(rect: egui::Rect, max_width: f32) -> f32 {
    let available = if rect.width().is_finite() {
        rect.width().max(0.0)
    } else {
        0.0
    };
    let limit = if max_width.is_finite() {
        max_width.max(0.0)
    } else {
        available
    };
    rect.left() + available.min(limit)
}

/// Editorial heading: English title in bordeaux, kanji subtitle in rose,
/// with a fine rose line and a short bordeaux start underneath (washi composition).
const PANEL_HEADINGS_SUPPRESSED: &str = "vpaint_panel_headings_suppressed";

fn panel_headings_suppressed(ui: &egui::Ui) -> bool {
    ui.ctx().data(|data| {
        data.get_temp::<bool>(egui::Id::new(PANEL_HEADINGS_SUPPRESSED))
            .unwrap_or(false)
    })
}

/// Floating panels already have a window title, so their duplicated inner
/// headings (COLOR 色, LAYERS 層, PAINT 筆, ...) are hidden while their content
/// is rendered. Docked panels keep the headings.
pub(crate) fn set_panel_headings_suppressed(ctx: &egui::Context, suppressed: bool) {
    let id = egui::Id::new(PANEL_HEADINGS_SUPPRESSED);
    ctx.data_mut(|data| {
        if suppressed {
            data.insert_temp(id, true);
        } else {
            data.remove::<bool>(id);
        }
    });
}

pub(crate) fn jp_heading(ui: &mut egui::Ui, en: &str, jp: &str) {
    if panel_headings_suppressed(ui) {
        return;
    }
    let accent = ui_accent(ui);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(en).heading().color(accent));
        ui.label(egui::RichText::new(jp).color(accent));
    });
    let rect = ui.available_rect_before_wrap();
    let y = rect.top() + 1.0;
    let painter = ui.painter();
    let heading_width_id = egui::Id::new("vpaint_floating_heading_width");
    let max_width = ui
        .data(|data| data.get_temp::<f32>(heading_width_id))
        .unwrap_or(ui.max_rect().width());
    let right = bounded_heading_right(rect, max_width);
    painter.hline(rect.left()..=right, y, egui::Stroke::new(1.0_f32, accent));
    painter.hline(
        rect.left()..=(rect.left() + 42.0).min(right),
        y,
        egui::Stroke::new(2.0_f32, accent),
    );
    ui.add_space(5.0);
}

/// Brand mark on the right of the menu bar: red sun with 桜, title + subtitle.
pub(crate) fn paint_brand(ui: &mut egui::Ui, theme: Theme) {
    if theme != Theme::Sakura {
        return;
    }
    let rect = ui.max_rect();
    if rect.width() < 620.0 {
        return;
    }
    let painter = ui.painter();
    let accent = ui_accent(ui);
    let center_y = rect.center().y;
    let mark_center = egui::pos2(rect.right() - 132.0, center_y);
    painter.circle_filled(mark_center, 9.5, accent);
    painter.circle_stroke(mark_center, 11.5, egui::Stroke::new(1.0_f32, SAKURA));
    painter.text(
        mark_center,
        egui::Align2::CENTER_CENTER,
        "桜",
        egui::FontId::proportional(13.0),
        WASHI,
    );
    painter.text(
        egui::pos2(rect.right() - 116.0, center_y - 7.0),
        egui::Align2::LEFT_CENTER,
        "VULKAN PAINT",
        egui::FontId::proportional(14.0),
        accent,
    );
    painter.text(
        egui::pos2(rect.right() - 116.0, center_y + 8.0),
        egui::Align2::LEFT_CENTER,
        "絵画 — Tokyo Atelier",
        egui::FontId::proportional(11.0),
        FUJI,
    );
}

/// Fine chrome line on the top or bottom edge of the current panel.
pub(crate) fn chrome_rule(ui: &egui::Ui, theme: Theme, bottom: bool) {
    if theme != Theme::Sakura {
        return;
    }
    let rect = ui.max_rect();
    let y = if bottom {
        rect.bottom() - 0.5
    } else {
        rect.top() + 0.5
    };
    ui.painter()
        .hline(rect.x_range(), y, egui::Stroke::new(1.0_f32, ui_accent(ui)));
}

/// Ruler colors per theme (Sakura: paper/rose/bordeaux instead of dark gray).
pub(crate) struct RulerColors {
    pub(crate) background: egui::Color32,
    pub(crate) border: egui::Color32,
    pub(crate) tick: egui::Color32,
    pub(crate) label: egui::Color32,
    pub(crate) marker: egui::Color32,
}

pub(crate) fn ruler_colors(theme: Theme, accent: egui::Color32) -> RulerColors {
    match theme {
        Theme::Sakura => RulerColors {
            background: egui::Color32::from_rgb(0xfb, 0xe7, 0xea),
            border: accent,
            tick: accent,
            label: accent,
            marker: accent,
        },
        Theme::Dark => RulerColors {
            background: egui::Color32::from_rgba_unmultiplied(24, 26, 30, 235),
            border: egui::Color32::from_gray(70),
            tick: egui::Color32::from_gray(170),
            label: egui::Color32::from_gray(205),
            marker: accent,
        },
        Theme::Light => RulerColors {
            background: egui::Color32::from_gray(238),
            border: egui::Color32::from_gray(180),
            tick: egui::Color32::from_gray(90),
            label: egui::Color32::from_gray(50),
            marker: accent,
        },
    }
}

/// Paper fill behind transparent documents (without the checkerboard).
pub(crate) fn canvas_paper_fill(theme: Theme) -> egui::Color32 {
    match theme {
        Theme::Sakura => WASHI,
        Theme::Dark => egui::Color32::from_gray(64),
        Theme::Light => egui::Color32::from_gray(64),
    }
}

/// Canvas surround: washi surface, a quiet seigaiha wave + cherry branch behind the
/// image, plus a double bordeaux/rose frame with corner marks around the document.
/// Painted before the image; the image and tool overlays stay untouched.
pub(crate) fn paint_canvas_backdrop(
    ctx: &egui::Context,
    painter: &egui::Painter,
    rect: egui::Rect,
    image_rect: egui::Rect,
    theme: Theme,
    accent: egui::Color32,
) {
    if theme != Theme::Sakura {
        painter.rect_filled(rect, 0.0, surface_fill(theme));
        return;
    }
    painter.rect_filled(rect, 0.0, WASHI);
    paint_seigaiha(painter, ctx, rect, 96.0, 30);
    // Cherry branch from the top-right corner of the work area.
    if let Some(texture) = motif_texture(ctx, "sakura-branch", SAKURA_BRANCH) {
        let width = (rect.width() * 0.30).clamp(140.0, 360.0);
        let size = egui::vec2(width, width * 2.0 / 3.0);
        let branch = egui::Rect::from_min_size(
            egui::pos2(rect.right() - size.x + 24.0, rect.top() - 10.0),
            size,
        );
        let clipped = painter.with_clip_rect(rect);
        clipped.image(
            texture.id(),
            branch,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::from_white_alpha(70),
        );
    }
    if image_rect.intersects(rect) {
        let outer = image_rect.expand(7.0).intersect(rect);
        let inner = image_rect.expand(3.5).intersect(rect);
        painter.rect_stroke(
            outer,
            0.0,
            egui::Stroke::new(2.0_f32, accent),
            egui::StrokeKind::Inside,
        );
        painter.rect_stroke(
            inner,
            0.0,
            egui::Stroke::new(1.0_f32, accent.gamma_multiply(0.75)),
            egui::StrokeKind::Inside,
        );
        // Corner marks (kakejiku corners): short accent angles outside the frame.
        let tick = 10.0;
        let stroke = egui::Stroke::new(2.5_f32, accent);
        for (c, dx, dy) in [
            (
                outer.left_top(),
                egui::vec2(tick, 0.0),
                egui::vec2(0.0, tick),
            ),
            (
                outer.right_top(),
                egui::vec2(-tick, 0.0),
                egui::vec2(0.0, tick),
            ),
            (
                outer.left_bottom(),
                egui::vec2(tick, 0.0),
                egui::vec2(0.0, -tick),
            ),
            (
                outer.right_bottom(),
                egui::vec2(-tick, 0.0),
                egui::vec2(0.0, -tick),
            ),
        ] {
            painter.line_segment([c + dx, c + dy], stroke);
        }
    }
}

pub(crate) fn heading(ui: &mut egui::Ui, text: impl Into<String>) {
    if panel_headings_suppressed(ui) {
        return;
    }
    ui.label(
        egui::RichText::new(text.into())
            .heading()
            .color(ui_accent(ui)),
    );
}

/// Side bars: body and buttons at the layer-name size, Small no longer 9 px.
pub(crate) fn enlarge_panel_text(ui: &mut egui::Ui) {
    enlarge_layers_text(ui);
}

/// Layers bar: buttons and names one step larger than the rest.
pub(crate) fn enlarge_layers_text(ui: &mut egui::Ui) {
    let style = ui.style_mut();
    let body = style
        .text_styles
        .get(&egui::TextStyle::Body)
        .map(|font| font.size)
        .unwrap_or(18.0);
    style.text_styles.insert(
        egui::TextStyle::Small,
        egui::FontId::proportional((body - 2.0).max(10.0)),
    );
    style
        .text_styles
        .insert(egui::TextStyle::Body, egui::FontId::proportional(body));
    style
        .text_styles
        .insert(egui::TextStyle::Button, egui::FontId::proportional(body));
}

/// In egui the slider knob is fill = rail, stroke = text color. After that, only
/// circles with exactly that combination are set to the solid accent color.
const SLIDER_DRAWN: &str = "vpaint_slider_drawn";

/// Marks that this frame painted at least one slider, so the accent pass may run.
pub(crate) fn note_slider(ctx: &egui::Context) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::new(SLIDER_DRAWN), true));
}

pub(crate) fn slider_recolor_needed(drawn: bool) -> bool {
    drawn
}

pub(crate) fn solid_slider_handles(ctx: &egui::Context, theme: Theme, accent: egui::Color32) {
    let drawn = ctx.data(|data| {
        data.get_temp::<bool>(egui::Id::new(SLIDER_DRAWN))
            .unwrap_or(false)
    });
    ctx.data_mut(|data| data.insert_temp(egui::Id::new(SLIDER_DRAWN), false));
    if !slider_recolor_needed(drawn) {
        return;
    }
    let rail = track_fill(theme);
    let layers: Vec<egui::LayerId> = ctx.memory(|memory| memory.layer_ids().collect());
    ctx.graphics_mut(|graphics| {
        for layer_id in layers {
            let Some(list) = graphics.get_mut(layer_id) else {
                continue;
            };
            let end = list.next_idx().0;
            for index in 0..end {
                list.mutate_shape(egui::layers::ShapeIdx(index), |clipped| {
                    recolor_slider_knob(&mut clipped.shape, rail, accent);
                });
            }
        }
    });
}

fn recolor_slider_knob(shape: &mut egui::Shape, rail: egui::Color32, accent: egui::Color32) {
    match shape {
        egui::Shape::Vec(shapes) => {
            for shape in shapes {
                recolor_slider_knob(shape, rail, accent);
            }
        }
        egui::Shape::Circle(circle) if circle.fill == rail && circle.stroke.width > 0.0 => {
            circle.fill = accent;
            circle.stroke = egui::Stroke::NONE;
        }
        _ => {}
    }
}

pub(crate) fn button(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    ui.add(CornerButton::new(text))
}

/// Button with a normal label and a bold, theme-colored `(Ctrl+…)` hint.
pub(crate) fn hotkey_button(
    ui: &mut egui::Ui,
    label: &str,
    hotkey: &str,
) -> egui::Response {
    let accent = ui_accent(ui);
    let body = ui
        .style()
        .text_styles
        .get(&egui::TextStyle::Button)
        .cloned()
        .unwrap_or_else(|| egui::FontId::proportional(14.0));
    let bold = egui::FontId::new(
        body.size,
        egui::FontFamily::Name("vpaint-bold".into()),
    );
    let mut job = egui::text::LayoutJob::default();
    job.append(
        label,
        0.0,
        egui::TextFormat {
            font_id: body,
            color: ui.visuals().text_color(),
            ..Default::default()
        },
    );
    job.append(
        &format!(" ({hotkey})"),
        0.0,
        egui::TextFormat {
            font_id: bold,
            color: accent,
            ..Default::default()
        },
    );
    button(ui, job)
}

pub(crate) fn small_button(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    ui.add(CornerButton::new(text).small())
}

/// Compact icon button: same height as `small_button`, but a larger glyph.
pub(crate) fn icon_button(ui: &mut egui::Ui, glyph: &str) -> egui::Response {
    ui.add(CornerButton::new(egui::RichText::new(glyph).size(17.0)).icon())
}

/// Group subheading in the toolbar, readable in every theme.
pub(crate) fn tool_group_heading(ui: &mut egui::Ui, en: &str, jp: &str) {
    if panel_headings_suppressed(ui) {
        return;
    }
    let accent = ui_accent(ui);
    let size = scaled_font_size(12.0, configured_ui_font_size(ui.ctx()));
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(en).size(size).strong().color(accent));
        ui.label(egui::RichText::new(jp).size(size).color(accent));
    });
}

pub(crate) const FOLD_SECS: f32 = 0.22;
pub(crate) const RAIL_WIDTH: f32 = 48.0;

/// 0 = closed, 1 = open. Cubic ease-out so closing does not snap.
pub(crate) fn fold_amount(ctx: &egui::Context, id: &str, open: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(
        egui::Id::new(id),
        open,
        FOLD_SECS,
        egui::emath::easing::cubic_out,
    )
}

pub(crate) fn fold_width(amount: f32, open_width: f32) -> f32 {
    egui::lerp(RAIL_WIDTH..=open_width, amount.clamp(0.0, 1.0))
}

pub(crate) fn selectable(
    ui: &mut egui::Ui,
    selected: bool,
    text: impl Into<egui::WidgetText>,
) -> egui::Response {
    ui.add(UnderlineSelect::new(selected, text))
}

pub(crate) fn selectable_value<Value: PartialEq>(
    ui: &mut egui::Ui,
    current: &mut Value,
    value: Value,
    text: impl Into<egui::WidgetText>,
) -> egui::Response {
    let selected = *current == value;
    let response = selectable(ui, selected, text);
    if response.clicked() && ui.is_enabled() {
        *current = value;
    }
    response
}

/// Modern ghost/chip button: rounded, no L-edge; a soft hover fill,
/// accent fill when pressed, and a focus ring.
pub(crate) struct CornerButton {
    text: egui::WidgetText,
    small: bool,
    icon: bool,
}

impl CornerButton {
    pub(crate) fn new(text: impl Into<egui::WidgetText>) -> Self {
        Self {
            text: text.into(),
            small: false,
            icon: false,
        }
    }

    pub(crate) fn small(mut self) -> Self {
        self.small = true;
        self
    }

    pub(crate) fn icon(mut self) -> Self {
        self.icon = true;
        self.small = true;
        self
    }
}

fn is_sakura_ui(ui: &egui::Ui) -> bool {
    ui.visuals().extreme_bg_color == field_fill(Theme::Sakura)
}

/// (rest fill, hover fill, text) for modern chips.
fn chip_colors(
    ui: &egui::Ui,
    selected: bool,
    hovered: bool,
    pressed: bool,
) -> (egui::Color32, egui::Color32, egui::Color32) {
    let dark = ui.visuals().dark_mode;
    let accent = ui_accent(ui);
    let sakura = is_sakura_ui(ui);
    let base = if selected {
        if dark {
            egui::Color32::from_white_alpha(22)
        } else if sakura {
            egui::Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 24)
        } else {
            egui::Color32::from_black_alpha(16)
        }
    } else if dark {
        egui::Color32::from_white_alpha(8)
    } else if sakura {
        egui::Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 8)
    } else {
        egui::Color32::from_black_alpha(6)
    };
    let hover = ui.visuals().widgets.hovered.bg_fill;
    let pressed_fill = accent;
    let normal_text = if selected {
        accent
    } else {
        ui.visuals().text_color()
    };
    if pressed {
        (pressed_fill, hover, normal_text)
    } else if hovered {
        (base, hover, normal_text)
    } else {
        (base, hover, normal_text)
    }
}

/// Gives an egui submenu button (for example “Recently Opened”) the same
/// chip look as [`CornerButton`], including hover and open states.
pub(crate) fn style_menu_submenu_button(ui: &mut egui::Ui) {
    let (base, hover, normal_text) = chip_colors(ui, false, false, false);
    let accent = ui_accent(ui);
    let style = ui.style_mut();
    style.spacing.button_padding = egui::vec2(11.0, 5.0);
    style.spacing.interact_size.y = 27.0;
    style.visuals.button_frame = true;
    for widget in [
        &mut style.visuals.widgets.inactive,
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.active,
        &mut style.visuals.widgets.open,
    ] {
        widget.corner_radius = egui::CornerRadius::same(7);
        widget.expansion = 0.0;
    }
    style.visuals.widgets.inactive.weak_bg_fill = base;
    style.visuals.widgets.inactive.fg_stroke.color = normal_text;
    style.visuals.widgets.hovered.weak_bg_fill = hover;
    style.visuals.widgets.hovered.fg_stroke.color = normal_text;
    style.visuals.widgets.open.weak_bg_fill = base;
    style.visuals.widgets.open.fg_stroke.color = normal_text;
    style.visuals.widgets.active.weak_bg_fill = accent;
    style.visuals.widgets.active.fg_stroke.color = normal_text;
}

impl egui::Widget for CornerButton {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        let padding = if self.icon {
            egui::vec2(4.0, 1.0)
        } else if self.small {
            egui::vec2(8.0, 2.0)
        } else {
            egui::vec2(11.0, 5.0)
        };
        let wrap = (ui.available_width() - padding.x * 2.0).max(0.0);
        let style = if self.small {
            egui::TextStyle::Small
        } else {
            egui::TextStyle::Button
        };
        let galley = self.text.into_galley(ui, None, wrap, style);
        let mut size = galley.size() + padding * 2.0;
        size.y = size.y.max(if self.small { 22.0 } else { 27.0 });
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        if ui.is_rect_visible(rect) {
            let hovered = ui.is_enabled() && (response.hovered() || response.highlighted());
            let pressed = ui.is_enabled() && response.is_pointer_button_down_on();
            let (base, _hover, _text_color) = chip_colors(ui, false, false, false);
            let accent = ui_accent(ui);
            let radius = egui::CornerRadius::same(if self.small { 5 } else { 7 });
            let stroke = if response.has_focus() {
                egui::Stroke::new(1.5_f32, accent)
            } else {
                egui::Stroke::NONE
            };
            let painter = ui.painter();
            if pressed {
                painter.rect(rect, radius, accent, stroke, egui::StrokeKind::Inside);
            } else {
                painter.rect(rect, radius, base, stroke, egui::StrokeKind::Inside);
                // Pink fill sweep from left to right while hovered; never a
                // darkened hover background. Text stays normal/white.
                let progress = ui.ctx().animate_bool_with_time_and_easing(
                    response.id.with("vpaint_hover_fill"),
                    hovered,
                    0.16,
                    egui::emath::easing::cubic_out,
                );
                if progress > 0.0 {
                    let filled = egui::Rect::from_min_max(
                        rect.min,
                        egui::pos2(rect.min.x + rect.width() * progress, rect.max.y),
                    );
                    let clip = painter.with_clip_rect(filled);
                    clip.rect(
                        rect,
                        radius,
                        accent,
                        egui::Stroke::NONE,
                        egui::StrokeKind::Inside,
                    );
                }
            }
            let color = if ui.is_enabled() {
                ui.visuals().text_color()
            } else {
                ui.visuals().text_color().gamma_multiply(0.45)
            };
            let pos = egui::Align2::LEFT_CENTER
                .align_size_within_rect(galley.size(), rect.shrink2(padding))
                .min;
            painter.galley(pos, galley, color);
        }
        response
    }
}

/// Selection as a modern pill/chip instead of an underline.
struct UnderlineSelect {
    selected: bool,
    text: egui::WidgetText,
}

impl UnderlineSelect {
    fn new(selected: bool, text: impl Into<egui::WidgetText>) -> Self {
        Self {
            selected,
            text: text.into(),
        }
    }
}

impl egui::Widget for UnderlineSelect {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        let padding = egui::vec2(10.0, 4.0);
        let wrap = (ui.available_width() - padding.x * 2.0).max(0.0);
        let galley = self
            .text
            .into_galley(ui, None, wrap, egui::TextStyle::Button);
        let mut size = galley.size() + padding * 2.0;
        size.y = size.y.max(26.0);
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        if ui.is_rect_visible(rect) {
            let hovered = ui.is_enabled() && (response.hovered() || response.highlighted());
            let pressed = ui.is_enabled() && response.is_pointer_button_down_on();
            let (fill, _hover, text_color) = chip_colors(ui, self.selected, hovered, pressed);
            let radius = egui::CornerRadius::same(7);
            let stroke = if response.has_focus() {
                egui::Stroke::new(1.5_f32, ui_accent(ui))
            } else {
                egui::Stroke::NONE
            };
            let painter = ui.painter();
            painter.rect(rect, radius, fill, stroke, egui::StrokeKind::Inside);
            let color = if ui.is_enabled() {
                text_color
            } else {
                ui.visuals().text_color().gamma_multiply(0.45)
            };
            let pos = egui::Align2::LEFT_CENTER
                .align_size_within_rect(galley.size(), rect.shrink2(padding))
                .min;
            painter.galley(pos, galley, color);
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_walk_is_skipped_until_a_slider_is_drawn() {
        assert!(!slider_recolor_needed(false));
        assert!(slider_recolor_needed(true));
    }

    #[test]
    fn font_stamp_does_not_need_a_path_clone_to_match() {
        let path = std::path::Path::new("/tmp/vpaint font.ttf");
        assert_eq!(path_fingerprint(Some(path)), path_fingerprint(Some(path)));
        assert_ne!(path_fingerprint(None), path_fingerprint(Some(path)));
        assert_ne!(
            path_fingerprint(Some(std::path::Path::new("/tmp/other.ttf"))),
            path_fingerprint(Some(path))
        );
    }

    #[test]
    fn radial_font_family_is_registered() {
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            install_ui_font(ctx, UiFont::LatoThin, None);
        });
        // set_fonts takes effect at the start of the following pass.
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let _ = ctx.fonts(|fonts| {
                fonts.layout_no_wrap(
                    "B".to_owned(),
                    crate::radial::radial_font(10.0),
                    egui::Color32::WHITE,
                )
            });
        });
    }

    #[test]
    fn apply_keeps_mode_and_drops_selection_fill() {
        let mut dark = egui::Visuals::dark();
        apply(&mut dark, Theme::Dark, ROSE);
        assert!(dark.dark_mode);
        assert_eq!(dark.selection.bg_fill, egui::Color32::TRANSPARENT);
        assert_eq!(dark.selection.stroke.color, ROSE);
        assert_eq!(dark.window_stroke, egui::Stroke::NONE);
        assert_eq!(dark.widgets.noninteractive.bg_stroke, egui::Stroke::NONE);
        assert_eq!(dark.text_color(), egui::Color32::WHITE);
        assert!(dark.weak_text_color().r() >= 250);
        assert!(toolbar_fill(Theme::Dark).r() < surface_fill(Theme::Dark).r());

        let mut light = egui::Visuals::light();
        apply(&mut light, Theme::Light, BURGUNDY);
        assert!(!light.dark_mode);
        assert_eq!(light.selection.bg_fill, egui::Color32::TRANSPARENT);

        let mut sakura = egui::Visuals::light();
        apply(&mut sakura, Theme::Sakura, BURGUNDY);
        assert!(!sakura.dark_mode);
        assert_eq!(sakura.selection.stroke.color, BURGUNDY);
        assert_eq!(sakura.text_color(), INK);

        let custom = egui::Color32::from_rgb(10, 20, 30);
        apply(&mut sakura, Theme::Sakura, custom);
        assert_eq!(sakura.selection.stroke.color, custom);
        assert_eq!(sakura.hyperlink_color, custom);
    }

    #[test]
    fn fold_width_stays_on_the_rail_until_open() {
        assert!((fold_width(0.0, 188.0) - RAIL_WIDTH).abs() < 1e-4);
        assert!((fold_width(1.0, 188.0) - 188.0).abs() < 1e-4);
        let mid = fold_width(0.5, 188.0);
        assert!(mid > RAIL_WIDTH && mid < 188.0);
    }

    #[test]
    fn heading_rule_never_exceeds_the_floating_panel_width() {
        let rect = egui::Rect::from_min_size(egui::pos2(20.0, 10.0), egui::vec2(50_000.0, 20.0));
        assert_eq!(bounded_heading_right(rect, 240.0), 260.0);
        assert_eq!(bounded_heading_right(rect, 120.0), 140.0);
        let infinite =
            egui::Rect::from_min_size(egui::pos2(20.0, 10.0), egui::vec2(f32::INFINITY, 20.0));
        assert_eq!(bounded_heading_right(infinite, 240.0), 20.0);
    }
}
