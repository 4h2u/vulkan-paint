//! Native Effekt-Plugin-Host (ABI v1).
//!
//! Plugins liegen als dynamische Bibliotheken in
//! `$XDG_DATA_HOME/vpaint/plugins` (Fallback `~/.local/share/vpaint/plugins`);
//! geladen werden Dateien mit der Endung `.so`. Der Host löst
//! `vpaint_plugin_entry` auf, validiert den Deskriptor (ABI-Version, Strings,
//! Parametergrenzen), kopiert alle Effekte in eigene, sichere Strukturen und
//! hält die [`libloading::Library`] am Leben, solange Effekte genutzt werden.
//!
//! Die Ausführung erfolgt in-process (dokumentiertes Risiko): ein fehlerhaftes
//! Plugin kann den Prozess beenden. Der Host fängt daher nur Fehler über den
//! Rückgabewert von `apply` sowie ungültige Deskriptoren ab und meldet sie als
//! Status statt zu panicken.

use std::ffi::c_char;
use std::path::{Path, PathBuf};

use libloading::Library;
use vpaint_core::{Rgba8, Surface};
use vpaint_plugin::{ABI_VERSION, APPLY_OK, ApplyFn, MAX_PARAMS, PluginDesc, VpaintEffect};

/// Symbolname des Plugin-Einstiegspunkts (NUL-terminiert für `libloading`).
pub(crate) const PLUGIN_ENTRY_SYMBOL: &[u8] = b"vpaint_plugin_entry\0";
/// Maximale Anzahl Effekte pro Plugin (Schutz vor fehlerhaften Deskriptoren).
pub(crate) const MAX_EFFECTS_PER_PLUGIN: usize = 64;
/// Maximale Länge eines Plugin-Namens (Bytes ohne NUL).
pub(crate) const MAX_PLUGIN_NAME_BYTES: usize = 128;
/// Maximale Länge eines Effekt-/Parameternamens (Bytes ohne NUL).
pub(crate) const MAX_NAME_BYTES: usize = 256;

/// Ein validierter Plugin-Parameter (Slider).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PluginParam {
    pub(crate) name: String,
    pub(crate) min: f32,
    pub(crate) max: f32,
    pub(crate) default_value: f32,
    pub(crate) step: f32,
}

impl PluginParam {
    /// Clampt einen Parameterwert auf `[min, max]`; NaN/Infinity -> Default.
    pub(crate) fn sanitized(&self, value: f32) -> f32 {
        if value.is_finite() {
            value.clamp(self.min, self.max)
        } else {
            self.default_value
        }
    }
}

/// Ein geladener Plugin-Effekt mit kopierten Metadaten und Funktionszeiger.
#[derive(Clone, Debug)]
pub(crate) struct PluginEffect {
    pub(crate) plugin: String,
    pub(crate) name: String,
    pub(crate) params: Vec<PluginParam>,
    apply: ApplyFn,
}

impl PluginEffect {
    /// Anzeigename für Menü und Status: `Plugin: Effekt`.
    pub(crate) fn label(&self) -> String {
        format!("{}: {}", self.plugin, self.name)
    }

    /// Default-Werte aller Parameter (für „Zurücksetzen“).
    pub(crate) fn default_params(&self) -> Vec<f32> {
        self.params
            .iter()
            .map(|param| param.default_value)
            .collect()
    }

    /// Sanitisierte Parameterwerte (fehlende Werte -> Defaults).
    pub(crate) fn sanitized_params(&self, values: &[f32]) -> Vec<f32> {
        self.params
            .iter()
            .enumerate()
            .map(|(index, param)| {
                param.sanitized(values.get(index).copied().unwrap_or(param.default_value))
            })
            .collect()
    }

    /// Führt den Effekt auf einem RGBA8-Puffer aus und liefert den Ausgabepuffer.
    pub(crate) fn apply_rgba(
        &self,
        width: u32,
        height: u32,
        input: &[u8],
        values: &[f32],
    ) -> Result<Vec<u8>, String> {
        if width == 0 || height == 0 {
            return Err(format!("Plugin „{}“: leeres Bild.", self.name));
        }
        let expected = width as usize * height as usize * 4;
        if input.len() != expected {
            return Err(format!(
                "Plugin „{}“: Puffergröße {} passt nicht zu {}×{} RGBA.",
                self.name,
                input.len(),
                width,
                height
            ));
        }
        let params = self.sanitized_params(values);
        let mut output = vec![0u8; expected];
        let code = unsafe {
            (self.apply)(
                input.as_ptr(),
                width,
                height,
                params.as_ptr(),
                params.len() as u32,
                output.as_mut_ptr(),
            )
        };
        if code != APPLY_OK {
            return Err(format!(
                "Plugin „{}“ ({}): apply-Fehlercode {code}.",
                self.plugin, self.name
            ));
        }
        Ok(output)
    }
}

