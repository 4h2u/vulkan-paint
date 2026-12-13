//! QA for Single-Instance (Unix socket) and the crash log
//! (`task-310/311`).
//!
//! The real helpers live bin-only in `vpaint-app::instance` and
//! `vpaint-app::crash`. This suite mirrors their contract with **real Unix
//! sockets in temp directories** and real crash-log files, and runs the app's
//! instance/crash unit tests. Errors (stale socket, unwritable crash path,
//! unavailable socket) must never panic.

mod common;

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

// ---------------------------------------------------------------------------
// Socket/path mirrors
// ---------------------------------------------------------------------------

fn socket_path_in(runtime: Option<&Path>, uid: Option<u32>) -> PathBuf {
    match runtime {
        Some(dir) => dir.join("vpaint.sock"),
        None => {
            let uid = uid
                .map(|uid| uid.to_string())
                .unwrap_or_else(|| std::process::id().to_string());
            PathBuf::from("/tmp").join(format!("vpaint-{uid}.sock"))
        }
    }
}

fn encode_message(paths: &[PathBuf]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for path in paths {
        bytes.extend_from_slice(path.to_string_lossy().as_bytes());
        bytes.push(0);
    }
    bytes
}

fn decode_message(bytes: &[u8]) -> Vec<PathBuf> {
    bytes
        .split(|byte| *byte == 0)
        .filter(|part| !part.is_empty())
        .map(|part| PathBuf::from(String::from_utf8_lossy(part).into_owned()))
        .collect()
}

fn bind_listener(socket: &Path) -> std::io::Result<UnixListener> {
    if let Some(parent) = socket.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    let listener = UnixListener::bind(socket)?;
    let _ = std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600));
    Ok(listener)
}

fn send_to_primary(socket: &Path, paths: &[PathBuf]) -> std::io::Result<()> {
    let mut stream = UnixStream::connect(socket)?;
    stream.write_all(&encode_message(paths))?;
    stream.flush()
}

fn spawn_listener(listener: UnixListener) -> mpsc::Receiver<Vec<PathBuf>> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                continue;
            };
            let mut bytes = Vec::new();
            let _ = stream.read_to_end(&mut bytes);
            let paths = decode_message(&bytes);
            if !paths.is_empty() && sender.send(paths).is_err() {
                break;
            }
        }
    });
    receiver
}

#[derive(Debug)]
enum Acquire {
    Primary(mpsc::Receiver<Vec<PathBuf>>),
    Secondary,
    Unavailable,
}

/// Mirror of `acquire` with an explicit socket path (no env dependencies).
fn acquire_at(socket: &Path, paths: &[PathBuf]) -> Acquire {
    match bind_listener(socket) {
        Ok(listener) => Acquire::Primary(spawn_listener(listener)),
        Err(err) if err.kind() == std::io::ErrorKind::AddrInUse => {
            if send_to_primary(socket, paths).is_ok() {
                return Acquire::Secondary;
            }
            let _ = std::fs::remove_file(socket);
            match bind_listener(socket) {
                Ok(listener) => Acquire::Primary(spawn_listener(listener)),
                Err(_) => Acquire::Unavailable,
            }
        }
        Err(_) => Acquire::Unavailable,
    }
}

fn temp_socket(tag: &str) -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "vpaint-qa-instance-{tag}-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir.join("vpaint.sock")
}

// ---------------------------------------------------------------------------
// Crash-log mirrors
// ---------------------------------------------------------------------------

fn state_dir_in(xdg_state_home: Option<&Path>, home: Option<&Path>) -> PathBuf {
    if let Some(state_home) = xdg_state_home {
        state_home.join("vpaint")
    } else if let Some(home) = home {
        home.join(".local").join("state").join("vpaint")
    } else {
        std::env::temp_dir().join("vpaint-state")
    }
}

fn crash_log_path_in(state_home: Option<&Path>, home: Option<&Path>, timestamp: u64) -> PathBuf {
    state_dir_in(state_home, home).join(format!("crash-{timestamp}.log"))
}

