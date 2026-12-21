//! Single instance: a Unix socket in the runtime directory accepts NUL-separated
//! path arguments from further instances; the first instance opens them in tabs.
//!
//! Socket: `$XDG_RUNTIME_DIR/vpaint.sock`, or without `XDG_RUNTIME_DIR`
//! `/tmp/vpaint-<uid>.sock`. A stale socket (nobody accepts connections) is
//! removed and bound again. Errors are never fatal: without a socket the
//! app simply continues normally.

use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

const MAX_INSTANCE_MESSAGE_BYTES: u64 = 1024 * 1024;

/// Result of the single-instance attempt.
pub(crate) enum InstanceAcquire {
    /// First instance: listener with a receiver for path batches.
    Primary(InstanceListener),
    /// Second instance: arguments were sent to the first.
    Secondary,
    /// No socket possible: continue as a single instance without forwarding.
    Unavailable,
}

/// Listener thread plus the receiver of forwarded paths.
pub(crate) struct InstanceListener {
    receiver: mpsc::Receiver<Vec<PathBuf>>,
    socket_path: PathBuf,
}

impl InstanceListener {
    pub(crate) fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    /// Splits the listener into the receiver and the socket path.
    pub(crate) fn into_parts(self) -> (mpsc::Receiver<Vec<PathBuf>>, PathBuf) {
        (self.receiver, self.socket_path)
    }
}

/// Current UID from `/proc/self/status` (Linux; None if unreadable).
pub(crate) fn current_uid() -> Option<u32> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status.lines().find_map(|line| {
        let rest = line.strip_prefix("Uid:")?;
        rest.split_whitespace().next()?.parse::<u32>().ok()
    })
}

/// Socket path; `runtime`/`uid` are passed explicitly for tests.
pub(crate) fn socket_path_in(runtime: Option<&Path>, uid: Option<u32>) -> PathBuf {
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

/// Default socket path of the running instance.
pub(crate) fn socket_path() -> PathBuf {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    socket_path_in(runtime.as_deref(), current_uid())
}

/// NUL-separated message built from paths.
pub(crate) fn encode_message(paths: &[PathBuf]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for path in paths {
        bytes.extend_from_slice(path.to_string_lossy().as_bytes());
        bytes.push(0);
    }
    bytes
}

/// NUL-separated message to paths (empty entries are dropped).
pub(crate) fn decode_message(bytes: &[u8]) -> Vec<PathBuf> {
    bytes
        .split(|byte| *byte == 0)
        .filter(|part| !part.is_empty())
        .map(|part| PathBuf::from(String::from_utf8_lossy(part).into_owned()))
        .collect()
}

/// Sends paths to an already running instance.
pub(crate) fn send_to_primary(socket: &Path, paths: &[PathBuf]) -> std::io::Result<()> {
    let mut stream = UnixStream::connect(socket)?;
    stream.write_all(&encode_message(paths))?;
    stream.flush()
}

/// Binds the socket with restrictive permissions (0600).
pub(crate) fn bind_listener(socket: &Path) -> std::io::Result<UnixListener> {
    if let Some(parent) = socket.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    let listener = UnixListener::bind(socket)?;
    if let Err(error) = std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600)) {
        drop(listener);
        let _ = std::fs::remove_file(socket);
        return Err(error);
    }
    Ok(listener)
}

/// Starts the listener thread for a bound socket.
pub(crate) fn spawn_listener(listener: UnixListener, socket: PathBuf) -> InstanceListener {
    let (sender, receiver) = mpsc::channel();
    std::thread::Builder::new()
        .name("vpaint-instance-listener".to_owned())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else {
                    continue;
                };
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                let mut bytes = Vec::new();
                if stream
                    .take(MAX_INSTANCE_MESSAGE_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .is_err()
                    || bytes.len() > MAX_INSTANCE_MESSAGE_BYTES as usize
                {
                    continue;
                }
                let paths = decode_message(&bytes);
                if !paths.is_empty() && sender.send(paths).is_err() {
                    break;
                }
            }
        })
        .ok();
    InstanceListener {
        receiver,
        socket_path: socket,
    }
}

