//! Bildwähler für „Öffnen“ und „Als Ebene importieren“.
//!
//! Kacheln, Orte, Filter, Dateiname-Vorschläge und eine Vorschau. Die
//! Pixel-Dekodierung läuft in einem Hintergrundthread, damit der Dialog nicht
//! bei jedem Foto stehen bleibt.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui;

use crate::app::{BrowserEntry, EditorApp, FileDialog};

/// Kantenlänge der Vorschau-Textur in Pixeln.
pub(crate) const PICKER_PREVIEW_SIDE: u32 = 256;
/// Dateien darüber bekommen keine automatische Vorschau.
pub(crate) const PICKER_MAX_PREVIEW_BYTES: u64 = 64 * 1024 * 1024;
/// So viele Kacheln werden ohne explizite Auswahl vorbereitet.
pub(crate) const PICKER_MAX_AUTO_THUMBS: usize = 400;
const PICKER_CACHE_CAP: usize = 420;
/// Gleichzeitige Dekodierungen. Ein Thread würde einen Ordner mit 185 Fotos minutenlang leer lassen.
const PICKER_DECODE_PARALLEL: u32 = 4;
const SUGGESTION_LIMIT: usize = 8;
const PICKER_MIN_WIDTH: f32 = 720.0;
const PICKER_MIN_HEIGHT: f32 = 440.0;
const PICKER_DEFAULT_WIDTH: f32 = 960.0;
const PICKER_DEFAULT_HEIGHT: f32 = 640.0;
const PICKER_HARD_MAX_WIDTH: f32 = 1600.0;
const PICKER_HARD_MAX_HEIGHT: f32 = 1200.0;
const PICKER_SCREEN_MARGIN: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct PickerWindowLayout {
    min_size: egui::Vec2,
    default_size: egui::Vec2,
    max_size: egui::Vec2,
}

fn picker_window_layout(screen: egui::Vec2, remembered_width: f32) -> PickerWindowLayout {
    fn screen_limit(value: f32, hard_max: f32) -> f32 {
        if value.is_finite() && value > PICKER_SCREEN_MARGIN + 1.0 {
            hard_max.min(value - PICKER_SCREEN_MARGIN).max(1.0)
        } else {
            hard_max
        }
    }
    let max_size = egui::vec2(
        screen_limit(screen.x, PICKER_HARD_MAX_WIDTH),
        screen_limit(screen.y, PICKER_HARD_MAX_HEIGHT),
    );
    let min_size = egui::vec2(
        PICKER_MIN_WIDTH.min(max_size.x),
        PICKER_MIN_HEIGHT.min(max_size.y),
    );
    let fallback = egui::vec2(
        PICKER_DEFAULT_WIDTH.clamp(min_size.x, max_size.x),
        PICKER_DEFAULT_HEIGHT.clamp(min_size.y, max_size.y),
    );
    let width = if remembered_width.is_finite()
        && remembered_width >= min_size.x
        && remembered_width <= max_size.x
    {
        remembered_width
    } else {
        fallback.x
    };
    PickerWindowLayout {
        min_size,
        default_size: egui::vec2(width, fallback.y),
        max_size,
    }
}

/// Listen- oder Kachelansicht des Bildwählers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BrowserView {
    List,
    Grid,
}

/// Ein Ort in der Seitenleiste.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) label: String,
    pub(crate) path: PathBuf,
}

/// Herunterskalierte Vorschau plus Originalmaße.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RasterPreview {
    pub(crate) source_width: u32,
    pub(crate) source_height: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
}

enum ThumbState {
    Ready(RasterPreview),
    Failed(String),
    Skipped(String),
}

struct ThumbSlot {
    state: ThumbState,
    texture: Option<egui::TextureHandle>,
}

struct DecodeJob {
    generation: u64,
    path: PathBuf,
    max_side: u32,
    max_bytes: u64,
}

struct DecodeDone {
    generation: u64,
    path: PathBuf,
    state: ThumbState,
}

