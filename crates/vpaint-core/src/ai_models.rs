//! Runtime and model-pack registry for the external AI sidecar.
//!
//! Nothing here links ONNX Runtime, Burn, or a second Vulkan device. A pack is
//! files on disk plus a checksum. This build does not open a socket: HTTPS
//! install goes through an injected reader so tests can fail, cancel, and
//! resume without a network. Real MI-GAN and U²-Net weights are not embedded.
//! Their manifests are local-import only until a verified URL exists.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub const MAX_PACK_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackKind {
    Runtime,
    Model,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiTask {
    Inpaint,
    Matte,
}

impl AiTask {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Inpaint => "inpaint",
            Self::Matte => "matte",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackLicense {
    Mit,
    Apache2,
}

impl PackLicense {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Mit => "MIT",
            Self::Apache2 => "Apache-2.0",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackManifest {
    pub id: &'static str,
    pub kind: PackKind,
    pub task: Option<AiTask>,
    pub version: &'static str,
    pub platform: &'static str,
    pub arch: &'static str,
    pub license: PackLicense,
    pub size: u64,
    pub sha256: Option<[u8; 32]>,
    pub https_url: Option<&'static str>,
    pub runtime_id: Option<&'static str>,
    pub min_ram_mb: u32,
    pub min_vram_mb: u32,
    pub entry: &'static str,
    pub note: &'static str,
    pub test_only: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledPack {
    pub id: String,
    pub version: String,
    pub kind: PackKind,
    pub task: Option<AiTask>,
    pub path: PathBuf,
    pub sha256: [u8; 32],
}

#[derive(Debug, PartialEq, Eq)]
pub enum ModelError {
    LicenseRequired,
    TooLarge { size: u64 },
    ChecksumMismatch,
    SizeMismatch { got: u64, expected: u64 },
    RuntimeMissing,
    Cancelled,
    NotHttps,
    Io(String),
    NotInstalled,
}

impl std::fmt::Display for ModelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::LicenseRequired => write!(f, "Accept the pack license before installing."),
            Self::TooLarge { size } => write!(f, "Pack is {size} bytes, above the {MAX_PACK_BYTES} byte limit."),
            Self::ChecksumMismatch => write!(f, "SHA-256 does not match the manifest."),
            Self::SizeMismatch { got, expected } => {
                write!(f, "Pack is {got} bytes, manifest says {expected}.")
            }
            Self::RuntimeMissing => write!(f, "Install the runtime pack before the model pack."),
            Self::Cancelled => write!(f, "Install cancelled. No files were committed."),
            Self::NotHttps => write!(f, "Only https:// URLs are accepted. Nothing was downloaded."),
            Self::Io(err) => write!(f, "{err}"),
            Self::NotInstalled => write!(f, "Pack is not installed."),
        }
    }
}

pub fn test_runtime_bytes() -> &'static [u8] {
    b"vpaint-test-runtime-0.1\nnot a neural model\n"
}

pub fn test_model_bytes(task: AiTask) -> &'static [u8] {
    match task {
        AiTask::Inpaint => b"vpaint-test-migan-fixture\nnot MI-GAN weights\n",
        AiTask::Matte => b"vpaint-test-u2net-fixture\nnot U2-Net weights\n",
    }
}

