use libloading::Library;
use std::ffi::{CStr, c_char};
use std::path::{Path, PathBuf};
use std::process::Command;
use vpaint_plugin::{
    ABI_VERSION_V2, APPLY_INVALID, APPLY_OK, EFFECT_FLAG_PREVIEW_COMPOSITE,
    EFFECT_FLAG_PREVIEW_ONLY, EFFECT_FLAG_TOP_LEVEL_MENU, PARAM_KIND_BOOL, PARAM_KIND_CHOICE,
    PARAM_KIND_COLOR, PARAM_KIND_INT, PluginDescV2,
};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}
fn library_path() -> PathBuf {
    let path = root().join("target/debug/libvpaint_plugin_ascii_wake.so");
    if !path.is_file() {
        let status = Command::new("cargo")
            .args(["build", "-p", "vpaint-plugin-ascii-wake"])
            .current_dir(root())
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}
struct Loaded {
    _library: Library,
    desc: PluginDescV2,
}
fn load() -> Loaded {
    let library = unsafe { Library::new(library_path()) }.expect("ASCII Wake library");
    let entry: libloading::Symbol<unsafe extern "C" fn() -> *const PluginDescV2> =
        unsafe { library.get(b"vpaint_plugin_entry\0") }.unwrap();
    let desc = unsafe { *entry() };
    Loaded {
        _library: library,
        desc,
    }
}
fn string(pointer: *const c_char) -> String {
    unsafe { CStr::from_ptr(pointer) }
        .to_str()
        .unwrap()
        .to_owned()
}

#[test]
fn real_ascii_wake_descriptor_pixels_flags_and_in_place() {
    let loaded = load();
    let desc = loaded.desc;
    assert_eq!(desc.abi_version, ABI_VERSION_V2);
    assert_eq!(string(desc.name), "ASCII Wake");
    assert_eq!(desc.effect_count, 1);
    let effect = unsafe { &*desc.effects };
    assert_eq!(effect.param_count, 16);
    assert_ne!(effect.flags & EFFECT_FLAG_PREVIEW_COMPOSITE, 0);
    assert_ne!(effect.flags & EFFECT_FLAG_PREVIEW_ONLY, 0);
    assert_ne!(effect.flags & EFFECT_FLAG_TOP_LEVEL_MENU, 0);
    let params = unsafe { std::slice::from_raw_parts(effect.params, effect.param_count as usize) };
    assert_eq!(params[0].kind, PARAM_KIND_INT);
    assert_eq!(params[2].kind, PARAM_KIND_CHOICE);
    assert_eq!(params[4].kind, PARAM_KIND_BOOL);
    assert_eq!(params[13].kind, PARAM_KIND_COLOR);
    assert_eq!(params[15].kind, vpaint_plugin::PARAM_KIND_FLOAT);
    assert_eq!(params[3].choice_count, 5);
    assert_eq!(params[0].default_value, 93.0);
    assert_eq!(params[3].default_value, 1.0);
    assert_eq!(params[4].default_value, 1.0);
    assert_eq!(params[15].default_value, 172.0);
    let defaults: Vec<f32> = params.iter().map(|p| p.default_value).collect();
    let apply = effect.apply.unwrap();
    for (w, h) in [(1u32, 1u32), (7, 5), (31, 17)] {
        let mut input = vec![0u8; (w * h * 4) as usize];
        for (i, p) in input.chunks_exact_mut(4).enumerate() {
            p.copy_from_slice(&[
                (i * 37) as u8,
                (i * 61) as u8,
                (i * 97) as u8,
                (i * 19) as u8,
            ]);
        }
        let mut a = vec![0u8; input.len()];
        let mut b = vec![0u8; input.len()];
        assert_eq!(
            unsafe {
                apply(
                    input.as_ptr(),
                    w,
                    h,
                    defaults.as_ptr(),
                    defaults.len() as u32,
                    a.as_mut_ptr(),
                )
            },
            APPLY_OK
        );
        assert_eq!(
            unsafe {
                apply(
                    input.as_ptr(),
                    w,
                    h,
                    defaults.as_ptr(),
                    defaults.len() as u32,
                    b.as_mut_ptr(),
                )
            },
            APPLY_OK
        );
        assert_eq!(a, b);
        for (src, dst) in input.chunks_exact(4).zip(a.chunks_exact(4)) {
            assert_eq!(src[3], dst[3]);
        }
        let mut in_place = input.clone();
        assert_eq!(
            unsafe {
                apply(
                    in_place.as_ptr(),
                    w,
                    h,
                    defaults.as_ptr(),
                    defaults.len() as u32,
                    in_place.as_mut_ptr(),
                )
            },
            APPLY_OK
        );
        assert_eq!(in_place, a);
    }
    assert_eq!(
        unsafe {
            apply(
                std::ptr::null(),
                1,
                1,
                defaults.as_ptr(),
                defaults.len() as u32,
                vec![0u8; 4].as_mut_ptr(),
            )
        },
        APPLY_INVALID
    );
}