/// Ein Ladefehler mit Pfad und Begründung (wird als Status gemeldet).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PluginLoadError {
    pub(crate) path: PathBuf,
    pub(crate) message: String,
}

/// Geladene Plugins inklusive der Bibliotheken, die ihre Funktionszeiger halten.
pub(crate) struct PluginHost {
    // Reihenfolge: zuerst die Libraries, dann die Effekte; Drop-reihenfolge
    // (Felder in Deklarationsreihenfolge) hält die Libraries bis zuletzt am Leben.
    libraries: Vec<Library>,
    effects: Vec<PluginEffect>,
    errors: Vec<PluginLoadError>,
}

impl std::fmt::Debug for PluginHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginHost")
            .field("libraries", &self.libraries.len())
            .field("effects", &self.effects.len())
            .field("errors", &self.errors)
            .finish()
    }
}

impl Default for PluginHost {
    fn default() -> Self {
        Self::empty()
    }
}

impl PluginHost {
    /// Leerer Host (Tests/keine Plugins).
    pub(crate) fn empty() -> Self {
        Self {
            libraries: Vec::new(),
            effects: Vec::new(),
            errors: Vec::new(),
        }
    }

    /// Standardverzeichnis: `$XDG_DATA_HOME/vpaint/plugins`, sonst
    /// `~/.local/share/vpaint/plugins`.
    pub(crate) fn default_dir() -> PathBuf {
        if let Some(data_home) = std::env::var_os("XDG_DATA_HOME") {
            PathBuf::from(data_home).join("vpaint").join("plugins")
        } else if let Some(home) = std::env::var_os("HOME") {
            PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("vpaint")
                .join("plugins")
        } else {
            PathBuf::from("plugins")
        }
    }

    /// Plugin-Verzeichnis: Portable-Modus (`<exe>/plugins`), sonst XDG/HOME.
    pub(crate) fn default_dir_in(portable_root: Option<&Path>) -> PathBuf {
        portable_root
            .map(|root| root.join("plugins"))
            .unwrap_or_else(Self::default_dir)
    }

    /// Lädt alle `.so`-Dateien aus dem Standardverzeichnis.
    pub(crate) fn load_default() -> Self {
        Self::load_default_in(None)
    }

    /// Lädt alle `.so`-Dateien aus dem Portable- bzw. Standardverzeichnis.
    pub(crate) fn load_default_in(portable_root: Option<&Path>) -> Self {
        Self::load_from_dir(&Self::default_dir_in(portable_root))
    }

    /// Lädt alle `.so`-Dateien aus `dir` (fehlendes Verzeichnis = keine Plugins).
    pub(crate) fn load_from_dir(dir: &Path) -> Self {
        let mut host = Self::empty();
        let Ok(entries) = std::fs::read_dir(dir) else {
            return host;
        };
        let mut paths: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_file()
                    && path
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("so"))
            })
            .collect();
        paths.sort();
        for path in paths {
            host.load_library(&path);
        }
        host
    }

    /// Effekte aller erfolgreich geladenen Plugins.
    pub(crate) fn effects(&self) -> &[PluginEffect] {
        &self.effects
    }

    /// Fehler beim Laden/Validieren (für Status/Diagnose).
    pub(crate) fn errors(&self) -> &[PluginLoadError] {
        &self.errors
    }

    /// `true`, wenn keine Effekte geladen wurden.
    pub(crate) fn is_empty(&self) -> bool {
        self.effects.is_empty()
    }

    fn load_library(&mut self, path: &Path) {
        // SAFETY: `Library::new` ist unsicher, weil beliebiger Code im
        // Plugin-Konstruktor laufen kann; das ist dokumentiertes Plugin-Risiko.
        let library = match unsafe { Library::new(path) } {
            Ok(library) => library,
            Err(err) => {
                self.errors.push(PluginLoadError {
                    path: path.to_path_buf(),
                    message: format!("Bibliothek konnte nicht geladen werden: {err}"),
                });
                return;
            }
        };
        let effects = (|| -> Result<Vec<PluginEffect>, String> {
            // SAFETY: Symbolname ist NUL-terminiert und statisch; der Rückgabetyp
            // entspricht dem ABI. Der Funktionszeiger wird nur innerhalb der
            // Lebensdauer der Library aufgerufen.
            let entry = unsafe {
                library.get::<unsafe extern "C" fn() -> *const PluginDesc>(PLUGIN_ENTRY_SYMBOL)
            }
            .map_err(|err| format!("Symbol vpaint_plugin_entry fehlt: {err}"))?;
            let descriptor = unsafe { entry() };
            unsafe { validate_plugin(descriptor) }
        })();
        match effects {
            Ok(effects) => {
                self.effects.extend(effects);
                self.libraries.push(library);
            }
            Err(message) => self.errors.push(PluginLoadError {
                path: path.to_path_buf(),
                message,
            }),
        }
    }
}