pub fn builtin_registry() -> Vec<PackManifest> {
    let runtime_hash = sha256(test_runtime_bytes());
    let inpaint_hash = sha256(test_model_bytes(AiTask::Inpaint));
    let matte_hash = sha256(test_model_bytes(AiTask::Matte));
    vec![
        PackManifest {
            id: "test-runtime",
            kind: PackKind::Runtime,
            task: None,
            version: "0.1.0",
            platform: "linux",
            arch: "x86_64",
            license: PackLicense::Mit,
            size: test_runtime_bytes().len() as u64,
            sha256: Some(runtime_hash),
            https_url: None,
            runtime_id: None,
            min_ram_mb: 64,
            min_vram_mb: 0,
            entry: "runtime.bin",
            note: "Test runtime fixture. Not a neural runtime and not a GPU sidecar.",
            test_only: true,
        },
        PackManifest {
            id: "test-migan",
            kind: PackKind::Model,
            task: Some(AiTask::Inpaint),
            version: "0.1.0",
            platform: "any",
            arch: "any",
            license: PackLicense::Mit,
            size: test_model_bytes(AiTask::Inpaint).len() as u64,
            sha256: Some(inpaint_hash),
            https_url: None,
            runtime_id: Some("test-runtime"),
            min_ram_mb: 64,
            min_vram_mb: 0,
            entry: "model.bin",
            note: "Test Object Eraser fixture. Not MI-GAN weights.",
            test_only: true,
        },
        PackManifest {
            id: "test-u2net",
            kind: PackKind::Model,
            task: Some(AiTask::Matte),
            version: "0.1.0",
            platform: "any",
            arch: "any",
            license: PackLicense::Apache2,
            size: test_model_bytes(AiTask::Matte).len() as u64,
            sha256: Some(matte_hash),
            https_url: None,
            runtime_id: Some("test-runtime"),
            min_ram_mb: 64,
            min_vram_mb: 0,
            entry: "model.bin",
            note: "Test Remove Background fixture. Not U²-Net weights.",
            test_only: true,
        },
        PackManifest {
            id: "cpu-sidecar",
            kind: PackKind::Runtime,
            task: None,
            version: "0.0.0-unbundled",
            platform: "linux",
            arch: "x86_64",
            license: PackLicense::Mit,
            size: 0,
            sha256: None,
            https_url: None,
            runtime_id: None,
            min_ram_mb: 512,
            min_vram_mb: 0,
            entry: "sidecar",
            note: "CPU sidecar process. Not linked into the editor. No GPU runtime is bundled. Import a local executable.",
            test_only: false,
        },
        PackManifest {
            id: "migan",
            kind: PackKind::Model,
            task: Some(AiTask::Inpaint),
            version: "0.0.0-import",
            platform: "any",
            arch: "any",
            license: PackLicense::Mit,
            size: 0,
            sha256: None,
            https_url: None,
            runtime_id: Some("cpu-sidecar"),
            min_ram_mb: 2048,
            min_vram_mb: 0,
            entry: "model.bin",
            note: "MI-GAN (MIT) for Object Eraser. Weights are not in git or the release. No verified HTTPS URL in this build; import a local file.",
            test_only: false,
        },
        PackManifest {
            id: "u2net",
            kind: PackKind::Model,
            task: Some(AiTask::Matte),
            version: "0.0.0-import",
            platform: "any",
            arch: "any",
            license: PackLicense::Apache2,
            size: 0,
            sha256: None,
            https_url: None,
            runtime_id: Some("cpu-sidecar"),
            min_ram_mb: 2048,
            min_vram_mb: 0,
            entry: "model.bin",
            note: "U²-Net (Apache-2.0) for Remove Background. Weights are not bundled. Import a local file. Commercial matting packs are not offered.",
            test_only: false,
        },
    ]
}

pub fn default_ai_dir() -> PathBuf {
    if let Some(data_home) = std::env::var_os("XDG_DATA_HOME") {
        PathBuf::from(data_home).join("vpaint").join("ai")
    } else if let Some(home) = std::env::var_os("HOME") {
        PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("vpaint")
            .join("ai")
    } else {
        PathBuf::from("vpaint-ai")
    }
}