/// Was die Vorschau-Spalte zu einem Pfad sagen kann.
pub(crate) enum PreviewStatus<'a> {
    Missing,
    Pending,
    Ready {
        width: u32,
        height: u32,
        source_width: u32,
        source_height: u32,
    },
    Failed(&'a str),
    Skipped(&'a str),
}

/// Cache plus ein Worker. Texturen entstehen erst auf dem UI-Thread.
pub(crate) struct PickerCache {
    generation: u64,
    thumbs: HashMap<PathBuf, ThumbSlot>,
    wanted: Vec<PathBuf>,
    inflight: Vec<PathBuf>,
    outstanding: u32,
    probe: Option<(PathBuf, Option<(u32, u32)>)>,
    job_txs: Vec<Sender<DecodeJob>>,
    next_worker: usize,
    done_rx: Option<Receiver<DecodeDone>>,
}

impl Default for PickerCache {
    fn default() -> Self {
        Self {
            generation: 0,
            thumbs: HashMap::new(),
            wanted: Vec::new(),
            inflight: Vec::new(),
            outstanding: 0,
            probe: None,
            job_txs: Vec::new(),
            next_worker: 0,
            done_rx: None,
        }
    }
}

impl Drop for PickerCache {
    fn drop(&mut self) {
        self.job_txs.clear();
    }
}

impl PickerCache {
    pub(crate) fn clear(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.thumbs.clear();
        self.wanted.clear();
        self.inflight.clear();
        self.outstanding = 0;
        self.probe = None;
    }

    pub(crate) fn set_wanted(&mut self, wanted: &[PathBuf]) {
        self.wanted = wanted.to_vec();
    }

    pub(crate) fn wanted_len(&self) -> usize {
        self.wanted.len()
    }

    pub(crate) fn is_loading(&self) -> bool {
        self.outstanding > 0
    }

    pub(crate) fn ready_count(&self) -> usize {
        self.wanted
            .iter()
            .filter(|path| {
                matches!(
                    self.thumbs.get(*path).map(|slot| &slot.state),
                    Some(ThumbState::Ready(_))
                )
            })
            .count()
    }

    /// Holt fertige Vorschauen ab und startet höchstens eine neue Dekodierung.
    /// `true`, wenn die UI neu zeichnen soll.
    pub(crate) fn pump(&mut self) -> bool {
        let before = self.thumbs.len();
        self.poll();
        let arrived = self.thumbs.len() != before;
        while (self.outstanding as usize) < PICKER_DECODE_PARALLEL as usize {
            let Some(path) = self
                .wanted
                .iter()
                .find(|path| {
                    !self.thumbs.contains_key(*path)
                        && !self.inflight.iter().any(|item| item == *path)
                })
                .cloned()
            else {
                break;
            };
            self.dispatch(path);
        }
        arrived || self.outstanding > 0
    }

    pub(crate) fn status(&self, path: &Path) -> PreviewStatus<'_> {
        match self.thumbs.get(path).map(|slot| &slot.state) {
            Some(ThumbState::Ready(preview)) => PreviewStatus::Ready {
                width: preview.width,
                height: preview.height,
                source_width: preview.source_width,
                source_height: preview.source_height,
            },
            Some(ThumbState::Failed(message)) => PreviewStatus::Failed(message),
            Some(ThumbState::Skipped(message)) => PreviewStatus::Skipped(message),
            None if self.wanted.iter().any(|item| item == path) => PreviewStatus::Pending,
            None => PreviewStatus::Missing,
        }
    }

    pub(crate) fn texture(&mut self, ctx: &egui::Context, path: &Path) -> Option<egui::TextureId> {
        let slot = self.thumbs.get_mut(path)?;
        let ThumbState::Ready(preview) = &slot.state else {
            return None;
        };
        if slot.texture.is_none() {
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [preview.width as usize, preview.height as usize],
                &preview.rgba,
            );
            slot.texture = Some(ctx.load_texture(
                format!("vpaint-picker-{}", path.display()),
                image,
                egui::TextureOptions::LINEAR,
            ));
        }
        slot.texture.as_ref().map(|texture| texture.id())
    }

    /// Bildmaße aus dem Header, einmal pro Pfad. Kein Pixel-Decode.
    pub(crate) fn probe_size(&mut self, path: &Path) -> Option<(u32, u32)> {
        if let Some((cached, size)) = &self.probe
            && cached == path
        {
            return *size;
        }
        let size = probe_raster_size(path);
        self.probe = Some((path.to_path_buf(), size));
        size
    }

    fn poll(&mut self) {
        let Some(rx) = self.done_rx.as_ref() else {
            return;
        };
        let mut ready = Vec::new();
        while let Ok(done) = rx.try_recv() {
            ready.push(done);
        }
        for done in ready {
            self.inflight.retain(|path| path != &done.path);
            self.outstanding = self.outstanding.saturating_sub(1);
            if done.generation != self.generation {
                continue;
            }
            self.insert_thumb(
                done.path,
                ThumbSlot {
                    state: done.state,
                    texture: None,
                },
            );
        }
    }

    fn insert_thumb(&mut self, path: PathBuf, slot: ThumbSlot) {
        if self.thumbs.len() >= PICKER_CACHE_CAP && !self.thumbs.contains_key(&path) {
            let drop_key = self
                .thumbs
                .keys()
                .find(|key| !self.wanted.contains(key))
                .cloned();
            if let Some(drop_key) = drop_key {
                self.thumbs.remove(&drop_key);
            }
        }
        self.thumbs.insert(path, slot);
    }

    fn ensure_worker(&mut self) {
        if !self.job_txs.is_empty() {
            return;
        }
        let (done_tx, done_rx) = mpsc::channel();
        for _ in 0..PICKER_DECODE_PARALLEL {
            let (job_tx, job_rx) = mpsc::channel();
            let done_tx = done_tx.clone();
            if std::thread::Builder::new()
                .name("vpaint-picker".to_owned())
                .spawn(move || decode_worker(job_rx, done_tx))
                .is_ok()
            {
                self.job_txs.push(job_tx);
            }
        }
        if self.job_txs.is_empty() {
            return;
        }
        self.done_rx = Some(done_rx);
    }

    fn dispatch(&mut self, path: PathBuf) {
        self.ensure_worker();
        let job = DecodeJob {
            generation: self.generation,
            path: path.clone(),
            max_side: PICKER_PREVIEW_SIDE,
            max_bytes: PICKER_MAX_PREVIEW_BYTES,
        };
        self.inflight.push(path.clone());
        let sent = if self.job_txs.is_empty() {
            false
        } else {
            let index = self.next_worker % self.job_txs.len();
            self.next_worker = self.next_worker.wrapping_add(1);
            self.job_txs[index].send(job).is_ok()
        };
        if !sent {
            self.inflight.pop();
            self.job_txs.clear();
            self.done_rx = None;
            let state = load_thumb(&path, PICKER_PREVIEW_SIDE, PICKER_MAX_PREVIEW_BYTES);
            self.insert_thumb(
                path,
                ThumbSlot {
                    state,
                    texture: None,
                },
            );
            return;
        }
        self.outstanding = self.outstanding.saturating_add(1);
    }
}

fn decode_worker(rx: Receiver<DecodeJob>, tx: Sender<DecodeDone>) {
    while let Ok(job) = rx.recv() {
        let state = load_thumb(&job.path, job.max_side, job.max_bytes);
        if tx
            .send(DecodeDone {
                generation: job.generation,
                path: job.path,
                state,
            })
            .is_err()
        {
            break;
        }
    }
}

fn load_thumb(path: &Path, max_side: u32, max_bytes: u64) -> ThumbState {
    let len = match std::fs::metadata(path) {
        Ok(meta) => meta.len(),
        Err(err) => return ThumbState::Failed(format!("not readable: {err}")),
    };
    if len > max_bytes {
        return ThumbState::Skipped(format!("too large for the preview ({})", format_bytes(len)));
    }
    match decode_preview(path, max_side) {
        Ok(preview) => ThumbState::Ready(preview),
        Err(err) => ThumbState::Failed(err),
    }
}

// --------------------------------------------------------------- Pfade/Filter

pub(crate) fn picker_places() -> Vec<Place> {
    let home = crate::app::home_dir();
    let mut places = vec![Place {
        label: "Home".to_owned(),
        path: home.clone(),
    }];
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    let dirs_text = std::fs::read_to_string(config_home.join("user-dirs.dirs")).unwrap_or_default();
    let specs = [
        ("Pictures", "XDG_PICTURES_DIR", &["Bilder", "Pictures"][..]),
        (
            "Desktop",
            "XDG_DESKTOP_DIR",
            &["Desktop", "Schreibtisch"][..],
        ),
        (
            "Documents",
            "XDG_DOCUMENTS_DIR",
            &["Documents", "Documents"][..],
        ),
        ("Downloads", "XDG_DOWNLOAD_DIR", &["Downloads"][..]),
    ];
    for (label, key, fallbacks) in specs {
        let resolved = parse_xdg_user_dir(&dirs_text, key, &home)
            .filter(|path| path.is_dir())
            .or_else(|| {
                fallbacks
                    .iter()
                    .map(|name| home.join(name))
                    .find(|path| path.is_dir())
            });
        if let Some(path) = resolved
            && places.iter().all(|place| place.path != path)
        {
            places.push(Place {
                label: label.to_owned(),
                path,
            });
        }
    }
    places
}