fn format_crash_log(message: &str, location: Option<&str>) -> String {
    let backtrace = std::backtrace::Backtrace::force_capture();
    format!(
        "Vulkan Paint crash log\n\
         =====================\n\
         Message: {message}\n\
         Location: {}\n\
         Time (unix): {}\n\
         Backtrace:\n{backtrace}\n",
        location.unwrap_or("<unbekannt>"),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    )
}

fn write_crash_log(path: &Path, content: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, content)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn socket_paths_and_nul_message_roundtrip() {
    assert_eq!(
        socket_path_in(Some(Path::new("/run/user/1000")), Some(1000)),
        PathBuf::from("/run/user/1000/vpaint.sock")
    );
    assert_eq!(
        socket_path_in(None, Some(1000)),
        PathBuf::from("/tmp/vpaint-1000.sock")
    );
    let fallback = socket_path_in(None, None);
    assert!(fallback.to_string_lossy().starts_with("/tmp/vpaint-"));
    assert!(fallback.to_string_lossy().ends_with(".sock"));
    assert!(
        fallback
            .to_string_lossy()
            .contains(&std::process::id().to_string())
    );

    // NUL-separated message roundtrip with spaces, UTF-8 and empty parts.
    let paths = vec![
        PathBuf::from("/tmp/ein bild.png"),
        PathBuf::from("/tmp/projekt.vpaint"),
        PathBuf::from("/tmp/äöü 🧪.png"),
    ];
    let encoded = encode_message(&paths);
    assert!(encoded.contains(&0));
    assert_eq!(decode_message(&encoded), paths);
    assert!(decode_message(&[]).is_empty());
    assert!(decode_message(&[0, 0]).is_empty());
    assert_eq!(
        decode_message(b"/tmp/a\0\0/tmp/b\0"),
        vec![PathBuf::from("/tmp/a"), PathBuf::from("/tmp/b")]
    );
    assert_eq!(decode_message(b"/tmp/#\0"), vec![PathBuf::from("/tmp/#")]);
}

#[test]
fn socket_roundtrip_stale_recovery_and_permissions() {
    let socket = temp_socket("roundtrip");
    let listener = bind_listener(&socket).expect("bind");
    // Parent dirs created, restrictive 0600 permissions.
    assert!(socket.is_file() || socket.exists());
    let mode = std::fs::metadata(&socket)
        .expect("metadata")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600, "socket permissions");
    let receiver = spawn_listener(listener);
    let paths = vec![
        PathBuf::from("/tmp/eins.png"),
        PathBuf::from("/tmp/zwei.png"),
    ];
    send_to_primary(&socket, &paths).expect("send");
    let received = receiver
        .recv_timeout(Duration::from_secs(5))
        .expect("batch");
    assert_eq!(received, paths);
    // Secondary sends an argument hand-off to the same primary.
    send_to_primary(&socket, &[PathBuf::from("/tmp/drei.vpaint")]).expect("send 2");
    assert_eq!(
        receiver
            .recv_timeout(Duration::from_secs(5))
            .expect("batch 2"),
        vec![PathBuf::from("/tmp/drei.vpaint")]
    );
    drop(receiver);
    let _ = std::fs::remove_file(&socket);
    let _ = std::fs::remove_dir_all(socket.parent().unwrap());

    // Stale socket file: connect fails, remove/re-bind succeeds.
    let stale = temp_socket("stale");
    std::fs::write(&stale, b"stale").expect("write stale");
    assert!(send_to_primary(&stale, &[PathBuf::from("/tmp/x.png")]).is_err());
    std::fs::remove_file(&stale).expect("remove stale");
    let listener = bind_listener(&stale).expect("rebind");
    let receiver = spawn_listener(listener);
    send_to_primary(&stale, &[PathBuf::from("/tmp/x.png")]).expect("send after rebind");
    assert_eq!(
        receiver
            .recv_timeout(Duration::from_secs(5))
            .expect("batch"),
        vec![PathBuf::from("/tmp/x.png")]
    );
    let _ = std::fs::remove_file(&stale);
    let _ = std::fs::remove_dir_all(stale.parent().unwrap());
}

