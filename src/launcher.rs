//! Pre-launch integration for Lutris and Steam.
//!
//! The running app listens on a per-user Unix socket. A launcher runs
//! `<AppImage> --prepare-launch`, which asks the app to apply the accepted
//! rules and waits for a short reply. The client always exits with code 0 and
//! returns immediately when no instance is running, so a game never fails to
//! start because of Optimizer.
use crate::watcher::Watcher;
use serde::Serialize;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

const SOCKET: &str = "dynamic-vram-optimizer.sock";
const MAX_LABEL: usize = 128;
const MAX_CLIENTS: usize = 4;
/// Longer than the watcher's own limit for an external preparation.
const CLIENT_WAIT: Duration = Duration::from_secs(160);

fn uid() -> u32 {
    // SAFETY: getuid has no preconditions and cannot fail.
    unsafe { libc::getuid() }
}

pub fn socket_path() -> Option<PathBuf> {
    let owned = |dir: &PathBuf| {
        dir.is_absolute() && std::fs::metadata(dir).is_ok_and(|m| m.is_dir() && m.uid() == uid())
    };
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(owned)
        .or_else(|| Some(PathBuf::from(format!("/run/user/{}", uid()))).filter(owned))
        .map(|dir| dir.join(SOCKET))
}

/// A single line of printable text, at most MAX_LABEL bytes.
pub fn clean_label(raw: &str) -> String {
    let joined = raw
        .split(|c: char| c.is_control() || c.is_whitespace())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let mut end = joined.len().min(MAX_LABEL);
    while !joined.is_char_boundary(end) {
        end -= 1;
    }
    joined[..end].trim_end().to_owned()
}

fn label_from(args: &[OsString]) -> String {
    let given = args
        .iter()
        .position(|a| a == "--label")
        .and_then(|i| args.get(i + 1))
        .map(|v| v.to_string_lossy().into_owned());
    let lutris = std::env::var("GAME_NAME").ok();
    let steam = std::env::var("SteamAppId")
        .ok()
        .filter(|id| !id.is_empty() && id != "0")
        .map(|id| format!("Steam {id}"));
    [given, lutris, steam]
        .into_iter()
        .flatten()
        .map(|l| clean_label(&l))
        .find(|l| !l.is_empty())
        .unwrap_or_else(|| "Launcher".into())
}

/// `--prepare-launch [--label NAME]`. Always returns exit code 0.
pub fn client(args: &[OsString]) -> i32 {
    let label = label_from(args);
    let say = |text: &str| eprintln!("Dynamic VRAM Optimizer · {label} · {text}");
    let Some(path) = socket_path() else {
        say("no runtime directory, starting without preparation");
        return 0;
    };
    let mut stream = match UnixStream::connect(&path) {
        Ok(stream) => stream,
        Err(_) => {
            say("not running, starting without preparation");
            return 0;
        }
    };
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_read_timeout(Some(CLIENT_WAIT));
    if stream
        .write_all(format!("prepare\t{label}\n").as_bytes())
        .is_err()
    {
        say("could not send the request");
        return 0;
    }
    let mut reply = String::new();
    let status = match BufReader::new(stream.take(64)).read_line(&mut reply) {
        Ok(_) if !reply.trim().is_empty() => reply.trim().to_owned(),
        _ => "no reply".into(),
    };
    say(&status);
    0
}

fn peer_uid(stream: &UnixStream) -> Option<u32> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: u32::MAX,
        gid: u32::MAX,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: cred and len point to valid, correctly sized memory for SO_PEERCRED.
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut len,
        )
    };
    (rc == 0 && len as usize == std::mem::size_of::<libc::ucred>()).then_some(cred.uid)
}

fn handle(mut stream: UnixStream, watcher: &Watcher) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let mut line = String::new();
    let Ok(reader) = stream.try_clone() else {
        return;
    };
    if BufReader::new(reader.take(512))
        .read_line(&mut line)
        .is_err()
    {
        return;
    }
    let status = match line.trim_end_matches(['\n', '\r']).split_once('\t') {
        Some(("prepare", label)) => {
            let label = clean_label(label);
            watcher.prepare_external(if label.is_empty() {
                "Launcher".into()
            } else {
                label
            })
        }
        _ => "error".into(),
    };
    let _ = stream.write_all(format!("{status}\n").as_bytes());
}

/// Starts the socket listener. Returns the path to remove at exit.
pub fn serve(watcher: Arc<Watcher>) -> Option<PathBuf> {
    let path = socket_path()?;
    if let Ok(meta) = std::fs::symlink_metadata(&path) {
        if !meta.file_type().is_socket() || meta.uid() != uid() {
            eprintln!(
                "launcher socket path is taken by another file: {}",
                path.display()
            );
            return None;
        }
        if UnixStream::connect(&path).is_ok() {
            return None; // Another instance already serves this user.
        }
        let _ = std::fs::remove_file(&path);
    }
    let listener = UnixListener::bind(&path).ok()?;
    if std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).is_err() {
        let _ = std::fs::remove_file(&path);
        return None;
    }
    let me = uid();
    let active = Arc::new(AtomicUsize::new(0));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            if peer_uid(&stream) != Some(me) {
                continue;
            }
            if active.fetch_add(1, Ordering::SeqCst) >= MAX_CLIENTS {
                active.fetch_sub(1, Ordering::SeqCst);
                let mut stream = stream;
                let _ = stream.write_all(b"busy\n");
                continue;
            }
            let watcher = watcher.clone();
            let active = active.clone();
            std::thread::spawn(move || {
                handle(stream, &watcher);
                active.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });
    Some(path)
}

pub fn remove(path: &PathBuf) {
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_socket()) {
        let _ = std::fs::remove_file(path);
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Integration {
    pub(crate) executable: Option<String>,
    pub(crate) appimage: bool,
    pub(crate) socket: Option<String>,
    pub(crate) listening: bool,
    pub(crate) lutris: Option<String>,
    pub(crate) steam: Option<String>,
}

/// POSIX shell single quoting, also accepted by Python's shlex (Lutris).
fn sh_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Double quotes for use inside a single-quoted `sh -c` script.
fn dq(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        if matches!(c, '"' | '\\' | '$' | '`') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

pub fn integration(listening: bool) -> Integration {
    let appimage = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_file());
    let executable = appimage
        .clone()
        .or_else(|| std::env::current_exe().ok())
        .and_then(|p| p.to_str().map(str::to_owned))
        .filter(|p| !p.chars().any(char::is_control));
    Integration {
        appimage: appimage.is_some(),
        lutris: executable
            .as_deref()
            .map(|exe| format!("{} --prepare-launch", sh_quote(exe))),
        steam: executable.as_deref().map(|exe| {
            let script = format!("{} --prepare-launch; exec \"$@\"", dq(exe));
            format!("sh -c {} sh %command%", sh_quote(&script))
        }),
        socket: socket_path().map(|p| p.display().to_string()),
        listening,
        executable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_single_bounded_lines() {
        assert_eq!(clean_label("  Forza\tHorizon\n6 "), "Forza Horizon 6");
        assert_eq!(clean_label("\u{7}\n"), "");
        let long = clean_label(&"ż".repeat(200));
        assert!(long.len() <= MAX_LABEL && !long.is_empty());
    }

    #[test]
    fn commands_survive_spaces_and_quotes() {
        assert_eq!(sh_quote("/a b/it's"), r"'/a b/it'\''s'");
        assert_eq!(dq("/a \"b\"/$x"), r#""/a \"b\"/\$x""#);
    }
}
