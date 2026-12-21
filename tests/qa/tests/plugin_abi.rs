//! QA for the native effect-plugin ABI v1 (`task-263/264/265`).
//!
//! The host loader lives in the bin-only `vpaint-app` crate and is therefore not
//! importable from this standalone QA package. These tests exercise the same
//! contract from the outside:
//!
//! * build/load the real `vpaint-plugin-sepia` `.so` with `libloading`, resolve
//!   `vpaint_plugin_entry`, validate the descriptor (ABI, names, counts,
//!   parameters) and run the sepia effect on RGBA8 buffers (in-place included);
//! * mirror the host's parameter sanitizing (clamp `[min, max]`, non-finite →
//!   default) and check the plugin's own clamping;
//! * build hostile fixtures with `rustc` (wrong ABI, missing symbol, broken
//!   library, `apply` error) and assert they are rejected/added as errors;
//! * run the app-crate plugin/menu unit tests (`cargo test -p vpaint-app plugin`)
//!   because the headless UI menu is implemented there.

mod common;

use std::ffi::{CStr, c_char};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use libloading::Library;
use vpaint_plugin::{
    ABI_VERSION, ABI_VERSION_V2, APPLY_INVALID, APPLY_OK, EFFECT_FLAG_PREVIEW_COMPOSITE,
    EFFECT_FLAG_PREVIEW_ONLY, EffectDesc, MAX_PARAMS, PARAM_KIND_BOOL,
    PARAM_KIND_CHOICE, PARAM_KIND_COLOR, PARAM_KIND_FLOAT, PluginDesc, PluginDescV2,
};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root")
}

fn sepia_library_path() -> PathBuf {
    if let Some(path) = std::env::var_os("VPAINT_SEPIA_PLUGIN") {
        return PathBuf::from(path);
    }
    let candidate = workspace_root()
        .join("target")
        .join("debug")
        .join("libvpaint_plugin_sepia.so");
    if candidate.is_file() {
        return candidate;
    }
    // Self-sufficient fallback when the QA suite is run without test-all.sh.
    let status = Command::new("cargo")
        .args(["build", "-p", "vpaint-plugin-sepia"])
        .current_dir(workspace_root())
        .status()
        .expect("cargo build -p vpaint-plugin-sepia");
    assert!(status.success(), "sample plugin must build");
    assert!(
        candidate.is_file(),
        "expected the sample plugin at {}",
        candidate.display()
    );
    candidate
}

fn preview_library_path() -> PathBuf {
    if let Some(path) = std::env::var_os("VPAINT_PREVIEW_PLUGIN") {
        return PathBuf::from(path);
    }
    let candidate = workspace_root()
        .join("target")
        .join("debug")
        .join("libvpaint_plugin_v2_preview.so");
    if candidate.is_file() {
        return candidate;
    }
    let status = Command::new("cargo")
        .args(["build", "-p", "vpaint-plugin-v2-preview"])
        .current_dir(workspace_root())
        .status()
        .expect("cargo build -p vpaint-plugin-v2-preview");
    assert!(status.success(), "v2 sample plugin must build");
    assert!(candidate.is_file());
    candidate
}

struct LoadedPlugin {
    // Field order matters: the library must outlive the descriptor/function
    // pointers derived from it.
    _library: Library,
    desc: PluginDesc,
}

unsafe fn load_plugin(path: &Path) -> LoadedPlugin {
    // SAFETY: loading arbitrary code is inherently unsafe; the tests only load
    // libraries built from this workspace's trusted sources/fixtures.
    let library = unsafe { Library::new(path) }
        .unwrap_or_else(|error| panic!("load {}: {error}", path.display()));
    let entry: libloading::Symbol<unsafe extern "C" fn() -> *const PluginDesc> =
        unsafe { library.get(b"vpaint_plugin_entry\0") }
            .unwrap_or_else(|error| panic!("symbol in {}: {error}", path.display()));
    let descriptor = unsafe { entry() };
    assert!(!descriptor.is_null(), "entry returned null");
    let desc = unsafe { *descriptor };
    LoadedPlugin {
        _library: library,
        desc,
    }
}