pub fn install_bytes(
    root: &Path,
    manifest: &PackManifest,
    bytes: &[u8],
    license_accepted: bool,
    cancel: &AtomicBool,
) -> Result<InstalledPack, ModelError> {
    if !license_accepted {
        return Err(ModelError::LicenseRequired);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(ModelError::Cancelled);
    }
    if manifest.kind == PackKind::Model {
        let runtime = manifest.runtime_id.ok_or(ModelError::RuntimeMissing)?;
        if !list_installed(root)?.iter().any(|pack| pack.id == runtime) {
            return Err(ModelError::RuntimeMissing);
        }
    }
    if bytes.len() as u64 > MAX_PACK_BYTES {
        return Err(ModelError::TooLarge {
            size: bytes.len() as u64,
        });
    }
    if manifest.size != 0 && bytes.len() as u64 != manifest.size {
        return Err(ModelError::SizeMismatch {
            got: bytes.len() as u64,
            expected: manifest.size,
        });
    }
    let digest = sha256(bytes);
    if manifest.sha256.is_some_and(|expected| expected != digest) {
        return Err(ModelError::ChecksumMismatch);
    }
    let final_dir = pack_dir(root, manifest);
    let temp = root.join(format!(".partial-{}-{}", manifest.id, manifest.version));
    let _ = fs::remove_dir_all(&temp);
    fs::create_dir_all(&temp).map_err(|err| ModelError::Io(err.to_string()))?;
    let entry = temp.join(manifest.entry);
    {
        let mut file = fs::File::create(&entry).map_err(|err| ModelError::Io(err.to_string()))?;
        file.write_all(bytes)
            .map_err(|err| ModelError::Io(err.to_string()))?;
        file.sync_all().map_err(|err| ModelError::Io(err.to_string()))?;
    }
    if cancel.load(Ordering::Relaxed) {
        let _ = fs::remove_dir_all(&temp);
        return Err(ModelError::Cancelled);
    }
    if final_dir.exists() {
        let _ = fs::remove_dir_all(&final_dir);
    }
    if let Some(parent) = final_dir.parent() {
        fs::create_dir_all(parent).map_err(|err| ModelError::Io(err.to_string()))?;
    }
    fs::rename(&temp, &final_dir).map_err(|err| ModelError::Io(err.to_string()))?;
    let installed = InstalledPack {
        id: manifest.id.to_owned(),
        version: manifest.version.to_owned(),
        kind: manifest.kind,
        task: manifest.task,
        path: final_dir.join(manifest.entry),
        sha256: digest,
    };
    save_record(root, &installed)?;
    Ok(installed)
}

pub fn import_file(
    root: &Path,
    manifest: &PackManifest,
    path: &Path,
    license_accepted: bool,
    cancel: &AtomicBool,
) -> Result<InstalledPack, ModelError> {
    let bytes = fs::read(path).map_err(|err| ModelError::Io(err.to_string()))?;
    install_bytes(root, manifest, &bytes, license_accepted, cancel)
}

pub fn install_https<F>(
    root: &Path,
    manifest: &PackManifest,
    url: &str,
    license_accepted: bool,
    cancel: &AtomicBool,
    mut fetch: F,
) -> Result<InstalledPack, ModelError>
where
    F: FnMut(&str, &AtomicBool) -> Result<Vec<u8>, String>,
{
    if !url.starts_with("https://") {
        return Err(ModelError::NotHttps);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(ModelError::Cancelled);
    }
    let bytes = fetch(url, cancel).map_err(ModelError::Io)?;
    install_bytes(root, manifest, &bytes, license_accepted, cancel)
}

pub fn uninstall(root: &Path, id: &str) -> Result<(), ModelError> {
    let mut installed = list_installed(root)?;
    let Some(pos) = installed.iter().position(|pack| pack.id == id) else {
        return Err(ModelError::NotInstalled);
    };
    let pack = installed.remove(pos);
    if let Some(parent) = pack.path.parent() {
        let _ = fs::remove_dir_all(parent);
    }
    write_records(root, &installed)
}

pub fn verify(root: &Path, id: &str) -> Result<InstalledPack, ModelError> {
    let pack = list_installed(root)?
        .into_iter()
        .find(|pack| pack.id == id)
        .ok_or(ModelError::NotInstalled)?;
    let bytes = fs::read(&pack.path).map_err(|err| ModelError::Io(err.to_string()))?;
    if sha256(&bytes) != pack.sha256 {
        return Err(ModelError::ChecksumMismatch);
    }
    Ok(pack)
}