/// `XDG_*_DIR="$HOME/Bilder"` aus `user-dirs.dirs`.
pub(crate) fn parse_xdg_user_dir(text: &str, key: &str, home: &Path) -> Option<PathBuf> {
    let prefix = format!("{key}=");
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let Some(rest) = line.strip_prefix(&prefix) else {
            continue;
        };
        let rest = rest.trim().trim_matches('"');
        if rest.is_empty() {
            continue;
        }
        let expanded = rest.replace("$HOME", &home.display().to_string());
        return Some(PathBuf::from(expanded));
    }
    None
}

/// Klickbare Pfadteile, Wurzel zuerst.
pub(crate) fn breadcrumb(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut parts = Vec::new();
    let mut acc = PathBuf::new();
    if dir.has_root() {
        acc.push(std::path::Component::RootDir);
        parts.push(("/".to_owned(), PathBuf::from("/")));
    }
    for component in dir.components() {
        if let std::path::Component::Normal(name) = component {
            acc.push(name);
            parts.push((name.to_string_lossy().into_owned(), acc.clone()));
        }
    }
    parts
}

pub(crate) fn is_hidden_name(name: &str) -> bool {
    name.starts_with('.')
}

pub(crate) fn picker_visible(
    entries: &[BrowserEntry],
    query: &str,
    show_hidden: bool,
) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            if !show_hidden && is_hidden_name(&entry.name) {
                return None;
            }
            if !query.is_empty() && !entry.name.to_lowercase().contains(&query) {
                return None;
            }
            Some(index)
        })
        .collect()
}

/// Präfix-Treffer zuerst, dann Teilstring. Leer oder mit `/` → keine Vorschläge.
pub(crate) fn filename_suggestions(
    entries: &[BrowserEntry],
    typed: &str,
    show_hidden: bool,
) -> Vec<usize> {
    let typed = typed.trim();
    if typed.is_empty() || typed.contains('/') || typed.contains('\\') {
        return Vec::new();
    }
    let reveal_hidden = show_hidden || typed.starts_with('.');
    let needle = typed.to_lowercase();
    let mut prefix = Vec::new();
    let mut contains = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        if !reveal_hidden && is_hidden_name(&entry.name) {
            continue;
        }
        let name = entry.name.to_lowercase();
        if name.starts_with(&needle) {
            prefix.push(index);
        } else if name.contains(&needle) {
            contains.push(index);
        }
    }
    prefix.truncate(SUGGESTION_LIMIT);
    let room = SUGGESTION_LIMIT.saturating_sub(prefix.len());
    contains.truncate(room);
    prefix.extend(contains);
    prefix
}

/// Einziger Präfix-Treffer wird übernommen, sonst das gemeinsame Präfix, wenn
/// es länger als die Eingabe ist.
pub(crate) fn tab_completion(typed: &str, names: &[&str]) -> Option<String> {
    let typed = typed.trim();
    if typed.is_empty() || typed.contains('/') || typed.contains('\\') {
        return None;
    }
    let needle = typed.to_lowercase();
    let matches: Vec<&str> = names
        .iter()
        .copied()
        .filter(|name| name.to_lowercase().starts_with(&needle))
        .collect();
    match matches.as_slice() {
        [] => None,
        [only] => Some((*only).to_owned()),
        [first, rest @ ..] => {
            let first_chars: Vec<char> = first.chars().collect();
            let mut common = first_chars.len();
            for name in rest {
                let chars: Vec<char> = name.chars().collect();
                let mut index = 0;
                while index < common
                    && index < chars.len()
                    && chars[index].eq_ignore_ascii_case(&first_chars[index])
                {
                    index += 1;
                }
                common = index;
            }
            if common <= typed.chars().count() {
                None
            } else {
                Some(first_chars[..common].iter().collect())
            }
        }
    }
}

pub(crate) fn move_index(current: Option<usize>, len: usize, delta: i32) -> usize {
    if len == 0 {
        return 0;
    }
    let current = current.unwrap_or(0).min(len - 1) as i64;
    let next = (current + i64::from(delta)).clamp(0, len as i64 - 1);
    next as usize
}

pub(crate) fn is_picker_previewable(name: &str) -> bool {
    matches!(
        extension_of(name).as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif" | "vpaint" | "pdn"
    )
}

pub(crate) fn kind_label(name: &str, is_dir: bool) -> &'static str {
    if is_dir {
        return "Folder";
    }
    match extension_of(name).as_str() {
        "png" => "PNG",
        "jpg" | "jpeg" => "JPEG",
        "webp" => "WebP",
        "bmp" => "BMP",
        "gif" => "GIF",
        "vpaint" => "Projekt",
        "pdn" => "Paint.NET",
        "pdf" => "PDF",
        _ => "File",
    }
}

pub(crate) fn truncate_name(name: &str, max_chars: usize) -> String {
    let count = name.chars().count();
    if count <= max_chars {
        return name.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = name.chars().take(keep).collect();
    out.push('…');
    out
}

pub(crate) fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / MIB)
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// UTC `YYYY-MM-DD HH:MM`. Tage seit 1970-01-01, Howard-Hinnant-Kalender.
pub(crate) fn format_unix_utc(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400) as u32;
    let hour = tod / 3600;
    let min = (tod % 3600) / 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{min:02}")
}

fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let mut year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    (year as i32, month as u32, day as u32)
}

pub(crate) fn format_modified(time: SystemTime) -> String {
    let Ok(duration) = time.duration_since(UNIX_EPOCH) else {
        return "unbekannt".to_owned();
    };
    let secs = i64::try_from(duration.as_secs()).unwrap_or(i64::MAX);
    format_local_from_unix(secs)
}

fn format_local_from_unix(secs: i64) -> String {
    #[repr(C)]
    struct LibcTm {
        tm_sec: i32,
        tm_min: i32,
        tm_hour: i32,
        tm_mday: i32,
        tm_mon: i32,
        tm_year: i32,
        tm_wday: i32,
        tm_yday: i32,
        tm_isdst: i32,
        tm_gmtoff: i64,
        tm_zone: *const std::ffi::c_char,
    }
    unsafe extern "C" {
        fn localtime_r(timep: *const i64, result: *mut LibcTm) -> *mut LibcTm;
    }
    unsafe {
        let mut tm = std::mem::zeroed::<LibcTm>();
        if localtime_r(&secs, &mut tm).is_null() {
            return format_unix_utc(secs);
        }
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            tm.tm_year.saturating_add(1900),
            tm.tm_mon.saturating_add(1),
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min
        )
    }
}

struct FileFacts {
    len: u64,
    modified: Option<SystemTime>,
    is_dir: bool,
}

