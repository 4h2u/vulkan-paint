//! Native effect plugin host (ABI v1 and v2).
//!
//! Plugins live as dynamic libraries in
//! `$XDG_DATA_HOME/vpaint/plugins` (fallback `~/.local/share/vpaint/plugins`);
//! files with the `.so` extension are loaded. The host resolves
//! `vpaint_plugin_entry`, validates the descriptor (ABI version, strings,
//! parameter bounds), copies every effect into its own safe structures and
//! keeps the [`libloading::Library`] alive while effects are in use.
//!
//! Execution is in-process (documented risk): a faulty
//! plugin can terminate the process. The host therefore only catches errors via the
//! return value of `apply` and invalid descriptors, and reports them as
//! status instead of panicking.

use std::ffi::{c_char, c_void};
use std::path::{Path, PathBuf};

use libloading::Library;
use vpaint_core::{Rgba8, Surface};
use vpaint_plugin::{
    ABI_VERSION, ABI_VERSION_V1, ABI_VERSION_V2, APPLY_OK, ApplyFn, EFFECT_FLAG_PREVIEW_COMPOSITE,
    EFFECT_FLAG_PREVIEW_ONLY, EFFECT_FLAG_TOP_LEVEL_MENU, EffectDescV2, MAX_PARAMS, MAX_PARAMS_V2,
    PARAM_KIND_BOOL, PARAM_KIND_CHOICE, PARAM_KIND_COLOR, PARAM_KIND_FLOAT, PARAM_KIND_INT,
    ParamDescV2, PluginDesc, PluginDescV2, VpaintEffect,
};

/// Symbol name of the plugin entry point (NUL-terminated for `libloading`).
pub(crate) const PLUGIN_ENTRY_SYMBOL: &[u8] = b"vpaint_plugin_entry\0";
/// Maximum number of effects per plugin (protection against malformed descriptors).
pub(crate) const MAX_EFFECTS_PER_PLUGIN: usize = 64;
/// Maximum length of a plugin name (bytes without NUL).
pub(crate) const MAX_PLUGIN_NAME_BYTES: usize = 128;
/// Maximum length of an effect/parameter name (bytes without NUL).
pub(crate) const MAX_NAME_BYTES: usize = 256;
/// Maximum labels per v2 choice parameter.
pub(crate) const MAX_CHOICE_LABELS: usize = 64;

/// A validated plugin parameter.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PluginParamKind {
    Float,
    Int,
    Bool,
    Choice(Vec<String>),
    Color,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PluginParam {
    pub(crate) name: String,
    pub(crate) kind: PluginParamKind,
    pub(crate) min: f32,
    pub(crate) max: f32,
    pub(crate) default_value: f32,
    pub(crate) step: f32,
}