/// Liest einen NUL-terminierten UTF-8-String mit Obergrenze (kein Panic).
///
/// # Safety
/// `ptr` muss entweder null oder auf `max_len` lesbare Bytes zeigen.
unsafe fn read_c_string(ptr: *const c_char, max_len: usize) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let mut bytes = Vec::new();
    for index in 0..max_len {
        let byte = unsafe { *ptr.add(index) } as u8;
        if byte == 0 {
            let text = String::from_utf8(bytes).ok()?;
            return (!text.is_empty()).then_some(text);
        }
        bytes.push(byte);
    }
    None
}

/// Validiert einen Plugin-Deskriptor und kopiert alle Effekte.
///
/// # Safety
/// `descriptor` muss null oder ein gültiger Zeiger auf einen [`PluginDesc`]
/// mit statisch gültigen Zeigern sein.
unsafe fn validate_plugin(descriptor: *const PluginDesc) -> Result<Vec<PluginEffect>, String> {
    if descriptor.is_null() {
        return Err("vpaint_plugin_entry lieferte NULL.".to_owned());
    }
    let plugin = unsafe { &*descriptor };
    if plugin.abi_version != ABI_VERSION {
        return Err(format!(
            "ABI-Version {} wird nicht unterstützt (erwartet {}).",
            plugin.abi_version, ABI_VERSION
        ));
    }
    let plugin_name = unsafe { read_c_string(plugin.name, MAX_PLUGIN_NAME_BYTES) }
        .ok_or_else(|| "Plugin-Name fehlt oder ist ungültig.".to_owned())?;
    if plugin.effect_count == 0 {
        return Err("Plugin enthält keine Effekte.".to_owned());
    }
    if plugin.effect_count as usize > MAX_EFFECTS_PER_PLUGIN {
        return Err(format!(
            "Plugin {} hat zu viele Effekte ({} > {}).",
            plugin_name, plugin.effect_count, MAX_EFFECTS_PER_PLUGIN
        ));
    }
    if plugin.effects.is_null() {
        return Err("Effekt-Array ist NULL.".to_owned());
    }
    let effects =
        unsafe { std::slice::from_raw_parts(plugin.effects, plugin.effect_count as usize) };
    let mut collected = Vec::with_capacity(effects.len());
    for effect in effects {
        collected.push(unsafe { validate_effect(&plugin_name, effect) }?);
    }
    Ok(collected)
}