fn file_facts(path: &Path) -> Option<FileFacts> {
    let meta = std::fs::metadata(path).ok()?;
    Some(FileFacts {
        len: meta.len(),
        modified: meta.modified().ok(),
        is_dir: meta.is_dir(),
    })
}

fn extension_of(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

pub(crate) fn decode_preview(path: &Path, max_side: u32) -> Result<RasterPreview, String> {
    let ext = extension_of(
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(""),
    );
    if ext == "vpaint" || ext == "pdn" {
        let doc = crate::actions::load_document(path)
            .map_err(|err| format!("Preview not possible: {err}"))?;
        return preview_from_surface(&doc.composite(), max_side);
    }
    match decode_raster(path, max_side) {
        Ok(preview) => Ok(preview),
        Err(err) => match vpaint_io::load_image(path) {
            Ok(doc) => preview_from_surface(&doc.composite(), max_side),
            Err(_) => Err(err),
        },
    }
}

fn preview_from_surface(
    surface: &vpaint_core::Surface,
    max_side: u32,
) -> Result<RasterPreview, String> {
    let source_width = surface.width();
    let source_height = surface.height();
    if source_width == 0 || source_height == 0 {
        return Err("empty image".to_owned());
    }
    let (width, height) = fit_side(source_width, source_height, max_side.max(1));
    let small = surface.resampled(
        width,
        height,
        vpaint_core::surface::ResampleFilter::Bilinear,
    );
    Ok(RasterPreview {
        source_width,
        source_height,
        width: small.width(),
        height: small.height(),
        rgba: small.as_bytes().to_vec(),
    })
}

fn decode_raster(path: &Path, max_side: u32) -> Result<RasterPreview, String> {
    let file = std::fs::File::open(path).map_err(|err| format!("not readable: {err}"))?;
    let mut reader = image::ImageReader::new(std::io::BufReader::new(file))
        .with_guessed_format()
        .map_err(|err| format!("Format not recognized: {err}"))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(vpaint_io::MAX_IMAGE_DIMENSION);
    limits.max_image_height = Some(vpaint_io::MAX_IMAGE_DIMENSION);
    limits.max_alloc = Some(vpaint_io::MAX_DECODED_BYTES);
    reader.limits(limits);
    let image = reader
        .decode()
        .map_err(|err| format!("Dekodierung fehlgeschlagen: {err}"))?;
    let source_width = image.width();
    let source_height = image.height();
    if source_width == 0 || source_height == 0 {
        return Err("empty image".to_owned());
    }
    let (width, height) = fit_side(source_width, source_height, max_side.max(1));
    let rgba = if width == source_width && height == source_height {
        image.into_rgba8().into_raw()
    } else {
        image::imageops::thumbnail(&image, width, height).into_raw()
    };
    Ok(RasterPreview {
        source_width,
        source_height,
        width,
        height,
        rgba,
    })
}

fn probe_raster_size(path: &Path) -> Option<(u32, u32)> {
    let ext = extension_of(
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(""),
    );
    if !matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif"
    ) {
        return None;
    }
    image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
}

pub(crate) fn fit_side(width: u32, height: u32, max_side: u32) -> (u32, u32) {
    let max_side = max_side.max(1);
    if width == 0 || height == 0 {
        return (1, 1);
    }
    if width <= max_side && height <= max_side {
        return (width, height);
    }
    let scale = max_side as f32 / width.max(height) as f32;
    let fitted_width = ((width as f32) * scale).round().max(1.0) as u32;
    let fitted_height = ((height as f32) * scale).round().max(1.0) as u32;
    (
        fitted_width.min(max_side).max(1),
        fitted_height.min(max_side).max(1),
    )
}

fn wanted_preview_paths(
    dir: &Path,
    entries: &[BrowserEntry],
    visible: &[usize],
    filename: &str,
) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if !filename.is_empty()
        && let Some(entry) = entries
            .iter()
            .find(|entry| entry.name.eq_ignore_ascii_case(filename))
    {
        push_preview_path(&mut paths, dir, entry);
    }
    for index in visible {
        if paths.len() >= PICKER_MAX_AUTO_THUMBS {
            break;
        }
        push_preview_path(&mut paths, dir, &entries[*index]);
    }
    paths
}

fn push_preview_path(paths: &mut Vec<PathBuf>, dir: &Path, entry: &BrowserEntry) {
    if entry.is_dir || !is_picker_previewable(&entry.name) {
        return;
    }
    let path = dir.join(&entry.name);
    if !paths.contains(&path) {
        paths.push(path);
    }
}

fn entry_selected(entry: &BrowserEntry, filename: &str) -> bool {
    let filename = filename.trim();
    !filename.is_empty() && entry.name.eq_ignore_ascii_case(filename)
}

// ------------------------------------------------------------------- Zeichen

enum TileFace {
    Image(egui::TextureId, f32, f32),
    Label(&'static str),
}

fn unit_uv() -> egui::Rect {
    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0))
}

fn fitted_rect(bounds: egui::Rect, width: f32, height: f32) -> egui::Rect {
    if width <= 0.0 || height <= 0.0 || bounds.width() <= 1.0 || bounds.height() <= 1.0 {
        return bounds;
    }
    let aspect = width / height;
    let bounds_aspect = bounds.width() / bounds.height();
    let size = if bounds_aspect > aspect {
        egui::vec2(bounds.height() * aspect, bounds.height())
    } else {
        egui::vec2(bounds.width(), bounds.width() / aspect)
    };
    egui::Rect::from_center_size(bounds.center(), size)
}

fn paint_checker(painter: &egui::Painter, texture: &egui::TextureHandle, rect: egui::Rect) {
    let cell = 8.0;
    painter.image(
        texture.id(),
        rect,
        egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(rect.width() / cell, rect.height() / cell),
        ),
        egui::Color32::WHITE,
    );
}

fn paint_tile(ui: &egui::Ui, rect: egui::Rect, selected: bool, name: &str, face: &TileFace) {
    let painter = ui.painter();
    let visuals = ui.visuals();
    painter.rect_filled(rect, 4.0, visuals.extreme_bg_color);
    if selected {
        painter.rect_stroke(
            rect,
            4.0,
            visuals.selection.stroke,
            egui::StrokeKind::Inside,
        );
    }
    let thumb = egui::Rect::from_min_size(rect.min + egui::vec2(8.0, 6.0), egui::vec2(84.0, 78.0));
    painter.rect_filled(thumb, 2.0, visuals.faint_bg_color);
    match face {
        TileFace::Image(id, width, height) => {
            let fitted = fitted_rect(thumb.shrink(2.0), *width, *height);
            painter.image(*id, fitted, unit_uv(), egui::Color32::WHITE);
        }
        TileFace::Label(text) => {
            painter.text(
                thumb.center(),
                egui::Align2::CENTER_CENTER,
                *text,
                egui::TextStyle::Body.resolve(ui.style()),
                visuals.text_color(),
            );
        }
    }
    painter.text(
        egui::pos2(rect.center().x, rect.bottom() - 4.0),
        egui::Align2::CENTER_BOTTOM,
        truncate_name(name, 14),
        egui::TextStyle::Small.resolve(ui.style()),
        if selected {
            visuals.selection.stroke.color
        } else {
            visuals.text_color()
        },
    );
}