// ---------------------------------------------------------------------------
// Host-side validation mirror (same rules as app::plugins)
// ---------------------------------------------------------------------------

const MAX_EFFECTS_PER_PLUGIN: usize = 64;
const MAX_PLUGIN_NAME_BYTES: usize = 128;
const MAX_NAME_BYTES: usize = 256;

unsafe fn c_string(pointer: *const c_char, max_bytes: usize) -> Result<String, String> {
    if pointer.is_null() {
        return Err("null string".to_owned());
    }
    // SAFETY: the descriptor contract requires NUL-terminated UTF-8 strings.
    let bytes = unsafe { CStr::from_ptr(pointer) }.to_bytes();
    if bytes.len() > max_bytes {
        return Err(format!("string too long ({} bytes)", bytes.len()));
    }
    std::str::from_utf8(bytes)
        .map(str::to_owned)
        .map_err(|_| "string is not UTF-8".to_owned())
}

fn validate_descriptor(desc: &PluginDesc) -> Result<(), String> {
    if desc.abi_version != ABI_VERSION {
        return Err(format!(
            "ABI version {} is not supported (expected {ABI_VERSION}).",
            desc.abi_version
        ));
    }
    unsafe { c_string(desc.name, MAX_PLUGIN_NAME_BYTES)? };
    if desc.effect_count == 0 || desc.effect_count as usize > MAX_EFFECTS_PER_PLUGIN {
        return Err(format!("effect_count {}", desc.effect_count));
    }
    if desc.effects.is_null() {
        return Err("effects is null".to_owned());
    }
    for index in 0..desc.effect_count as usize {
        let effect = unsafe { &*desc.effects.add(index) };
        unsafe { c_string(effect.name, MAX_NAME_BYTES)? };
        if effect.param_count as usize > MAX_PARAMS {
            return Err(format!("efekt {index}: param_count {}", effect.param_count));
        }
        if effect.apply.is_none() {
            return Err(format!("effect {index}: missing apply"));
        }
        for param_index in 0..effect.param_count as usize {
            let param = &effect.params[param_index];
            unsafe { c_string(param.name, MAX_NAME_BYTES)? };
            if !param.min.is_finite()
                || !param.max.is_finite()
                || !param.default_value.is_finite()
                || !param.step.is_finite()
            {
                return Err(format!("effect {index} param {param_index}: non-finite"));
            }
            if param.min > param.max
                || param.default_value < param.min
                || param.default_value > param.max
            {
                return Err(format!("effect {index} param {param_index}: bad range"));
            }
        }
    }
    Ok(())
}

fn effect_of(plugin: &LoadedPlugin, index: usize) -> &EffectDesc {
    assert!((index as u32) < plugin.desc.effect_count);
    unsafe { &*plugin.desc.effects.add(index) }
}

fn host_sanitized(effect: &EffectDesc, values: &[f32]) -> Vec<f32> {
    (0..effect.param_count as usize)
        .map(|index| {
            let param = &effect.params[index];
            let value = values.get(index).copied().unwrap_or(param.default_value);
            if value.is_finite() {
                value.clamp(param.min, param.max)
            } else {
                param.default_value
            }
        })
        .collect()
}

fn call_apply(
    effect: &EffectDesc,
    width: u32,
    height: u32,
    input: &[u8],
    params: &[f32],
) -> (i32, Vec<u8>) {
    let mut output = vec![0u8; input.len()];
    let apply = effect.apply.expect("apply function");
    let code = unsafe {
        apply(
            input.as_ptr(),
            width,
            height,
            params.as_ptr(),
            params.len() as u32,
            output.as_mut_ptr(),
        )
    };
    (code, output)
}