/// Validiert einen einzelnen Effekt-Deskriptor.
///
/// # Safety
/// `effect` muss ein gültiger [`VpaintEffect`] mit statisch gültigen Zeigern sein.
unsafe fn validate_effect(
    plugin_name: &str,
    effect: &VpaintEffect,
) -> Result<PluginEffect, String> {
    let name = unsafe { read_c_string(effect.name, MAX_NAME_BYTES) }
        .ok_or_else(|| format!("Plugin {plugin_name}: Effektname fehlt oder ist ungültig."))?;
    let apply = effect
        .apply
        .ok_or_else(|| format!("Plugin {plugin_name}/„{name}“: apply-Funktion fehlt."))?;
    let param_count = effect.param_count as usize;
    if param_count > MAX_PARAMS {
        return Err(format!(
            "Plugin {plugin_name}/„{name}“: zu viele Parameter ({param_count} > {MAX_PARAMS})."
        ));
    }
    let mut params = Vec::with_capacity(param_count);
    for (index, raw) in effect.params.iter().take(param_count).enumerate() {
        let param_name = unsafe { read_c_string(raw.name, MAX_NAME_BYTES) }.ok_or_else(|| {
            format!("Plugin {plugin_name}/„{name}“: Parametername {index} fehlt oder ist ungültig.")
        })?;
        if !raw.min.is_finite() || !raw.max.is_finite() {
            return Err(format!(
                "Plugin {plugin_name}/„{name}“/„{param_name}“: min/max nicht endlich."
            ));
        }
        if raw.min > raw.max {
            return Err(format!(
                "Plugin {plugin_name}/„{name}“/„{param_name}“: min > max."
            ));
        }
        if !raw.default_value.is_finite() || !(raw.min..=raw.max).contains(&raw.default_value) {
            return Err(format!(
                "Plugin {plugin_name}/„{name}“/„{param_name}“: Default außerhalb [min, max]."
            ));
        }
        if !raw.step.is_finite() || raw.step <= 0.0 {
            return Err(format!(
                "Plugin {plugin_name}/„{name}“/„{param_name}“: step muss endlich und > 0 sein."
            ));
        }
        params.push(PluginParam {
            name: param_name,
            min: raw.min,
            max: raw.max,
            default_value: raw.default_value,
            step: raw.step,
        });
    }
    Ok(PluginEffect {
        plugin: plugin_name.to_owned(),
        name,
        params,
        apply,
    })
}

/// Wandelt eine Surface in einen RGBA8-Puffer (straight alpha).
pub(crate) fn surface_to_rgba(surface: &Surface) -> Vec<u8> {
    surface.as_bytes().to_vec()
}