impl EditorApp {
    pub(crate) fn image_picker_dialog(&mut self, ctx: &egui::Context, kind: FileDialog) {
        let entries = self.browser_entries.clone();
        let dir = self.browser_dir.clone();
        let error = self.browser_error.clone();
        let places = picker_places();
        let visible = picker_visible(&entries, &self.browser_query, self.browser_show_hidden);
        let wanted = wanted_preview_paths(&dir, &entries, &visible, self.browser_filename.trim());
        self.picker.set_wanted(&wanted);
        if self.picker.pump() {
            ctx.request_repaint();
        }

        let mut window_open = true;
        let mut submit = false;
        let mut cancel = false;
        let mut navigate: Option<PathBuf> = None;
        let mut reload = false;
        let text_id = egui::Id::new("vpaint_picker_filename");
        let filter_id = egui::Id::new("vpaint_picker_filter");
        let text_had_focus = ctx.memory(|mem| mem.has_focus(text_id));
        let filter_had_focus = ctx.memory(|mem| mem.has_focus(filter_id));
        if self.browser_focus_name {
            ctx.memory_mut(|mem| mem.request_focus(text_id));
            self.browser_focus_name = false;
        }
        if text_had_focus {
            let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
            let tab_pressed = ctx.input(|input| input.key_pressed(egui::Key::Tab));
            if tab_pressed && let Some(completed) = tab_completion(&self.browser_filename, &names) {
                ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Tab));
                self.browser_filename = completed;
            } else if ctx.input(|input| input.key_pressed(egui::Key::ArrowDown)) {
                let suggestions = filename_suggestions(
                    &entries,
                    &self.browser_filename,
                    self.browser_show_hidden,
                );
                if let Some(index) = suggestions.first() {
                    ctx.input_mut(|input| {
                        input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown);
                    });
                    self.browser_filename = entries[*index].name.clone();
                }
            }
        }

        let window_layout =
            picker_window_layout(ctx.screen_rect().size(), self.picker_dialog_width);
        let _picker_response = egui::Window::new(kind.title())
            .id(egui::Id::new("vpaint_image_picker"))
            .collapsible(false)
            .resizable(true)
            .min_size(window_layout.min_size)
            .max_size(window_layout.max_size)
            .default_size(window_layout.default_size)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                // Never feed the remembered/available window width back as a
                // fixed content width: egui Resize would treat it as minimum
                // content size, growing the window and preventing shrinking.
                ui.set_clip_rect(ui.max_rect());
                ui.label(match kind {
                    FileDialog::ImportLayer => {
                        "Choose an image. Tab completes, double-click imports, Esc cancels."
                    }
                    _ => "Choose an image or project. Tab completes, double-click opens, Esc cancels.",
                });
                ui.weak(format!("Angezeigt: {}", kind.extensions().join(", ")));
                if let Some(error) = &error {
                    let chars = (ui.available_width() / 7.0).floor().clamp(24.0, 160.0) as usize;
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 110, 110),
                        format!("⚠ {}", truncate_name(error, chars)),
                    )
                    .on_hover_text(error);
                }
                if let Some(path) = self.recent_folder_bar(ui) {
                    navigate = Some(path);
                }
                ui.separator();
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    ui.weak("Tab completes · ↑↓←→ select · Enter opens · Esc cancels");
                    // In a bottom_up layout later widgets sit above earlier
                    // ones; reserve breathing room so the shortcut hint never
                    // touches the Open/Cancel row.
                    ui.add_space(6.0);
                    let target = crate::app::browser_target_path(&dir, self.browser_filename.trim());
                    let confirm = if target.is_dir() {
                        "Open"
                    } else {
                        kind.confirm_label()
                    };
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                !self.browser_filename.trim().is_empty(),
                                crate::theme::CornerButton::new(confirm),
                            )
                            .clicked()
                        {
                            submit = true;
                        }
                        if crate::theme::button(ui, "Cancel").clicked() {
                            cancel = true;
                        }
                    });
                    ui.add_space(2.0);
                    if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                        cancel = true;
                    }
                    let target_text = target.display().to_string();
                    let chars = (ui.available_width() / 7.0).floor().clamp(24.0, 160.0) as usize;
                    ui.weak(format!("Target: {}", truncate_name(&target_text, chars)))
                        .on_hover_text(&target_text);
                    if ctx.memory(|mem| mem.has_focus(text_id)) {
                        let suggestions = filename_suggestions(
                            &entries,
                            &self.browser_filename,
                            self.browser_show_hidden,
                        );
                        if !suggestions.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                ui.weak("Suggestions:");
                                for index in suggestions {
                                    let entry = &entries[index];
                                        let label = if entry.is_dir {
                                            format!("{}/", entry.name)
                                        } else {
                                            entry.name.clone()
                                        };
                                        if crate::theme::small_button(ui, truncate_name(&label, 48))
                                            .on_hover_text(&label)
                                            .clicked()
                                        {
                                        self.browser_filename = entry.name.clone();
                                    }
                                }
                            });
                            ui.weak("Tab completes, ↓ takes the first suggestion.");
                        }
                    }
                    ui.horizontal(|ui| {
                        ui.label("File name:");
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut self.browser_filename)
                                .id(text_id)
                                .hint_text("bild.png")
                                .desired_width(ui.available_width().clamp(120.0, 480.0)),
                        );
                        if response.lost_focus()
                            && ui.input(|input| input.key_pressed(egui::Key::Enter))
                        {
                            submit = true;
                        }
                    });
                    ui.separator();
                    let columns_h = ui.available_height().max(160.0);
                    let available_width = ui.available_width();
                    let full = if available_width.is_finite() {
                        available_width.max(1.0)
                    } else {
                        window_layout.default_size.x
                    };
                    let places_w = 156.0;
                    let preview_w = 240.0;
                    let center_w = (full - places_w - preview_w - 28.0).max(180.0);
                    egui::ScrollArea::horizontal()
                        .id_salt("vpaint_picker_columns")
                        .auto_shrink([false, false])
                        .max_height(columns_h)
                        .show(ui, |ui| {
                            ui.allocate_ui_with_layout(
                                egui::vec2(full, columns_h),
                                egui::Layout::left_to_right(egui::Align::TOP),
                                |ui| {
                    ui.set_clip_rect(ui.max_rect());
                    ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(places_w);
                        ui.set_max_height(columns_h);
                        egui::ScrollArea::vertical()
                            .id_salt("vpaint_picker_places")
                            .max_height(columns_h)
                            .show(ui, |ui| {
                        ui.label(egui::RichText::new("Orte").strong().color(ui.visuals().selection.stroke.color));
                        for place in &places {
                            if crate::theme::selectable(ui, place.path == dir, &place.label)
                                .clicked()
                            {
                                navigate = Some(place.path.clone());
                            }
                        }
                            });
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.set_width(center_w);
                        ui.set_max_height(columns_h);
                        ui.horizontal(|ui| {
                            if ui
                                .button("↑")
                                .on_hover_text("Parent directory")
                                .clicked()
                                && let Some(parent) = crate::app::browser_parent_dir(&dir)
                            {
                                navigate = Some(parent);
                            }
                            if crate::theme::button(ui, "Refresh").clicked() {
                                reload = true;
                            }
                            crate::theme::selectable_value(ui, &mut self.browser_view, BrowserView::Grid, "Tile");
                            crate::theme::selectable_value(ui, &mut self.browser_view, BrowserView::List, "Liste");
                            ui.checkbox(&mut self.browser_show_hidden, "Versteckte");
                        });
                        ui.horizontal(|ui| {
                            ui.label("Filter:");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.browser_query)
                                    .id(filter_id)
                                    .hint_text("Name contains…")
                                    .desired_width(220.0),
                            );
                            if crate::theme::button(ui, "×").on_hover_text("Clear filter").clicked() {
                                self.browser_query.clear();
                            }
                            if self.picker.wanted_len() > 0 {
                                if self.picker.is_loading() {
                                    ui.spinner();
                                }
                                ui.weak(format!(
                                    "Preview {}/{}",
                                    self.picker.ready_count(),
                                    self.picker.wanted_len()
                                ));
                            }
                        });
                        egui::ScrollArea::horizontal()
                            .id_salt("vpaint_picker_crumbs")
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let crumbs = breadcrumb(&dir);
                                    for (index, (label, path)) in crumbs.iter().enumerate() {
                                        if index > 0 {
                                            ui.weak("/");
                                        }
                                        if index + 1 == crumbs.len() {
                                            ui.label(label);
                                        } else if ui.link(label).clicked() {
                                            navigate = Some(path.clone());
                                        }
                                    }
                                });
                            });
                        let grid_cols = if self.browser_view == BrowserView::List {
                            1
                        } else {
                            ((ui.available_width() + 6.0) / 106.0).floor().max(1.0) as usize
                        };
                        let mut scroll_name = None;
                        if !text_had_focus && !filter_had_focus && !visible.is_empty() {
                            let delta = ui.input(|input| {
                                if input.key_pressed(egui::Key::ArrowLeft) {
                                    -1
                                } else if input.key_pressed(egui::Key::ArrowRight) {
                                    1
                                } else if input.key_pressed(egui::Key::ArrowUp) {
                                    -(grid_cols as i32)
                                } else if input.key_pressed(egui::Key::ArrowDown) {
                                    grid_cols as i32
                                } else {
                                    0
                                }
                            });
                            if delta != 0 {
                                let current = visible.iter().position(|index| {
                                    entries[*index]
                                        .name
                                        .eq_ignore_ascii_case(self.browser_filename.trim())
                                });
                                let next = move_index(current, visible.len(), delta);
                                self.browser_filename = entries[visible[next]].name.clone();
                                scroll_name = Some(self.browser_filename.clone());
                            }
                            if ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                                submit = true;
                            }
                        }
                        let list_h = (ui.available_height() - 22.0).clamp(80.0, columns_h);
                        egui::ScrollArea::vertical()
                            .id_salt("vpaint_picker_files")
                            .max_height(list_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                if visible.is_empty() {
                                    ui.weak("(no matching entries)");
                                    return;
                                }
                                if self.browser_view == BrowserView::Grid {
                                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                    ui.horizontal_wrapped(|ui| {
                                        for index in &visible {
                                            let entry = &entries[*index];
                                            let (rect, response) = ui.allocate_exact_size(
                                                egui::vec2(100.0, 118.0),
                                                egui::Sense::click(),
                                            );
                                            let face = self.tile_face(ctx, &dir, entry);
                                            if ui.is_rect_visible(rect) {
                                                paint_tile(
                                                    ui,
                                                    rect,
                                                    entry_selected(entry, &self.browser_filename),
                                                    &entry.name,
                                                    &face,
                                                );
                                            }
                                            let response = response.on_hover_text(&entry.name);
                                            if scroll_name.as_deref() == Some(entry.name.as_str()) {
                                                response.scroll_to_me(Some(egui::Align::Center));
                                            }
                                            self.apply_entry_click(
                                                ui,
                                                &response,
                                                text_id,
                                                &dir,
                                                entry,
                                                &mut navigate,
                                                &mut submit,
                                            );
                                        }
                                    });
                                } else {
                                    for index in &visible {
                                        let entry = &entries[*index];
                                        let selected = entry_selected(entry, &self.browser_filename);
                                        let label = if entry.is_dir {
                                            format!("{}/  {}", entry.name, kind_label(&entry.name, true))
                                        } else {
                                            format!(
                                                "{}  {}",
                                                entry.name,
                                                kind_label(&entry.name, false)
                                            )
                                        };
                                        ui.horizontal(|ui| {
                                            let (rect, _) = ui.allocate_exact_size(
                                                egui::vec2(36.0, 28.0),
                                                egui::Sense::hover(),
                                            );
                                            let face = self.tile_face(ctx, &dir, entry);
                                            paint_mini(ui, rect, &face);
                                            let response = crate::theme::selectable(
                                                ui,
                                                selected,
                                                truncate_name(&label, 96),
                                            )
                                            .on_hover_text(&label);
                                            if scroll_name.as_deref() == Some(entry.name.as_str()) {
                                                response.scroll_to_me(Some(egui::Align::Center));
                                            }
                                            self.apply_entry_click(
                                                ui,
                                                &response,
                                                text_id,
                                                &dir,
                                                entry,
                                                &mut navigate,
                                                &mut submit,
                                            );
                                        });
                                    }
                                }
                            });
                        ui.weak(format!("{} entries", visible.len()));
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.set_width(preview_w);
                        ui.set_max_height(columns_h);
                        self.preview_column(ui, ctx, &dir);
                    });
                });
                        },
                            );
                        });
                });
            });
        // Deliberately do not write response.rect.width() back into the app or
        // Window::default_size: that is an outer width, while Resize expects an
        // inner default. Feeding it back adds the window margin every frame.
        // egui's Resize state owns the live size and remembers user resizing.

        if reload {
            self.refresh_browser(kind);
        }
        if let Some(path) = navigate {
            self.browser_navigate(path, kind);
        }
        if submit {
            self.browser_submit(kind);
        } else if cancel || !window_open {
            self.dialog = None;
            self.picker.clear();
            self.browser_query.clear();
            self.browser_show_hidden = false;
        }
    }

    fn tile_face(&mut self, ctx: &egui::Context, dir: &Path, entry: &BrowserEntry) -> TileFace {
        if entry.is_dir {
            return TileFace::Label("Folder");
        }
        if !is_picker_previewable(&entry.name) {
            return TileFace::Label("File");
        }
        let path = dir.join(&entry.name);
        match self.picker.status(&path) {
            PreviewStatus::Ready { width, height, .. } => {
                if let Some(id) = self.picker.texture(ctx, &path) {
                    TileFace::Image(id, width as f32, height as f32)
                } else {
                    TileFace::Label("…")
                }
            }
            PreviewStatus::Failed(_) => TileFace::Label("!"),
            PreviewStatus::Skipped(_) => TileFace::Label("large"),
            PreviewStatus::Pending | PreviewStatus::Missing => TileFace::Label("…"),
        }
    }

    fn apply_entry_click(
        &mut self,
        ui: &mut egui::Ui,
        response: &egui::Response,
        text_id: egui::Id,
        dir: &Path,
        entry: &BrowserEntry,
        navigate: &mut Option<PathBuf>,
        submit: &mut bool,
    ) {
        if response.double_clicked() {
            self.browser_filename = entry.name.clone();
            if entry.is_dir {
                *navigate = Some(dir.join(&entry.name));
            } else {
                *submit = true;
            }
        } else if response.clicked() {
            self.browser_filename = entry.name.clone();
            ui.memory_mut(|mem| mem.surrender_focus(text_id));
        }
    }

    fn preview_column(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, dir: &Path) {
        ui.label(egui::RichText::new("Preview").strong());
        let filename = self.browser_filename.trim().to_owned();
        if filename.is_empty() {
            ui.weak("Click an image or type a name.");
            return;
        }
        let target = crate::app::browser_target_path(dir, &filename);
        ui.label(truncate_name(&filename, 28))
            .on_hover_text(&filename);
        let Some(facts) = file_facts(&target) else {
            ui.weak("Not in this folder.");
            return;
        };
        if facts.is_dir {
            ui.label("Folder");
            ui.weak("Open switches to the folder.");
            return;
        }
        ui.label(kind_label(&filename, false));
        ui.label(format_bytes(facts.len));
        if let Some(modified) = facts.modified {
            ui.weak(format_modified(modified));
        }
        match self.picker.status(&target) {
            PreviewStatus::Ready {
                width,
                height,
                source_width,
                source_height,
            } => {
                ui.label(format!("{source_width}×{source_height}"));
                if let Some(id) = self.picker.texture(ctx, &target) {
                    paint_preview_image(ui, &self.checker_texture, id, width as f32, height as f32);
                }
            }
            PreviewStatus::Pending => {
                if let Some((width, height)) = self.picker.probe_size(&target) {
                    ui.label(format!("{width}×{height}"));
                }
                ui.weak("Generating preview…");
            }
            PreviewStatus::Failed(message) => {
                ui.colored_label(egui::Color32::from_rgb(255, 110, 110), message);
            }
            PreviewStatus::Skipped(message) => {
                ui.weak(message);
            }
            PreviewStatus::Missing => {
                if let Some((width, height)) = self.picker.probe_size(&target) {
                    ui.label(format!("{width}×{height}"));
                }
                ui.weak("No preview yet.");
            }
        }
    }
}