impl PluginParam {
    /// Clamps a parameter value to `[min, max]`; NaN/Infinity -> default.
    pub(crate) fn sanitized(&self, value: f32) -> f32 {
        let value = if value.is_finite() {
            value.clamp(self.min, self.max)
        } else {
            self.default_value
        };
        match self.kind {
            PluginParamKind::Float => value,
            PluginParamKind::Int | PluginParamKind::Color | PluginParamKind::Choice(_) => {
                value.round()
            }
            PluginParamKind::Bool => {
                if value >= 0.5 {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }
}

/// A loaded plugin effect with copied metadata and a function pointer.
#[derive(Clone, Debug)]
pub(crate) struct PluginEffect {
    pub(crate) plugin: String,
    pub(crate) name: String,
    pub(crate) params: Vec<PluginParam>,
    pub(crate) apply: ApplyFn,
    pub(crate) preview_composite: bool,
    pub(crate) preview_only: bool,
    pub(crate) top_level_menu: bool,
}

impl PluginEffect {
    /// Display name for the menu and status: `Plugin: effect`.
    pub(crate) fn label(&self) -> String {
        format!("{}: {}", self.plugin, self.name)
    }

    /// Default values of every parameter (for “Reset”).
    pub(crate) fn default_params(&self) -> Vec<f32> {
        self.params
            .iter()
            .map(|param| param.default_value)
            .collect()
    }

    /// Sanitized parameter values (missing values -> defaults).
    pub(crate) fn sanitized_params(&self, values: &[f32]) -> Vec<f32> {
        self.params
            .iter()
            .enumerate()
            .map(|(index, param)| {
                param.sanitized(values.get(index).copied().unwrap_or(param.default_value))
            })
            .collect()
    }

    /// Runs the effect on an RGBA8 buffer and returns the output buffer.
    pub(crate) fn apply_rgba(
        &self,
        width: u32,
        height: u32,
        input: &[u8],
        values: &[f32],
    ) -> Result<Vec<u8>, String> {
        if width == 0 || height == 0 {
            return Err(format!("Plugin \"{}\": empty image.", self.name));
        }
        let expected = width as usize * height as usize * 4;
        if input.len() != expected {
            return Err(format!(
                "Plugin \"{}\": buffer size {} does not match {}×{} RGBA.",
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
                "Plugin \"{}\" ({}): apply error code {code}.",
                self.plugin, self.name
            ));
        }
        Ok(output)
    }
}

/// A load error with path and reason (reported as status).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PluginLoadError {
    pub(crate) path: PathBuf,
    pub(crate) message: String,
}

/// Loaded plugins, including the libraries that keep their function pointers alive.
pub(crate) struct PluginHost {
    // Order: libraries first, then effects; drop order
    // (fields in declaration order) keeps the libraries alive until the end.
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
    /// Empty host (tests / no plugins).
    pub(crate) fn empty() -> Self {
        Self {
            libraries: Vec::new(),
            effects: Vec::new(),
            errors: Vec::new(),
        }
    }

    /// Default directory: `$XDG_DATA_HOME/vpaint/plugins`, otherwise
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

    /// Plugin directory: portable mode (`<exe>/plugins`), otherwise XDG/HOME.
    pub(crate) fn default_dir_in(portable_root: Option<&Path>) -> PathBuf {
        portable_root
            .map(|root| root.join("plugins"))
            .unwrap_or_else(Self::default_dir)
    }

    /// Installed prefix plugin directory for `<prefix>/lib/vpaint/vpaint`.
    pub(crate) fn installed_share_dir() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        let exe_dir = exe.parent()?;
        if exe_dir.file_name()?.to_str()? != "vpaint" {
            return None;
        }
        let lib_dir = exe_dir.parent()?;
        if lib_dir.file_name()?.to_str()? != "lib" {
            return None;
        }
        Some(
            lib_dir
                .parent()?
                .join("share")
                .join("vpaint")
                .join("plugins"),
        )
    }

    /// All plugin directories searched in the current mode. A normal install
    /// ships plugins in `<prefix>/share/vpaint/plugins`; custom prefixes and
    /// XDG_DATA_HOME must still find them.
    pub(crate) fn default_dirs_in(portable_root: Option<&Path>) -> Vec<PathBuf> {
        if let Some(root) = portable_root {
            return vec![root.join("plugins")];
        }
        let mut dirs = vec![Self::default_dir()];
        if let Some(installed) = Self::installed_share_dir() {
            if !dirs.contains(&installed) {
                dirs.push(installed);
            }
        }
        dirs
    }

    /// Loads every `.so` file from the default directory.
    pub(crate) fn load_default() -> Self {
        Self::load_default_in(None)
    }

    /// Loads every `.so` file from every applicable default directory.
    pub(crate) fn load_default_in(portable_root: Option<&Path>) -> Self {
        let mut host = Self::empty();
        for dir in Self::default_dirs_in(portable_root) {
            host.load_dir_into(&dir);
        }
        host
    }

    /// Loads every `.so` file from `dir` (missing directory = no plugins).
    pub(crate) fn load_from_dir(dir: &Path) -> Self {
        let mut host = Self::empty();
        host.load_dir_into(dir);
        host
    }

    fn load_dir_into(&mut self, dir: &Path) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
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
            self.load_library(&path);
        }
    }

    /// Effects from all successfully loaded plugins.
    pub(crate) fn effects(&self) -> &[PluginEffect] {
        &self.effects
    }

    pub(crate) fn top_level_menus(&self) -> Vec<(String, Vec<(usize, String)>)> {
        let mut menus: Vec<(String, Vec<(usize, String)>)> = Vec::new();
        for (index, effect) in self.effects.iter().enumerate() {
            if !effect.top_level_menu {
                continue;
            }
            if let Some((_, entries)) = menus.iter_mut().find(|(name, _)| name == &effect.plugin) {
                entries.push((index, effect.name.clone()));
            } else {
                menus.push((effect.plugin.clone(), vec![(index, effect.name.clone())]));
            }
        }
        menus
    }

    /// Errors from loading/validation (for status/diagnostics).
    pub(crate) fn errors(&self) -> &[PluginLoadError] {
        &self.errors
    }

    /// `true` when no effects were loaded.
    pub(crate) fn is_empty(&self) -> bool {
        self.effects.is_empty()
    }

    fn load_library(&mut self, path: &Path) {
        // SAFETY: `Library::new` is unsafe because arbitrary code can run in
        // the plugin constructor; that is the documented plugin risk.
        let library = match unsafe { Library::new(path) } {
            Ok(library) => library,
            Err(err) => {
                self.errors.push(PluginLoadError {
                    path: path.to_path_buf(),
                    message: format!("Library could not be loaded: {err}"),
                });
                return;
            }
        };
        let effects = (|| -> Result<Vec<PluginEffect>, String> {
            // SAFETY: the symbol name is NUL-terminated and static; the return type
            // matches the ABI. The function pointer is called only within the
            // lifetime of the library.
            let entry = unsafe {
                library.get::<unsafe extern "C" fn() -> *const c_void>(PLUGIN_ENTRY_SYMBOL)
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

/// Reads a NUL-terminated UTF-8 string with a length cap (no panic).
///
/// # Safety
/// `ptr` must be either null or point at `max_len` readable bytes.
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

/// Validates a plugin descriptor (v1 or v2) and copies every effect.
///
/// # Safety
/// `descriptor` must be null or a valid pointer to a plugin descriptor with
/// statically valid pointers.
unsafe fn validate_plugin(descriptor: *const c_void) -> Result<Vec<PluginEffect>, String> {
    if descriptor.is_null() {
        return Err("vpaint_plugin_entry returned NULL.".to_owned());
    }
    let version = unsafe { *(descriptor as *const u32) };
    match version {
        v if v == ABI_VERSION_V1 => unsafe { validate_plugin_v1(descriptor.cast::<PluginDesc>()) },
        v if v == ABI_VERSION_V2 => unsafe {
            validate_plugin_v2(descriptor.cast::<PluginDescV2>())
        },
        _ => Err(format!(
            "ABI version {version} is not supported (supported: {ABI_VERSION_V1}, {ABI_VERSION_V2})."
        )),
    }
}

/// Validates a v1 plugin descriptor and copies every effect.
///
/// # Safety
/// `descriptor` must be a valid v1 descriptor with statically valid pointers.
unsafe fn validate_plugin_v1(descriptor: *const PluginDesc) -> Result<Vec<PluginEffect>, String> {
    if descriptor.is_null() {
        return Err("vpaint_plugin_entry returned NULL.".to_owned());
    }
    let plugin = unsafe { &*descriptor };
    if plugin.abi_version != ABI_VERSION {
        return Err(format!(
            "ABI version {} is not supported (expected {}).",
            plugin.abi_version, ABI_VERSION
        ));
    }
    let plugin_name = unsafe { read_c_string(plugin.name, MAX_PLUGIN_NAME_BYTES) }
        .ok_or_else(|| "Plugin name missing or invalid.".to_owned())?;
    if plugin.effect_count == 0 {
        return Err("Plugin contains no effects.".to_owned());
    }
    if plugin.effect_count as usize > MAX_EFFECTS_PER_PLUGIN {
        return Err(format!(
            "Plugin {} has too many effects ({} > {}).",
            plugin_name, plugin.effect_count, MAX_EFFECTS_PER_PLUGIN
        ));
    }
    if plugin.effects.is_null() {
        return Err("Effect array is NULL.".to_owned());
    }
    let effects =
        unsafe { std::slice::from_raw_parts(plugin.effects, plugin.effect_count as usize) };
    let mut collected = Vec::with_capacity(effects.len());
    for effect in effects {
        collected.push(unsafe { validate_effect(&plugin_name, effect) }?);
    }
    Ok(collected)
}

/// Validates one effect descriptor.
///
/// # Safety
/// `effect` must be a valid [`VpaintEffect`] with statically valid pointers.
unsafe fn validate_effect(
    plugin_name: &str,
    effect: &VpaintEffect,
) -> Result<PluginEffect, String> {
    let name = unsafe { read_c_string(effect.name, MAX_NAME_BYTES) }
        .ok_or_else(|| format!("Plugin {plugin_name}: effect name missing or invalid."))?;
    let apply = effect
        .apply
        .ok_or_else(|| format!("Plugin {plugin_name}/{name}: apply function is missing."))?;
    let param_count = effect.param_count as usize;
    if param_count > MAX_PARAMS {
        return Err(format!(
            "Plugin {plugin_name}/{name}: too many parameters ({param_count} > {MAX_PARAMS})."
        ));
    }
    let mut params = Vec::with_capacity(param_count);
    for (index, raw) in effect.params.iter().take(param_count).enumerate() {
        let param_name = unsafe { read_c_string(raw.name, MAX_NAME_BYTES) }.ok_or_else(|| {
            format!("Plugin {plugin_name}/\"{name}\": parameter name {index} missing or invalid.")
        })?;
        if !raw.min.is_finite() || !raw.max.is_finite() {
            return Err(format!(
                "Plugin {plugin_name}/\"{name}\"/\"{param_name}\": min/max not finite."
            ));
        }
        if raw.min > raw.max {
            return Err(format!(
                "Plugin {plugin_name}/{name}/{param_name}: min > max."
            ));
        }
        if !raw.default_value.is_finite() || !(raw.min..=raw.max).contains(&raw.default_value) {
            return Err(format!(
                "Plugin {plugin_name}/\"{name}\"/\"{param_name}\": default outside [min, max]."
            ));
        }
        if !raw.step.is_finite() || raw.step <= 0.0 {
            return Err(format!(
                "Plugin {plugin_name}/\"{name}\"/\"{param_name}\": step must be finite and > 0."
            ));
        }
        params.push(PluginParam {
            name: param_name,
            kind: PluginParamKind::Float,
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
        preview_composite: false,
        preview_only: false,
        top_level_menu: false,
    })
}

/// Validates a v2 plugin descriptor and copies every effect.
///
/// # Safety
/// `descriptor` must be a valid v2 descriptor with statically valid pointers.
unsafe fn validate_plugin_v2(descriptor: *const PluginDescV2) -> Result<Vec<PluginEffect>, String> {
    if descriptor.is_null() {
        return Err("vpaint_plugin_entry returned NULL.".to_owned());
    }
    let plugin = unsafe { &*descriptor };
    if plugin.abi_version != ABI_VERSION_V2 {
        return Err(format!(
            "ABI version {} is not supported (expected {}).",
            plugin.abi_version, ABI_VERSION_V2
        ));
    }
    let plugin_name = unsafe { read_c_string(plugin.name, MAX_PLUGIN_NAME_BYTES) }
        .ok_or_else(|| "Plugin name missing or invalid.".to_owned())?;
    if plugin.effect_count == 0 {
        return Err("Plugin contains no effects.".to_owned());
    }
    if plugin.effect_count as usize > MAX_EFFECTS_PER_PLUGIN {
        return Err(format!(
            "Plugin {} has too many effects ({} > {}).",
            plugin_name, plugin.effect_count, MAX_EFFECTS_PER_PLUGIN
        ));
    }
    if plugin.effects.is_null() {
        return Err("Effect array is NULL.".to_owned());
    }
    let effects =
        unsafe { std::slice::from_raw_parts(plugin.effects, plugin.effect_count as usize) };
    let mut collected = Vec::with_capacity(effects.len());
    for effect in effects {
        collected.push(unsafe { validate_effect_v2(&plugin_name, effect) }?);
    }
    Ok(collected)
}

/// Validates one v2 effect descriptor.
///
/// # Safety
/// `effect` must be a valid v2 descriptor with statically valid pointers.
unsafe fn validate_effect_v2(
    plugin_name: &str,
    effect: &EffectDescV2,
) -> Result<PluginEffect, String> {
    let name = unsafe { read_c_string(effect.name, MAX_NAME_BYTES) }
        .ok_or_else(|| format!("Plugin {plugin_name}: effect name missing or invalid."))?;
    let apply = effect
        .apply
        .ok_or_else(|| format!("Plugin {plugin_name}/{name}: apply function is missing."))?;
    let known_flags =
        EFFECT_FLAG_PREVIEW_COMPOSITE | EFFECT_FLAG_PREVIEW_ONLY | EFFECT_FLAG_TOP_LEVEL_MENU;
    if effect.flags & !known_flags != 0 {
        return Err(format!(
            "Plugin {plugin_name}/{name}: unknown effect flags 0x{:x}.",
            effect.flags & !known_flags
        ));
    }
    let param_count = effect.param_count as usize;
    if param_count > MAX_PARAMS_V2 {
        return Err(format!(
            "Plugin {plugin_name}/{name}: too many parameters ({param_count} > {MAX_PARAMS_V2})."
        ));
    }
    if param_count > 0 && effect.params.is_null() {
        return Err(format!(
            "Plugin {plugin_name}/{name}: parameter array is NULL."
        ));
    }
    let raw_params = if param_count == 0 {
        &[][..]
    } else {
        unsafe { std::slice::from_raw_parts(effect.params, param_count) }
    };
    let mut params = Vec::with_capacity(param_count);
    for (index, raw) in raw_params.iter().enumerate() {
        let param_name = unsafe { read_c_string(raw.name, MAX_NAME_BYTES) }.ok_or_else(|| {
            format!("Plugin {plugin_name}/\"{name}\": parameter name {index} missing or invalid.")
        })?;
        let prefix = format!("Plugin {plugin_name}/\"{name}\"/\"{param_name}\"");
        let param = match raw.kind {
            PARAM_KIND_FLOAT | PARAM_KIND_INT => {
                if !raw.min.is_finite() || !raw.max.is_finite() {
                    return Err(format!("{prefix}: min/max not finite."));
                }
                if raw.min > raw.max {
                    return Err(format!("{prefix}: min > max."));
                }
                if !raw.default_value.is_finite()
                    || !(raw.min..=raw.max).contains(&raw.default_value)
                {
                    return Err(format!("{prefix}: default outside [min, max]."));
                }
                if !raw.step.is_finite() || raw.step <= 0.0 {
                    return Err(format!("{prefix}: step must be finite and > 0."));
                }
                if raw.kind == PARAM_KIND_INT
                    && (raw.default_value.fract() != 0.0
                        || raw.min.fract() != 0.0
                        || raw.max.fract() != 0.0)
                {
                    return Err(format!(
                        "{prefix}: integer bounds/default must be whole numbers."
                    ));
                }
                PluginParam {
                    name: param_name,
                    kind: if raw.kind == PARAM_KIND_INT {
                        PluginParamKind::Int
                    } else {
                        PluginParamKind::Float
                    },
                    min: raw.min,
                    max: raw.max,
                    default_value: raw.default_value,
                    step: raw.step,
                }
            }
            PARAM_KIND_BOOL => {
                if !raw.default_value.is_finite()
                    || (raw.default_value != 0.0 && raw.default_value != 1.0)
                {
                    return Err(format!("{prefix}: bool default must be 0 or 1."));
                }
                PluginParam {
                    name: param_name,
                    kind: PluginParamKind::Bool,
                    min: 0.0,
                    max: 1.0,
                    default_value: raw.default_value,
                    step: 1.0,
                }
            }
            PARAM_KIND_CHOICE => {
                let count = raw.choice_count as usize;
                if count == 0 || count > MAX_CHOICE_LABELS {
                    return Err(format!(
                        "{prefix}: choice count must be 1..={MAX_CHOICE_LABELS}."
                    ));
                }
                if raw.choices.is_null() {
                    return Err(format!("{prefix}: choice array is NULL."));
                }
                if !raw.default_value.is_finite()
                    || raw.default_value.fract() != 0.0
                    || !(0.0..count as f32).contains(&raw.default_value)
                {
                    return Err(format!("{prefix}: choice default is out of range."));
                }
                let pointers = unsafe { std::slice::from_raw_parts(raw.choices, count) };
                let mut labels = Vec::with_capacity(count);
                for (choice_index, pointer) in pointers.iter().enumerate() {
                    let label = unsafe { read_c_string(*pointer, MAX_NAME_BYTES) }
                        .ok_or_else(|| format!("{prefix}: choice {choice_index} label invalid."))?;
                    labels.push(label);
                }
                PluginParam {
                    name: param_name,
                    kind: PluginParamKind::Choice(labels),
                    min: 0.0,
                    max: (count - 1) as f32,
                    default_value: raw.default_value,
                    step: 1.0,
                }
            }
            PARAM_KIND_COLOR => {
                if !raw.default_value.is_finite()
                    || raw.default_value.fract() != 0.0
                    || !(0.0..=(0x00ff_ffff as f32)).contains(&raw.default_value)
                {
                    return Err(format!(
                        "{prefix}: color default must be packed RGB 0xRRGGBB."
                    ));
                }
                PluginParam {
                    name: param_name,
                    kind: PluginParamKind::Color,
                    min: 0.0,
                    max: 0x00ff_ffff as f32,
                    default_value: raw.default_value,
                    step: 1.0,
                }
            }
            other => {
                return Err(format!("{prefix}: unknown parameter kind {other}."));
            }
        };
        params.push(param);
    }
    Ok(PluginEffect {
        plugin: plugin_name.to_owned(),
        name,
        params,
        apply,
        preview_composite: effect.flags & EFFECT_FLAG_PREVIEW_COMPOSITE != 0,
        preview_only: effect.flags & EFFECT_FLAG_PREVIEW_ONLY != 0,
        top_level_menu: effect.flags & EFFECT_FLAG_TOP_LEVEL_MENU != 0,
    })
}

/// Converts a surface into an RGBA8 buffer (straight alpha).
pub(crate) fn surface_to_rgba(surface: &Surface) -> Vec<u8> {
    surface.as_bytes().to_vec()
}

/// Builds a surface from an RGBA8 buffer; `None` for the wrong size.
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

        let collected =
            unsafe { validate_plugin((&descriptor as *const PluginDesc).cast::<c_void>()) }
                .expect("valid descriptor");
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

        // Wrong ABI version.
        let descriptor = PluginDesc {
            abi_version: ABI_VERSION_V2 + 98,
            name: plugin_name.as_ptr(),
            effect_count: 1,
            effects: effects.as_ptr(),
        };
        assert!(
            unsafe { validate_plugin((&descriptor as *const PluginDesc).cast::<c_void>()) }
                .is_err()
        );

        // No effect.
        let descriptor = PluginDesc {
            abi_version: ABI_VERSION,
            name: plugin_name.as_ptr(),
            effect_count: 0,
            effects: effects.as_ptr(),
        };
        assert!(
            unsafe { validate_plugin((&descriptor as *const PluginDesc).cast::<c_void>()) }
                .is_err()
        );

        // Effect array is NULL.
        let descriptor = PluginDesc {
            abi_version: ABI_VERSION,
            name: plugin_name.as_ptr(),
            effect_count: 1,
            effects: std::ptr::null(),
        };
        assert!(
            unsafe { validate_plugin((&descriptor as *const PluginDesc).cast::<c_void>()) }
                .is_err()
        );

        // Missing apply function.
        let broken = [effect(&effect_name, valid_params, 1, None)];
        let descriptor = PluginDesc {
            abi_version: ABI_VERSION,
            name: plugin_name.as_ptr(),
            effect_count: 1,
            effects: broken.as_ptr(),
        };
        assert!(
            unsafe { validate_plugin((&descriptor as *const PluginDesc).cast::<c_void>()) }
                .is_err()
        );

        // Too many parameters.
        let broken = [effect(&effect_name, valid_params, 5, Some(IDENTITY_APPLY))];
        let descriptor = PluginDesc {
            abi_version: ABI_VERSION,
            name: plugin_name.as_ptr(),
            effect_count: 1,
            effects: broken.as_ptr(),
        };
        assert!(
            unsafe { validate_plugin((&descriptor as *const PluginDesc).cast::<c_void>()) }
                .is_err()
        );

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
        assert!(
            unsafe { validate_plugin((&descriptor as *const PluginDesc).cast::<c_void>()) }
                .is_err()
        );

        // Default outside [min, max].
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
        assert!(
            unsafe { validate_plugin((&descriptor as *const PluginDesc).cast::<c_void>()) }
                .is_err()
        );

        // Invalid step (0).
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
        assert!(
            unsafe { validate_plugin((&descriptor as *const PluginDesc).cast::<c_void>()) }
                .is_err()
        );

        // Missing effect name (empty string).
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
        assert!(
            unsafe { validate_plugin((&descriptor as *const PluginDesc).cast::<c_void>()) }
                .is_err()
        );
    }

    #[test]
    fn validates_v2_typed_parameters_and_preview_flags() {
        let plugin_name = CString::new("Wake").expect("name");
        let effect_name = CString::new("ASCII").expect("name");
        let names: Vec<CString> = ["Scale", "Integer", "Enabled", "Style", "Color"]
            .iter()
            .map(|name| CString::new(*name).unwrap())
            .collect();
        let choices: Vec<CString> = ["Shaded", "Edges", "Line art"]
            .iter()
            .map(|name| CString::new(*name).unwrap())
            .collect();
        let choice_ptrs: Vec<*const c_char> =
            choices.iter().map(|choice| choice.as_ptr()).collect();
        let params = [
            ParamDescV2 {
                name: names[0].as_ptr(),
                kind: PARAM_KIND_FLOAT,
                min: 1.0,
                max: 4.0,
                default_value: 2.0,
                step: 0.1,
                choice_count: 0,
                choices: std::ptr::null(),
            },
            ParamDescV2 {
                name: names[1].as_ptr(),
                kind: PARAM_KIND_INT,
                min: 1.0,
                max: 10.0,
                default_value: 3.0,
                step: 1.0,
                choice_count: 0,
                choices: std::ptr::null(),
            },
            ParamDescV2 {
                name: names[2].as_ptr(),
                kind: PARAM_KIND_BOOL,
                min: 0.0,
                max: 1.0,
                default_value: 1.0,
                step: 1.0,
                choice_count: 0,
                choices: std::ptr::null(),
            },
            ParamDescV2 {
                name: names[3].as_ptr(),
                kind: PARAM_KIND_CHOICE,
                min: 0.0,
                max: 2.0,
                default_value: 1.0,
                step: 1.0,
                choice_count: 3,
                choices: choice_ptrs.as_ptr(),
            },
            ParamDescV2 {
                name: names[4].as_ptr(),
                kind: PARAM_KIND_COLOR,
                min: 0.0,
                max: 0x00ff_ffff as f32,
                default_value: 0x112233 as f32,
                step: 1.0,
                choice_count: 0,
                choices: std::ptr::null(),
            },
        ];
        let effects = [EffectDescV2 {
            name: effect_name.as_ptr(),
            param_count: params.len() as u32,
            params: params.as_ptr(),
            apply: Some(IDENTITY_APPLY),
            flags: EFFECT_FLAG_PREVIEW_COMPOSITE
                | EFFECT_FLAG_PREVIEW_ONLY
                | EFFECT_FLAG_TOP_LEVEL_MENU,
        }];
        let descriptor = PluginDescV2 {
            abi_version: ABI_VERSION_V2,
            name: plugin_name.as_ptr(),
            effect_count: effects.len() as u32,
            effects: effects.as_ptr(),
        };
        let collected =
            unsafe { validate_plugin((&descriptor as *const PluginDescV2).cast::<c_void>()) }
                .expect("valid v2 descriptor");
        let effect = &collected[0];
        assert!(effect.preview_composite);
        assert!(effect.preview_only);
        assert!(effect.top_level_menu);
        assert_eq!(effect.params.len(), 5);
        assert!(matches!(effect.params[1].kind, PluginParamKind::Int));
        assert_eq!(effect.params[1].sanitized(3.6), 4.0);
        let PluginParamKind::Choice(labels) = &effect.params[3].kind else {
            panic!("choice kind missing");
        };
        assert_eq!(labels, &["Shaded", "Edges", "Line art"]);
        assert_eq!(effect.params[3].sanitized(9.0), 2.0);
        assert_eq!(effect.params[4].sanitized(0.0), 0.0);
        assert_eq!(
            effect.default_params(),
            vec![2.0, 3.0, 1.0, 1.0, 0x112233 as f32]
        );
        let host = PluginHost {
            libraries: Vec::new(),
            effects: collected.clone(),
            errors: Vec::new(),
        };
        let menus = host.top_level_menus();
        assert_eq!(menus.len(), 1);
        assert_eq!(menus[0].0, "Wake");
        assert_eq!(menus[0].1[0].1, "ASCII");
    }

    #[test]
    fn param_clamp_and_param_sanitizing() {
        let param = PluginParam {
            name: "Strength".to_owned(),
            kind: PluginParamKind::Float,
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
            preview_composite: false,
            preview_only: false,
            top_level_menu: false,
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
            kind: PluginParamKind::Float,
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
            preview_composite: false,
            preview_only: false,
            top_level_menu: false,
        };
        let input = vec![7u8; 2 * 3 * 4];
        let output = effect.apply_rgba(2, 3, &input, &[0.25]).expect("apply");
        assert_eq!(output, input);

        let failing = PluginEffect {
            plugin: "Test".to_owned(),
            name: "Fail".to_owned(),
            params: vec![param],
            apply: failing_apply,
            preview_composite: false,
            preview_only: false,
            top_level_menu: false,
        };
        let error = failing
            .apply_rgba(2, 3, &input, &[0.5])
            .expect_err("apply must fail");
        assert!(error.contains("error code"));

        // A wrong buffer size is caught.
        assert!(effect.apply_rgba(2, 3, &[0u8; 8], &[]).is_err());
        // An empty image is caught.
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
        // A missing directory is not an error.
        let missing = PluginHost::load_from_dir(Path::new("/nonexistent/vpaint-test-plugins"));
        assert!(missing.is_empty());
        assert!(missing.errors().is_empty());
        // The default directory ends with the expected path segment.
        let dir = PluginHost::default_dir();
        assert!(dir.ends_with(Path::new("vpaint").join("plugins")));
    }
    #[test]
    fn installed_share_plugin_dir_is_searched_outside_portable_mode() {
        let dirs = PluginHost::default_dirs_in(None);
        assert!(!dirs.is_empty());
        let portable = PluginHost::default_dirs_in(Some(Path::new("/opt/vpaint")));
        assert_eq!(portable, vec![PathBuf::from("/opt/vpaint/plugins")]);
        // In a non-installed test binary there is no installed share dir; in
        // an installed layout the path is added once.
        let share = PluginHost::installed_share_dir();
        if let Some(share) = share {
            assert!(dirs.contains(&share));
        }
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