/// Tries single-instance; sends `paths` when another instance is running.
pub(crate) fn acquire(paths: &[PathBuf]) -> InstanceAcquire {
    let socket = socket_path();
    match bind_listener(&socket) {
        Ok(listener) => InstanceAcquire::Primary(spawn_listener(listener, socket)),
        Err(err) if err.kind() == std::io::ErrorKind::AddrInUse => {
            if send_to_primary(&socket, paths).is_ok() {
                return InstanceAcquire::Secondary;
            }
            // Stale socket: remove it and bind again.
            let _ = std::fs::remove_file(&socket);
            match bind_listener(&socket) {
                Ok(listener) => InstanceAcquire::Primary(spawn_listener(listener, socket)),
                Err(err) => {
                    log::warn!("Single instance disabled ({}): {err}", socket.display());
                    InstanceAcquire::Unavailable
                }
            }
        }
        Err(err) => {
            log::warn!("Single instance disabled ({}): {err}", socket.display());
            InstanceAcquire::Unavailable
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn temp_socket(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("vpaint-instance-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir.join("vpaint.sock")
    }

    #[test]
    fn message_roundtrip_handles_spaces_and_empty_parts() {
        let paths = vec![
            PathBuf::from("/tmp/a picture.png"),
            PathBuf::from("/tmp/projekt.vpaint"),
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
    }

    #[test]
    fn socket_path_runtime_and_fallback() {
        assert_eq!(
            socket_path_in(Some(Path::new("/run/user/1000")), Some(1000)),
            PathBuf::from("/run/user/1000/vpaint.sock")
        );
        assert_eq!(
            socket_path_in(None, Some(1000)),
            PathBuf::from("/tmp/vpaint-1000.sock")
        );
        // Without a UID the path falls back to the process id (no panic).
        let path = socket_path_in(None, None);
        assert!(path.to_string_lossy().starts_with("/tmp/vpaint-"));
        assert!(path.to_string_lossy().ends_with(".sock"));
    }

    #[test]
    fn socket_roundtrip_delivers_paths() {
        let socket = temp_socket("roundtrip");
        let listener = bind_listener(&socket).expect("bind");
        let instance = spawn_listener(listener, socket.clone());
        let paths = vec![
            PathBuf::from("/tmp/one.png"),
            PathBuf::from("/tmp/two.png"),
        ];
        send_to_primary(&socket, &paths).expect("send");
        let received = instance
            .receiver
            .recv_timeout(Duration::from_secs(5))
            .expect("batch");
        assert_eq!(received, paths);
        assert_eq!(instance.socket_path(), socket.as_path());
        let _ = std::fs::remove_dir_all(socket.parent().unwrap_or(Path::new("/tmp")));
        let _ = std::fs::remove_file(&socket);
    }

    #[test]
    fn stale_socket_is_detected_removed_and_rebound() {
        let socket = temp_socket("stale");
        // Stale: the file exists, but nobody is listening.
        std::fs::write(&socket, b"stale").expect("write");
        assert!(send_to_primary(&socket, &[PathBuf::from("/tmp/x.png")]).is_err());
        let first = bind_listener(&socket);
        assert!(first.is_err(), "stale Socket blockiert bind");
        let _ = std::fs::remove_file(&socket);
        let listener = bind_listener(&socket).expect("rebind");
        drop(listener);
        let _ = std::fs::remove_dir_all(socket.parent().unwrap_or(Path::new("/tmp")));
    }

    #[test]
    fn missing_socket_and_uid_do_not_panic() {
        assert!(
            send_to_primary(
                Path::new("/tmp/vpaint-definitely-no-socket.sock"),
                &[PathBuf::from("/tmp/x.png")]
            )
            .is_err()
        );
        let _ = current_uid();
    }
}