fn paint_mini(ui: &egui::Ui, rect: egui::Rect, face: &TileFace) {
    let painter = ui.painter();
    painter.rect_filled(rect, 2.0, ui.visuals().extreme_bg_color);
    match face {
        TileFace::Image(id, width, height) => {
            let fitted = fitted_rect(rect.shrink(1.0), *width, *height);
            painter.image(*id, fitted, unit_uv(), egui::Color32::WHITE);
        }
        TileFace::Label(text) => {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                *text,
                egui::TextStyle::Small.resolve(ui.style()),
                ui.visuals().text_color(),
            );
        }
    }
}

fn paint_preview_image(
    ui: &mut egui::Ui,
    checker: &egui::TextureHandle,
    texture: egui::TextureId,
    width: f32,
    height: f32,
) {
    let (well, _) = ui.allocate_exact_size(egui::vec2(220.0, 200.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(well, 2.0, ui.visuals().extreme_bg_color);
    let fitted = fitted_rect(well.shrink(8.0), width, height);
    paint_checker(painter, checker, fitted);
    painter.image(texture, fitted, unit_uv(), egui::Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use super::*;

    fn entry(name: &str, is_dir: bool) -> BrowserEntry {
        BrowserEntry {
            name: name.to_owned(),
            is_dir,
        }
    }

    #[test]
    fn filter_hides_dotfiles_unless_asked() {
        let entries = vec![
            entry(".git", true),
            entry("bild.png", false),
            entry("Album", true),
        ];
        assert_eq!(picker_visible(&entries, "", false), vec![1, 2]);
        assert_eq!(picker_visible(&entries, "git", true), vec![0]);
        assert_eq!(picker_visible(&entries, "BILD", false), vec![1]);
    }

    #[test]
    fn suggestions_prefer_prefix_and_skip_paths() {
        let entries = vec![
            entry("Alpha.png", false),
            entry("album", true),
            entry("beta.PNG", false),
        ];
        assert!(filename_suggestions(&entries, "", false).is_empty());
        assert!(filename_suggestions(&entries, "ordner/a", false).is_empty());
        assert_eq!(filename_suggestions(&entries, "a", false), vec![0, 1, 2]);
        assert_eq!(filename_suggestions(&entries, "alp", false), vec![0]);
        assert_eq!(
            tab_completion("alp", &["Alpha.png", "album"]),
            Some("Alpha.png".to_owned())
        );
        assert_eq!(
            tab_completion("a", &["Alpha.png", "album"]),
            Some("Al".to_owned())
        );
        assert_eq!(
            tab_completion("Al", &["Alpha.png", "Alpine.png"]),
            Some("Alp".to_owned())
        );
    }

    #[test]
    fn auto_thumbs_cover_a_downloads_folder() {
        let visible: Vec<usize> = (0..185).collect();
        let mut entries = Vec::new();
        for index in 0..185 {
            entries.push(BrowserEntry {
                name: format!("{index}.jpg"),
                is_dir: false,
            });
        }
        let wanted = wanted_preview_paths(Path::new("/tmp"), &entries, &visible, "");
        assert_eq!(wanted.len(), 185);
        assert!(PICKER_MAX_AUTO_THUMBS >= 185);
    }

    #[test]
    fn breadcrumb_and_fit_and_bytes() {
        let crumbs = breadcrumb(Path::new("/tmp/a"));
        assert_eq!(crumbs[0].0, "/");
        assert_eq!(crumbs[1], ("tmp".to_owned(), PathBuf::from("/tmp")));
        assert_eq!(crumbs[2].1, PathBuf::from("/tmp/a"));
        assert_eq!(fit_side(100, 50, 10), (10, 5));
        assert_eq!(fit_side(10, 10, 32), (10, 10));
        assert_eq!(fit_side(0, 8, 4), (1, 1));
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(1024 * 1024), "1.0 MB");
        assert_eq!(format_unix_utc(0), "1970-01-01 00:00");
        assert_eq!(format_unix_utc(86_400), "1970-01-02 00:00");
        let local = format_modified(SystemTime::now());
        assert!(local.len() >= 16, "{local}");
        assert!(local.contains('-'), "{local}");
        assert_eq!(move_index(Some(0), 4, -1), 0);
        assert_eq!(move_index(None, 4, 2), 2);
        assert_eq!(move_index(Some(3), 4, 5), 3);
    }

    #[test]
    fn picker_window_layout_sanitizes_width_and_allows_both_resize_directions() {
        let screen = egui::vec2(1600.0, 1000.0);
        let normal = picker_window_layout(screen, 960.0);
        assert_eq!(normal.min_size, egui::vec2(720.0, 440.0));
        assert_eq!(normal.default_size, egui::vec2(960.0, 640.0));
        assert_eq!(normal.max_size, egui::vec2(1576.0, 976.0));
        assert_eq!(picker_window_layout(screen, 760.0).default_size.x, 760.0);
        assert_eq!(picker_window_layout(screen, 1400.0).default_size.x, 1400.0);
        for poisoned in [f32::NAN, f32::INFINITY, -1.0, 0.0, 1999.0, 2500.0] {
            assert_eq!(
                picker_window_layout(screen, poisoned).default_size,
                normal.default_size
            );
        }
        let small = picker_window_layout(egui::vec2(640.0, 480.0), 2500.0);
        assert_eq!(small.min_size, egui::vec2(616.0, 440.0));
        assert_eq!(small.max_size, egui::vec2(616.0, 456.0));
        assert_eq!(small.default_size, egui::vec2(616.0, 456.0));
    }

    #[test]
    fn picker_window_width_stays_stable_with_long_and_changing_content() {
        let ctx = egui::Context::default();
        let mut app = EditorApp::test_new(vpaint_core::Document::new(4, 4));
        app.picker_dialog_width = 2500.0;
        app.browser_dir = PathBuf::from("/tmp").join("very-long-folder".repeat(40));
        app.browser_filename = format!("{}.txt", "selected-file".repeat(40));
        app.browser_entries = vec![entry(&format!("{}.txt", "file-name".repeat(80)), false)];
        let screen = egui::vec2(1400.0, 900.0);
        let id = egui::Id::new("vpaint_image_picker");
        let mut widths = Vec::new();
        for frame in 0..7 {
            if frame == 3 {
                app.browser_entries = (0..20)
                    .map(|index| entry(&format!("{index}-{}.txt", "changed".repeat(30)), false))
                    .collect();
                app.browser_query = "changed".to_owned();
            }
            if frame == 4 {
                app.browser_dir = PathBuf::from("/tmp").join("another-folder".repeat(50));
                app.browser_filename = format!("{}.png", "renamed-target".repeat(40));
            }
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen)),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| app.image_picker_dialog(ctx, FileDialog::Open));
            let rect = ctx
                .memory(|memory| memory.area_rect(id))
                .expect("picker area");
            assert!(rect.width().is_finite() && rect.width() > 0.0);
            assert!(rect.width() <= 1376.0, "frame {frame}: {}", rect.width());
            widths.push(rect.width());
        }
        let settled = widths[1];
        for (frame, width) in widths.into_iter().enumerate().skip(2) {
            assert!(
                (width - settled).abs() < 0.01,
                "width changed at frame {frame}: {width} vs {settled}"
            );
        }
    }

    #[test]
    fn xdg_user_dir_expands_home() {
        let home = Path::new("/home/user");
        let text = "XDG_PICTURES_DIR=\"$HOME/Bilder\"\n# XDG_DESKTOP_DIR=\"$HOME/no\"\n";
        assert_eq!(
            parse_xdg_user_dir(text, "XDG_PICTURES_DIR", home),
            Some(PathBuf::from("/home/user/Bilder"))
        );
        assert!(parse_xdg_user_dir(text, "XDG_DESKTOP_DIR", home).is_none());
    }

    #[test]
    fn decodes_small_png_and_skips_oversize() {
        let png = std::env::temp_dir().join(format!("vpaint-picker-{}.png", std::process::id()));
        let image = image::RgbaImage::from_pixel(2, 2, image::Rgba([10, 20, 30, 255]));
        image.save(&png).expect("png");
        let preview = decode_preview(&png, 16).expect("decode");
        assert_eq!((preview.source_width, preview.source_height), (2, 2));
        assert_eq!(preview.rgba.len(), 16);
        assert_eq!(preview.rgba[0], 10);
        assert!(matches!(load_thumb(&png, 16, 4), ThumbState::Skipped(_)));
        let _ = std::fs::remove_file(&png);
    }

    #[test]
    fn browser_submit_on_directory_navigates() {
        let dir = std::env::temp_dir().join(format!("vpaint-picker-nav-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).expect("mkdir");
        let mut app = EditorApp::test_new(vpaint_core::Document::new(4, 4));
        app.open_dialog(FileDialog::Open);
        assert!(FileDialog::Open.shows_image_wizard());
        assert!(!FileDialog::SaveAs.shows_image_wizard());
        assert_eq!(FileDialog::Open.confirm_label(), "Open");
        app.browser_dir = dir.clone();
        app.browser_filename = "sub".to_owned();
        app.browser_submit(FileDialog::Open);
        assert_eq!(app.dialog, Some(FileDialog::Open));
        assert_eq!(app.browser_dir, dir.join("sub"));
        assert!(app.browser_filename.is_empty(), "{}", app.browser_filename);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