fn call_apply_in_place(
    effect: &EffectDesc,
    width: u32,
    height: u32,
    buffer: &mut [u8],
    params: &[f32],
) -> i32 {
    let apply = effect.apply.expect("apply function");
    unsafe {
        apply(
            buffer.as_ptr(),
            width,
            height,
            params.as_ptr(),
            params.len() as u32,
            buffer.as_mut_ptr(),
        )
    }
}

// ---------------------------------------------------------------------------
// Hostile fixture compiler
// ---------------------------------------------------------------------------

fn rustc_fixture(name: &str, source: &str) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let directory = std::env::temp_dir().join(format!(
        "vpaint-qa-plugin-{name}-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&directory).expect("fixture dir");
    let source_path = directory.join(format!("{name}.rs"));
    std::fs::write(&source_path, source).expect("fixture source");
    let library_path = directory.join(format!("lib{name}.so"));
    let status = Command::new("rustc")
        .args(["--edition", "2024", "--crate-type", "cdylib", "-O", "-o"])
        .arg(&library_path)
        .arg(&source_path)
        .status()
        .expect("rustc");
    assert!(status.success(), "fixture {name} must compile");
    library_path
}

const FIXTURE_HEADER: &str = r#"
use core::ffi::c_char;
#[repr(C)]
pub struct Param {
    pub name: *const c_char,
    pub min: f32,
    pub max: f32,
    pub default_value: f32,
    pub step: f32,
}
#[repr(C)]
pub struct Effect {
    pub name: *const c_char,
    pub param_count: u32,
    pub params: [Param; 4],
    pub apply: Option<unsafe extern "C" fn(*const u8, u32, u32, *const f32, u32, *mut u8) -> i32>,
}
#[repr(C)]
pub struct Desc {
    pub abi_version: u32,
    pub name: *const c_char,
    pub effect_count: u32,
    pub effects: *const Effect,
}
unsafe impl Sync for Param {}
unsafe impl Sync for Effect {}
unsafe impl Sync for Desc {}
"#;

fn wrong_abi_plugin() -> PathBuf {
    let source = format!(
        r#"{FIXTURE_HEADER}
static NAME: &[u8] = b"Wrong ABI\0";
static EFFECTS: [Effect; 0] = [];
static DESC: Desc = Desc {{
    abi_version: 99,
    name: NAME.as_ptr().cast::<c_char>(),
    effect_count: 0,
    effects: core::ptr::null(),
}};
#[unsafe(no_mangle)]
pub extern "C" fn vpaint_plugin_entry() -> *const Desc {{
    &DESC
}}
"#
    );
    rustc_fixture("wrong_abi", &source)
}

fn no_entry_plugin() -> PathBuf {
    rustc_fixture(
        "no_entry",
        r#"
#[unsafe(no_mangle)]
pub extern "C" fn not_the_entry() {}
"#,
    )
}

fn failing_apply_plugin() -> PathBuf {
    let source = format!(
        r#"{FIXTURE_HEADER}
static NAME: &[u8] = b"Bad Apply\0";
static EFFECT_NAME: &[u8] = b"Bad\0";
static PARAM_NAME: &[u8] = b"Amount\0";
const EMPTY: Param = Param {{
    name: core::ptr::null(),
    min: 0.0,
    max: 0.0,
    default_value: 0.0,
    step: 0.0,
}};
unsafe extern "C" fn apply_bad(
    _input: *const u8,
    _width: u32,
    _height: u32,
    _params: *const f32,
    _count: u32,
    _output: *mut u8,
) -> i32 {{
    {APPLY_INVALID}
}}
static EFFECTS: [Effect; 1] = [Effect {{
    name: EFFECT_NAME.as_ptr().cast::<c_char>(),
    param_count: 1,
    params: [
        Param {{
            name: PARAM_NAME.as_ptr().cast::<c_char>(),
            min: 0.0,
            max: 1.0,
            default_value: 1.0,
            step: 0.05,
        }},
        EMPTY,
        EMPTY,
        EMPTY,
    ],
    apply: Some(apply_bad),
}}];
static DESC: Desc = Desc {{
    abi_version: {ABI_VERSION},
    name: NAME.as_ptr().cast::<c_char>(),
    effect_count: 1,
    effects: EFFECTS.as_ptr(),
}};
#[unsafe(no_mangle)]
pub extern "C" fn vpaint_plugin_entry() -> *const Desc {{
    &DESC
}}
"#
    );
    rustc_fixture("failing_apply", &source)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn sample_plugin_descriptor_is_valid_abi_v1() {
    let path = sepia_library_path();
    assert!(path.is_file(), "sample plugin missing: {}", path.display());
    let plugin = unsafe { load_plugin(&path) };
    validate_descriptor(&plugin.desc).expect("sepia descriptor is valid");
    assert_eq!(plugin.desc.abi_version, 1);
    assert_eq!(
        unsafe { c_string(plugin.desc.name, 128).unwrap() },
        "Sepia Sample"
    );
    assert_eq!(plugin.desc.effect_count, 1);
    let effect = effect_of(&plugin, 0);
    assert_eq!(unsafe { c_string(effect.name, 256).unwrap() }, "Sepia");
    assert_eq!(effect.param_count, 1);
    let param = &effect.params[0];
    assert_eq!(unsafe { c_string(param.name, 256).unwrap() }, "Amount");
    assert_eq!((param.min, param.max), (0.0, 1.0));
    assert_eq!(param.default_value, 1.0);
    assert_eq!(param.step, 0.05);
    assert!(effect.apply.is_some());
    // Unused parameter slots are zeroed.
    for slot in &effect.params[1..] {
        assert!(slot.name.is_null());
        assert_eq!(
            (slot.min, slot.max, slot.default_value, slot.step),
            (0.0, 0.0, 0.0, 0.0)
        );
    }
}

#[test]
fn sepia_matches_the_matrix_and_supports_in_place() {
    let plugin = unsafe { load_plugin(&sepia_library_path()) };
    let effect = effect_of(&plugin, 0);
    let pixels: Vec<u8> = vec![
        200, 100, 50, 255, //
        0, 0, 0, 0, //
        255, 255, 255, 128, //
        10, 220, 90, 64,
    ];
    // Full effect: classic sepia matrix, alpha untouched.
    let params = host_sanitized(effect, &[1.0]);
    let (code, output) = call_apply(effect, 2, 2, &pixels, &params);
    assert_eq!(code, APPLY_OK);
    let expected = |r: f32, g: f32, b: f32| {
        [
            (0.393 * r + 0.769 * g + 0.189 * b)
                .round()
                .clamp(0.0, 255.0) as u8,
            (0.349 * r + 0.686 * g + 0.168 * b)
                .round()
                .clamp(0.0, 255.0) as u8,
            (0.272 * r + 0.534 * g + 0.131 * b)
                .round()
                .clamp(0.0, 255.0) as u8,
        ]
    };
    let first = expected(200.0, 100.0, 50.0);
    assert_eq!(
        (output[0], output[1], output[2], output[3]),
        (first[0], first[1], first[2], 255)
    );
    // Documented reference for (200,100,50): (165,147,114).
    assert_eq!(first, [165, 147, 114]);
    for index in 0..4 {
        assert_eq!(
            output[index * 4 + 3],
            pixels[index * 4 + 3],
            "alpha at pixel {index}"
        );
    }
    // Amount 0 is a byte-exact copy; mixed amount uses the documented formula.
    let zero = host_sanitized(effect, &[0.0]);
    assert_eq!(call_apply(effect, 2, 2, &pixels, &zero).1, pixels);
    let half = host_sanitized(effect, &[0.5]);
    let (_, mixed) = call_apply(effect, 2, 2, &pixels, &half);
    let (r, g, b) = (
        f32::from(pixels[0]),
        f32::from(pixels[1]),
        f32::from(pixels[2]),
    );
    let sepia = [
        0.393 * r + 0.769 * g + 0.189 * b,
        0.349 * r + 0.686 * g + 0.168 * b,
        0.272 * r + 0.534 * g + 0.131 * b,
    ];
    for channel in 0..3 {
        let original = f32::from(pixels[channel]);
        let expected = (original + (sepia[channel] - original) * 0.5)
            .round()
            .clamp(0.0, 255.0) as u8;
        assert_eq!(mixed[channel], expected, "channel {channel}");
    }
    // Host sanitizing clamps to [0,1] / non-finite -> default 1.
    assert_eq!(
        call_apply(effect, 2, 2, &pixels, &host_sanitized(effect, &[7.0])).1,
        output
    );
    assert_eq!(
        call_apply(effect, 2, 2, &pixels, &host_sanitized(effect, &[-7.0])).1,
        pixels
    );
    assert_eq!(
        call_apply(effect, 2, 2, &pixels, &host_sanitized(effect, &[f32::NAN])).1,
        output
    );
    // The plugin also clamps direct (unsanitized) non-finite amounts itself.
    let (_, nan_direct) = call_apply(effect, 2, 2, &pixels, &[f32::NAN]);
    assert_eq!(nan_direct, output);
    // In-place application produces the same result.
    let mut in_place = pixels.clone();
    assert_eq!(
        call_apply_in_place(effect, 2, 2, &mut in_place, &params),
        APPLY_OK
    );
    assert_eq!(in_place, output);
    // Missing parameter (param_count 0) means full effect.
    let (code, missing) = call_apply(effect, 2, 2, &pixels, &[]);
    assert_eq!(code, APPLY_OK);
    assert_eq!(missing, output);
}

#[test]
fn abi_and_loading_errors_are_rejected() {
    // Wrong ABI version: library loads, validation rejects it.
    let wrong = unsafe { load_plugin(&wrong_abi_plugin()) };
    let error = validate_descriptor(&wrong.desc).expect_err("wrong ABI must be rejected");
    assert!(error.contains("ABI version 99"), "{error}");
    // Missing entry symbol: loading the symbol fails.
    let missing = unsafe { Library::new(no_entry_plugin()) }.expect("library itself loads");
    let symbol = unsafe {
        missing.get::<unsafe extern "C" fn() -> *const PluginDesc>(b"vpaint_plugin_entry\0")
    };
    assert!(symbol.is_err(), "missing entry symbol must be an error");
    // Broken/truncated library files fail to load (no panic).
    let valid = std::fs::read(sepia_library_path()).expect("read sample plugin");
    for (name, bytes) in [
        ("garbage", b"not a shared object".to_vec()),
        ("truncated", valid[..16].to_vec()),
    ] {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "vpaint-qa-broken-{name}-{}-{unique}.so",
            std::process::id()
        ));
        std::fs::write(&path, bytes).expect("write broken plugin");
        assert!(
            unsafe { Library::new(&path) }.is_err(),
            "broken library {name} must fail to load"
        );
        let _ = std::fs::remove_file(path);
    }
}

