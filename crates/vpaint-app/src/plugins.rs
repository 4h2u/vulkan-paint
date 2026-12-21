//! Native effect plugin host (ABI v1).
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

use std::ffi::c_char;
use std::path::{Path, PathBuf};

use libloading::Library;
use vpaint_core::{Rgba8, Surface};
use vpaint_plugin::{ABI_VERSION, APPLY_OK, ApplyFn, MAX_PARAMS, PluginDesc, VpaintEffect};

/// Symbol name of the plugin entry point (NUL-terminated for `libloading`).
pub(crate) const PLUGIN_ENTRY_SYMBOL: &[u8] = b"vpaint_plugin_entry\0";
/// Maximum number of effects per plugin (protection against malformed descriptors).
pub(crate) const MAX_EFFECTS_PER_PLUGIN: usize = 64;
/// Maximum length of a plugin name (bytes without NUL).
pub(crate) const MAX_PLUGIN_NAME_BYTES: usize = 128;
/// Maximum length of an effect/parameter name (bytes without NUL).
pub(crate) const MAX_NAME_BYTES: usize = 256;

/// A validated plugin parameter (slider).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PluginParam {
    pub(crate) name: String,
    pub(crate) min: f32,
    pub(crate) max: f32,
    pub(crate) default_value: f32,
    pub(crate) step: f32,
}

impl PluginParam {
    /// Clamps a parameter value to `[min, max]`; NaN/Infinity -> default.
    pub(crate) fn sanitized(&self, value: f32) -> f32 {
        if value.is_finite() {
            value.clamp(self.min, self.max)
        } else {
            self.default_value
        }
    }
}

/// A loaded plugin effect with copied metadata and a function pointer.
#[derive(Clone, Debug)]
pub(crate) struct PluginEffect {
    pub(crate) plugin: String,
    pub(crate) name: String,
    pub(crate) params: Vec<PluginParam>,
    apply: ApplyFn,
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

    /// Loads every `.so` file from the default directory.
    pub(crate) fn load_default() -> Self {
        Self::load_default_in(None)
    }

    /// Loads every `.so` file from the portable or default directory.
    pub(crate) fn load_default_in(portable_root: Option<&Path>) -> Self {
        Self::load_from_dir(&Self::default_dir_in(portable_root))
    }

    /// Loads every `.so` file from `dir` (missing directory = no plugins).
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

    /// Effects from all successfully loaded plugins.
    pub(crate) fn effects(&self) -> &[PluginEffect] {
        &self.effects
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

/// Validates a plugin descriptor and copies every effect.
///
/// # Safety
/// `descriptor` must be null or a valid pointer to a [`PluginDesc`]
/// with statically valid pointers.
unsafe fn validate_plugin(descriptor: *const PluginDesc) -> Result<Vec<PluginEffect>, String> {
    if descriptor.is_null() {
        return Err("vpaint_plugin_entry lieferte NULL.".to_owned());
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

        // Wrong ABI version.
        let descriptor = PluginDesc {
            abi_version: ABI_VERSION + 1,
            name: plugin_name.as_ptr(),
            effect_count: 1,
            effects: effects.as_ptr(),
        };
        assert!(unsafe { validate_plugin(&descriptor) }.is_err());

        // No effect.
        let descriptor = PluginDesc {
            abi_version: ABI_VERSION,
            name: plugin_name.as_ptr(),
            effect_count: 0,
            effects: effects.as_ptr(),
        };
        assert!(unsafe { validate_plugin(&descriptor) }.is_err());

        // Effect array is NULL.
        let descriptor = PluginDesc {
            abi_version: ABI_VERSION,
            name: plugin_name.as_ptr(),
            effect_count: 1,
            effects: std::ptr::null(),
        };
        assert!(unsafe { validate_plugin(&descriptor) }.is_err());

        // Missing apply function.
        let broken = [effect(&effect_name, valid_params, 1, None)];
        let descriptor = PluginDesc {
            abi_version: ABI_VERSION,
            name: plugin_name.as_ptr(),
            effect_count: 1,
            effects: broken.as_ptr(),
        };
        assert!(unsafe { validate_plugin(&descriptor) }.is_err());

        // Too many parameters.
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
        assert!(unsafe { validate_plugin(&descriptor) }.is_err());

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
        assert!(unsafe { validate_plugin(&descriptor) }.is_err());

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