/// Baut aus einem RGBA8-Puffer eine Surface; `None` bei falscher Größe.
pub(crate) fn surface_from_rgba(width: u32, height: u32, bytes: &[u8]) -> Option<Surface> {
    if bytes.len() != width as usize * height as usize * 4 {
        return None;
    }
    let pixels = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| Rgba8::new(chunk[0], chunk[1], chunk[2], chunk[3]))
        .collect();
    Surface::from_pixels(width, height, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    const IDENTITY_APPLY: ApplyFn = identity_apply;

    extern "C" fn identity_apply(
        input: *const u8,
        width: u32,
        height: u32,
        _params: *const f32,
        _param_count: u32,
        output: *mut u8,
    ) -> i32 {
        let len = width as usize * height as usize * 4;
        unsafe {
            std::ptr::copy_nonoverlapping(input, output, len);
        }
        APPLY_OK
    }

    extern "C" fn failing_apply(
        _input: *const u8,
        _width: u32,
        _height: u32,
        _params: *const f32,
        _param_count: u32,
        _output: *mut u8,
    ) -> i32 {
        vpaint_plugin::APPLY_INTERNAL
    }

    fn param(
        name: &CString,
        min: f32,
        max: f32,
        default_value: f32,
        step: f32,
    ) -> vpaint_plugin::ParamDesc {
        vpaint_plugin::ParamDesc {
            name: name.as_ptr(),
            min,
            max,
            default_value,
            step,
        }
    }

    fn effect(
        name: &CString,
        params: [vpaint_plugin::ParamDesc; MAX_PARAMS],
        param_count: u32,
        apply: Option<ApplyFn>,
    ) -> VpaintEffect {
        VpaintEffect {
            name: name.as_ptr(),
            param_count,
            params,
            apply,
        }
    }

    fn empty_param() -> vpaint_plugin::ParamDesc {
        vpaint_plugin::ParamDesc {
            name: std::ptr::null(),
            min: 0.0,
            max: 0.0,
            default_value: 0.0,
            step: 1.0,
        }
    }

    #[test]
    fn validates_plugin_descriptor_and_copies_metadata() {
        let plugin_name = CString::new("Test-Plugin").expect("name");
        let effect_name = CString::new("Invert").expect("name");
        let param_name = CString::new("Strength").expect("name");
        let params = [
            param(&param_name, 0.0, 2.0, 1.0, 0.1),
            empty_param(),
            empty_param(),
            empty_param(),
        ];
        let effects = [effect(&effect_name, params, 1, Some(IDENTITY_APPLY))];
        let descriptor = PluginDesc {
            abi_version: ABI_VERSION,
            name: plugin_name.as_ptr(),
            effect_count: effects.len() as u32,
            effects: effects.as_ptr(),
        };

        let collected = unsafe { validate_plugin(&descriptor) }.expect("valid descriptor");
        assert_eq!(collected.len(), 1);
        let effect = &collected[0];
        assert_eq!(effect.plugin, "Test-Plugin");
        assert_eq!(effect.name, "Invert");
        assert_eq!(effect.label(), "Test-Plugin: Invert");
        assert_eq!(effect.params.len(), 1);
        assert_eq!(effect.params[0].name, "Strength");
        assert_eq!(effect.params[0].min, 0.0);
        assert_eq!(effect.params[0].max, 2.0);
        assert_eq!(effect.default_params(), vec![1.0]);
    }

    #[test]
    fn rejects_invalid_descriptors_without_panicking() {
        let plugin_name = CString::new("Broken").expect("name");
        let effect_name = CString::new("Effect").expect("name");
        let param_name = CString::new("P").expect("name");
        let valid_params = [
            param(&param_name, 0.0, 1.0, 0.5, 0.01),
            empty_param(),
            empty_param(),
            empty_param(),
        ];
        let effects = [effect(&effect_name, valid_params, 1, Some(IDENTITY_APPLY))];

        assert!(unsafe { validate_plugin(std::ptr::null()) }.is_err());

        // Falsche ABI-Version.
        let descriptor = PluginDesc {
            abi_version: ABI_VERSION + 1,
            name: plugin_name.as_ptr(),
            effect_count: 1,
            effects: effects.as_ptr(),
        };
        assert!(unsafe { validate_plugin(&descriptor) }.is_err());

        // Kein Effekt.
        let descriptor = PluginDesc {
            abi_version: ABI_VERSION,
            name: plugin_name.as_ptr(),
            effect_count: 0,
            effects: effects.as_ptr(),
        };
        assert!(unsafe { validate_plugin(&descriptor) }.is_err());

        // Effekt-Array NULL.
        let descriptor = PluginDesc {
            abi_version: ABI_VERSION,
            name: plugin_name.as_ptr(),
            effect_count: 1,
            effects: std::ptr::null(),
        };
        assert!(unsafe { validate_plugin(&descriptor) }.is_err());

        // Fehlende apply-Funktion.
        let broken = [effect(&effect_name, valid_params, 1, None)];
        let descriptor = PluginDesc {
            abi_version: ABI_VERSION,
            name: plugin_name.as_ptr(),
            effect_count: 1,
            effects: broken.as_ptr(),
        };
        assert!(unsafe { validate_plugin(&descriptor) }.is_err());

        // Zu viele Parameter.
        let broken = [effect(&effect_name, valid_params, 5, Some(IDENTITY_APPLY))];
        let descriptor = PluginDesc {
            abi_version: ABI_VERSION,
            name: plugin_name.as_ptr(),
            effect_count: 1,
            effects: broken.as_ptr(),
        };
        assert!(unsafe { validate_plugin(&descriptor) }.is_err());

        // Ungeordnete Grenzen.
        let bad_params = [
            param(&param_name, 2.0, 1.0, 1.5, 0.1),
            empty_param(),
            empty_param(),
            empty_param(),
        ];
        let broken = [effect(&effect_name, bad_params, 1, Some(IDENTITY_APPLY))];
        let descriptor = PluginDesc {
            abi_version: ABI_VERSION,
            name: plugin_name.as_ptr(),
            effect_count: 1,
            effects: broken.as_ptr(),
        };
        assert!(unsafe { validate_plugin(&descriptor) }.is_err());

        // Default außerhalb [min, max].
        let bad_params = [
            param(&param_name, 0.0, 1.0, 2.0, 0.1),
            empty_param(),
            empty_param(),
            empty_param(),
        ];
        let broken = [effect(&effect_name, bad_params, 1, Some(IDENTITY_APPLY))];
        let descriptor = PluginDesc {
            abi_version: ABI_VERSION,
            name: plugin_name.as_ptr(),
            effect_count: 1,
            effects: broken.as_ptr(),
        };
        assert!(unsafe { validate_plugin(&descriptor) }.is_err());

        // Ungültiger Schritt (0).
        let bad_params = [
            param(&param_name, 0.0, 1.0, 0.5, 0.0),
            empty_param(),
            empty_param(),
            empty_param(),
        ];
        let broken = [effect(&effect_name, bad_params, 1, Some(IDENTITY_APPLY))];
        let descriptor = PluginDesc {
            abi_version: ABI_VERSION,
            name: plugin_name.as_ptr(),
            effect_count: 1,
            effects: broken.as_ptr(),
        };
        assert!(unsafe { validate_plugin(&descriptor) }.is_err());

        // Fehlender Effektname (leerer String).
        let empty_effect_name = CString::new("").expect("empty");
        let broken = [effect(
            &empty_effect_name,
            valid_params,
            1,
            Some(IDENTITY_APPLY),
        )];
        let descriptor = PluginDesc {
            abi_version: ABI_VERSION,
            name: plugin_name.as_ptr(),
            effect_count: 1,
            effects: broken.as_ptr(),
        };
        assert!(unsafe { validate_plugin(&descriptor) }.is_err());
    }

    #[test]
    fn param_clamp_and_param_sanitizing() {
        let param = PluginParam {
            name: "Strength".to_owned(),
            min: 0.0,
            max: 2.0,
            default_value: 1.0,
            step: 0.1,
        };
        assert_eq!(param.sanitized(-5.0), 0.0);
        assert_eq!(param.sanitized(5.0), 2.0);
        assert_eq!(param.sanitized(f32::NAN), 1.0);
        assert_eq!(param.sanitized(f32::INFINITY), 1.0);
        assert_eq!(param.sanitized(1.5), 1.5);

        let effect = PluginEffect {
            plugin: "Test".to_owned(),
            name: "Clamp".to_owned(),
            params: vec![param],
            apply: IDENTITY_APPLY,
        };
        assert_eq!(effect.default_params(), vec![1.0]);
        assert_eq!(effect.sanitized_params(&[99.0]), vec![2.0]);
        assert_eq!(effect.sanitized_params(&[]), vec![1.0]);
        assert_eq!(effect.sanitized_params(&[f32::NAN]), vec![1.0]);
    }

    #[test]
    fn plugin_apply_runs_on_rgba_and_reports_errors() {
        let param = PluginParam {
            name: "Strength".to_owned(),
            min: 0.0,
            max: 1.0,
            default_value: 0.5,
            step: 0.1,
        };
        let effect = PluginEffect {
            plugin: "Test".to_owned(),
            name: "Identity".to_owned(),
            params: vec![param.clone()],
            apply: IDENTITY_APPLY,
        };
        let input = vec![7u8; 2 * 3 * 4];
        let output = effect.apply_rgba(2, 3, &input, &[0.25]).expect("apply");
        assert_eq!(output, input);

        let failing = PluginEffect {
            plugin: "Test".to_owned(),
            name: "Fail".to_owned(),
            params: vec![param],
            apply: failing_apply,
        };
        let error = failing
            .apply_rgba(2, 3, &input, &[0.5])
            .expect_err("apply must fail");
        assert!(error.contains("Fehlercode"));

        // Falsche Puffergröße wird abgefangen.
        assert!(effect.apply_rgba(2, 3, &[0u8; 8], &[]).is_err());
        // Leeres Bild wird abgefangen.
        assert!(effect.apply_rgba(0, 3, &[], &[]).is_err());
    }

    #[test]
    fn surface_rgba_roundtrip() {
        let surface = Surface::transparent(3, 2);
        let bytes = surface_to_rgba(&surface);
        assert_eq!(bytes.len(), 3 * 2 * 4);
        let rebuilt = surface_from_rgba(3, 2, &bytes).expect("surface");
        assert_eq!(rebuilt, surface);
        assert!(surface_from_rgba(3, 2, &bytes[..4]).is_none());
    }

    #[test]
    fn plugin_host_menu_and_dir_helpers() {
        let host = PluginHost::empty();
        assert!(host.is_empty());
        assert!(host.effects().is_empty());
        assert!(host.errors().is_empty());
        // Fehlendes Verzeichnis ist kein Fehler.
        let missing = PluginHost::load_from_dir(Path::new("/nonexistent/vpaint-test-plugins"));
        assert!(missing.is_empty());
        assert!(missing.errors().is_empty());
        // Standardverzeichnis endet mit dem erwarteten Pfadsegment.
        let dir = PluginHost::default_dir();
        assert!(dir.ends_with(Path::new("vpaint").join("plugins")));
    }
    #[test]
    fn portable_plugin_dir_is_next_to_executable() {
        let root = Path::new("/opt/vpaint");
        assert_eq!(
            PluginHost::default_dir_in(Some(root)),
            std::path::PathBuf::from("/opt/vpaint/plugins")
        );
        let fallback = PluginHost::default_dir_in(None);
        assert!(fallback.ends_with(Path::new("vpaint").join("plugins")));
        let host = PluginHost::load_default_in(Some(Path::new("/nonexistent/vpaint-portable")));
        assert!(host.is_empty());
    }
}