#[test]
fn apply_error_codes_and_parameter_validation() {
    // A plugin whose descriptor is valid but whose apply reports APPLY_INVALID.
    let plugin = unsafe { load_plugin(&failing_apply_plugin()) };
    validate_descriptor(&plugin.desc).expect("fixture descriptor is valid");
    let effect = effect_of(&plugin, 0);
    let input = [1u8, 2, 3, 255];
    let params = host_sanitized(effect, &[0.5]);
    let (code, _) = call_apply(effect, 1, 1, &input, &params);
    assert_eq!(code, APPLY_INVALID);
    assert_ne!(code, APPLY_OK);
    // The real sample plugin rejects invalid argument combinations.
    let sepia = unsafe { load_plugin(&sepia_library_path()) };
    let effect = effect_of(&sepia, 0);
    let apply = effect.apply.expect("apply");
    let input = [1u8, 2, 3, 255];
    let mut output = [0u8; 4];
    // Zero dimensions.
    assert_eq!(
        unsafe { apply(input.as_ptr(), 0, 1, [1.0].as_ptr(), 1, output.as_mut_ptr()) },
        APPLY_INVALID
    );
    // Too many parameters (ABI allows at most MAX_PARAMS).
    let too_many = [1.0f32; MAX_PARAMS + 1];
    assert_eq!(
        unsafe {
            apply(
                input.as_ptr(),
                1,
                1,
                too_many.as_ptr(),
                too_many.len() as u32,
                output.as_mut_ptr(),
            )
        },
        APPLY_INVALID
    );
    // Null parameter pointer with a non-zero count.
    assert_eq!(
        unsafe {
            apply(
                input.as_ptr(),
                1,
                1,
                std::ptr::null(),
                1,
                output.as_mut_ptr(),
            )
        },
        APPLY_INVALID
    );
    // Valid call succeeds.
    assert_eq!(
        unsafe { apply(input.as_ptr(), 1, 1, [1.0].as_ptr(), 1, output.as_mut_ptr()) },
        APPLY_OK
    );
}