pub fn list_installed(root: &Path) -> Result<Vec<InstalledPack>, ModelError> {
    let path = root.join("installed.txt");
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(ModelError::Io(err.to_string())),
    };
    let mut packs = Vec::new();
    for line in text.lines().filter(|line| !line.is_empty()) {
        let mut parts = line.split('\t');
        let id = parts.next().unwrap_or("").to_owned();
        let version = parts.next().unwrap_or("").to_owned();
        let kind = match parts.next() {
            Some("runtime") => PackKind::Runtime,
            _ => PackKind::Model,
        };
        let task = match parts.next() {
            Some("inpaint") => Some(AiTask::Inpaint),
            Some("matte") => Some(AiTask::Matte),
            _ => None,
        };
        let path = PathBuf::from(parts.next().unwrap_or(""));
        let sha = parts.next().unwrap_or("");
        packs.push(InstalledPack {
            id,
            version,
            kind,
            task,
            path,
            sha256: parse_hex32(sha).unwrap_or([0; 32]),
        });
    }
    Ok(packs)
}

pub fn resolve_pair(root: &Path, task: AiTask) -> Result<Option<(PathBuf, PathBuf)>, ModelError> {
    let installed = list_installed(root)?;
    let Some(model) = installed
        .iter()
        .find(|pack| pack.kind == PackKind::Model && pack.task == Some(task))
    else {
        return Ok(None);
    };
    let manifest = builtin_registry()
        .into_iter()
        .find(|pack| pack.id == model.id);
    let runtime_id = manifest.and_then(|pack| pack.runtime_id);
    let Some(runtime_id) = runtime_id else {
        return Ok(None);
    };
    let Some(runtime) = installed.iter().find(|pack| pack.id == runtime_id) else {
        return Ok(None);
    };
    Ok(Some((runtime.path.clone(), model.path.clone())))
}

fn pack_dir(root: &Path, manifest: &PackManifest) -> PathBuf {
    let folder = if manifest.kind == PackKind::Runtime {
        "runtimes"
    } else {
        "models"
    };
    root.join(folder).join(manifest.id).join(manifest.version)
}

fn save_record(root: &Path, pack: &InstalledPack) -> Result<(), ModelError> {
    let mut installed = list_installed(root)?;
    installed.retain(|old| old.id != pack.id);
    installed.push(pack.clone());
    write_records(root, &installed)
}

fn write_records(root: &Path, packs: &[InstalledPack]) -> Result<(), ModelError> {
    fs::create_dir_all(root).map_err(|err| ModelError::Io(err.to_string()))?;
    let temp = root.join(".installed.txt.partial");
    let mut text = String::new();
    for pack in packs {
        let kind = if pack.kind == PackKind::Runtime {
            "runtime"
        } else {
            "model"
        };
        let task = pack.task.map(AiTask::as_str).unwrap_or("-");
        text.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\n",
            pack.id,
            pack.version,
            kind,
            task,
            pack.path.display(),
            hex32(&pack.sha256)
        ));
    }
    fs::write(&temp, text).map_err(|err| ModelError::Io(err.to_string()))?;
    fs::rename(temp, root.join("installed.txt")).map_err(|err| ModelError::Io(err.to_string()))
}

pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    let mut state = [
        0x6a09e667u32,
        0xbb67ae85,
        0x3c6ef372,
        0xa54ff53a,
        0x510e527f,
        0x9b05688c,
        0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (bytes.len() as u64) * 8;
    let mut padded = bytes.to_vec();
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in padded.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut a = state;
        for i in 0..64 {
            let s1 = a[4].rotate_right(6) ^ a[4].rotate_right(11) ^ a[4].rotate_right(25);
            let ch = (a[4] & a[5]) ^ (!a[4] & a[6]);
            let t1 = a[7]
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a[0].rotate_right(2) ^ a[0].rotate_right(13) ^ a[0].rotate_right(22);
            let maj = (a[0] & a[1]) ^ (a[0] & a[2]) ^ (a[1] & a[2]);
            let t2 = s0.wrapping_add(maj);
            a[7] = a[6];
            a[6] = a[5];
            a[5] = a[4];
            a[4] = a[3].wrapping_add(t1);
            a[3] = a[2];
            a[2] = a[1];
            a[1] = a[0];
            a[0] = t1.wrapping_add(t2);
        }
        for i in 0..8 {
            state[i] = state[i].wrapping_add(a[i]);
        }
    }
    let mut out = [0u8; 32];
    for (i, word) in state.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn hex32(bytes: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0xf) as usize] as char);
    }
    out
}