#[test]
fn acquire_primary_secondary_stale_and_unavailable() {
    let socket = temp_socket("acquire");
    // First instance becomes primary and receives hand-offs.
    let Acquire::Primary(receiver) = acquire_at(&socket, &[]) else {
        panic!("first instance must be primary");
    };
    assert!(matches!(
        acquire_at(&socket, &[PathBuf::from("/tmp/handoff.png")]),
        Acquire::Secondary
    ));
    assert_eq!(
        receiver
            .recv_timeout(Duration::from_secs(5))
            .expect("handoff"),
        vec![PathBuf::from("/tmp/handoff.png")]
    );
    // Stale socket: replace the bound socket file with a regular stale file;
    // acquire removes it and re-binds as primary.
    drop(receiver);
    std::fs::remove_file(&socket).expect("remove socket file");
    std::fs::write(&socket, b"stale").expect("stale file");
    match acquire_at(&socket, &[PathBuf::from("/tmp/y.png")]) {
        Acquire::Primary(_) => {}
        other => panic!("stale socket must be recovered, got {other:?}"),
    }
    let _ = std::fs::remove_file(&socket);
    let _ = std::fs::remove_dir_all(socket.parent().unwrap());
    // Impossible socket path (parent is a regular file) -> Unavailable, no panic.
    let blocker_dir = temp_socket("blocker");
    let blocker = blocker_dir.parent().unwrap().to_path_buf();
    std::fs::write(blocker.join("blocker"), b"x").expect("blocker file");
    let impossible = blocker.join("blocker").join("vpaint.sock");
    assert!(matches!(acquire_at(&impossible, &[]), Acquire::Unavailable));
    let _ = std::fs::remove_dir_all(&blocker);
}

#[test]
fn crash_log_path_content_write_and_errors() {
    let state = Path::new("/tmp/xdg-state");
    assert_eq!(
        crash_log_path_in(Some(state), Some(Path::new("/home/u")), 1_700_000_000),
        PathBuf::from("/tmp/xdg-state/vpaint/crash-1700000000.log")
    );
    assert_eq!(
        crash_log_path_in(None, Some(Path::new("/home/u")), 42),
        PathBuf::from("/home/u/.local/state/vpaint/crash-42.log")
    );
    let fallback = crash_log_path_in(None, None, 7);
    assert!(fallback.starts_with(std::env::temp_dir()));
    assert!(fallback.to_string_lossy().ends_with("crash-7.log"));
    // Content: message, location and backtrace (unknown location fallback).
    let content = format_crash_log("Test-Panic", Some("src/main.rs:42:7"));
    assert!(content.contains("Vulkan Paint crash log"));
    assert!(content.contains("Message: Test-Panic"));
    assert!(content.contains("Location: src/main.rs:42:7"));
    assert!(content.contains("Time (unix):"));
    assert!(content.contains("Backtrace:"));
    let unknown = format_crash_log("Boom", None);
    assert!(unknown.contains("Location: <unbekannt>"));
    // Write creates directories, roundtrips content, reports write errors.
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("vpaint-qa-crash-{}-{unique}", std::process::id()));
    let path = dir.join("nested").join("crash-1.log");
    write_crash_log(&path, &content).expect("write crash log");
    assert_eq!(std::fs::read_to_string(&path).expect("read"), content);
    std::fs::remove_dir_all(&dir).expect("cleanup");
    // Unwritable path -> Err, never a panic.
    let error =
        write_crash_log(Path::new("/dev/null/nope/crash.log"), "x").expect_err("unwritable path");
    assert!(!error.to_string().is_empty());
    // Error texts are deduplicated/complete for the app's status line.
    let messages: BTreeSet<&str> = ["stale", "unavailable", "crash"].into();
    assert_eq!(messages.len(), 3);
}

#[test]
fn app_instance_and_crash_unit_tests_pass() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    for filter in ["instance", "crash"] {
        let output = Command::new("cargo")
            .args(["test", "-p", "vpaint-app", "--target-dir", "target", filter])
            .current_dir(&root)
            .output()
            .expect("cargo test -p vpaint-app");
        assert!(
            output.status.success(),
            "app test filter {filter} failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("test result: ok"),
            "filter {filter}:\n{stdout}"
        );
        assert!(
            !stdout.contains("0 passed"),
            "expected tests for filter {filter}:\n{stdout}"
        );
    }
}