#[test]
fn v2_sample_plugin_has_typed_params_and_preview_flags() {
    let path = preview_library_path();
    let library = unsafe { Library::new(&path) }
        .unwrap_or_else(|error| panic!("load {}: {error}", path.display()));
    let entry: libloading::Symbol<unsafe extern "C" fn() -> *const PluginDescV2> =
        unsafe { library.get(b"vpaint_plugin_entry ") }
            .unwrap_or_else(|error| panic!("symbol in {}: {error}", path.display()));
    let descriptor = unsafe { entry() };
    assert!(!descriptor.is_null());
    let desc = unsafe { &*descriptor };
    assert_eq!(desc.abi_version, ABI_VERSION_V2);
    assert_eq!(desc.effect_count, 1);
    assert!(!desc.effects.is_null());
    let effect = unsafe { &*desc.effects };
    assert_eq!(effect.param_count, 4);
    assert!(effect.apply.is_some());
    assert_eq!(
        effect.flags & (EFFECT_FLAG_PREVIEW_COMPOSITE | EFFECT_FLAG_PREVIEW_ONLY),
        EFFECT_FLAG_PREVIEW_COMPOSITE | EFFECT_FLAG_PREVIEW_ONLY
    );
    let params = unsafe { std::slice::from_raw_parts(effect.params, 4) };
    assert_eq!(params[0].kind, PARAM_KIND_FLOAT);
    assert_eq!(params[1].kind, PARAM_KIND_BOOL);
    assert_eq!(params[2].kind, PARAM_KIND_CHOICE);
    assert_eq!(params[3].kind, PARAM_KIND_COLOR);
    assert_eq!(params[2].choice_count, 2);
    let choice_ptrs = unsafe { std::slice::from_raw_parts(params[2].choices, 2) };
    assert_eq!(
        unsafe { CStr::from_ptr(choice_ptrs[1]) }.to_bytes(),
        b"Bright"
    );
    let apply = effect.apply.expect("apply");
    let input = [10u8, 20, 30, 255];
    let values = [1.0f32, 0.0, 0.0, 0x336699 as f32];
    let mut output = [0u8; 4];
    assert_eq!(
        unsafe {
            apply(
                input.as_ptr(),
                1,
                1,
                values.as_ptr(),
                values.len() as u32,
                output.as_mut_ptr(),
            )
        },
        APPLY_OK
    );
    assert_eq!(output, [0x33, 0x66, 0x99, 255]);
}

#[test]
fn app_plugin_menu_and_host_unit_tests_pass() {
    // The headless menu/host loader implementation lives in the bin-only app
    // crate; its unit tests are the authoritative check and are run here as an
    // integration step.
    let output = Command::new("cargo")
        .args([
            "test",
            "-p",
            "vpaint-app",
            "--target-dir",
            "target",
            "plugin",
        ])
        .current_dir(workspace_root())
        .output()
        .expect("cargo test -p vpaint-app plugin");
    assert!(
        output.status.success(),
        "app plugin/menu tests failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("test result: ok"),
        "expected green app tests, got:\n{stdout}"
    );
}