fn parse_hex32(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_empty_matches_the_known_vector() {
        let digest = sha256(b"");
        assert_eq!(
            hex32(&digest),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn registry_has_runtime_and_both_model_tasks_and_no_forbidden_packs() {
        let packs = builtin_registry();
        assert!(packs.iter().any(|pack| pack.kind == PackKind::Runtime));
        assert!(packs.iter().any(|pack| pack.task == Some(AiTask::Inpaint)));
        assert!(packs.iter().any(|pack| pack.task == Some(AiTask::Matte)));
        assert!(packs.iter().all(|pack| pack.https_url.is_none()));
        assert!(packs.iter().all(|pack| pack.id != "rmbg" && pack.id != "flux"));
        assert!(packs.iter().all(|pack| pack.min_vram_mb == 0));
    }

    #[test]
    fn install_requires_runtime_then_model_and_verifies() {
        let root = std::env::temp_dir().join(format!("vpaint-models-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let registry = builtin_registry();
        let runtime = registry.iter().find(|pack| pack.id == "test-runtime").unwrap();
        let model = registry.iter().find(|pack| pack.id == "test-migan").unwrap();
        let cancel = AtomicBool::new(false);
        assert_eq!(
            install_bytes(&root, model, test_model_bytes(AiTask::Inpaint), true, &cancel),
            Err(ModelError::RuntimeMissing)
        );
        install_bytes(&root, runtime, test_runtime_bytes(), true, &cancel).unwrap();
        let installed = install_bytes(
            &root,
            model,
            test_model_bytes(AiTask::Inpaint),
            true,
            &cancel,
        )
        .unwrap();
        assert!(installed.path.exists());
        assert!(verify(&root, "test-migan").is_ok());
        let pair = resolve_pair(&root, AiTask::Inpaint).unwrap().unwrap();
        assert_eq!(pair.1, installed.path);
        uninstall(&root, "test-migan").unwrap();
        assert!(resolve_pair(&root, AiTask::Inpaint).unwrap().is_none());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn bad_checksum_cancel_and_http_do_not_commit() {
        let root = std::env::temp_dir().join(format!("vpaint-models-bad-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let runtime = builtin_registry()
            .into_iter()
            .find(|pack| pack.id == "test-runtime")
            .unwrap();
        let cancel = AtomicBool::new(false);
        let mut wrong = test_runtime_bytes().to_vec();
        wrong[0] ^= 0xff;
        assert_eq!(
            install_bytes(&root, &runtime, &wrong, true, &cancel),
            Err(ModelError::ChecksumMismatch)
        );
        assert!(list_installed(&root).unwrap().is_empty());
        assert_eq!(
            install_bytes(&root, &runtime, test_runtime_bytes(), false, &cancel),
            Err(ModelError::LicenseRequired)
        );
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(
            install_bytes(&root, &runtime, test_runtime_bytes(), true, &cancel),
            Err(ModelError::Cancelled)
        );
        assert!(list_installed(&root).unwrap().is_empty());
        cancel.store(false, Ordering::Relaxed);
        assert_eq!(
            install_https(&root, &runtime, "http://example.invalid/pack", true, &cancel, |_, _| {
                Ok(test_runtime_bytes().to_vec())
            }),
            Err(ModelError::NotHttps)
        );
        let installed = install_https(
            &root,
            &runtime,
            "https://example.invalid/test-runtime",
            true,
            &cancel,
            |url, _| {
                assert!(url.starts_with("https://"));
                Ok(test_runtime_bytes().to_vec())
            },
        )
        .unwrap();
        assert!(installed.path.exists());
        let _ = fs::remove_dir_all(root);
    }
}
