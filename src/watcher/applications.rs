//! A user app is an explicit path rule, never an inferred executable name.
//! A session lasts until the last VIP leaves. No retries, escalation or restart.
use super::{
    detection::{identity, Detected},
    protection,
    sessions::Outcome,
    valid, Action, Effective, Event, Process,
};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::Path;
use std::time::{Duration, Instant};

pub(super) fn valid_path(path: &str) -> bool {
    valid(path, 4095)
        && path.starts_with('/')
        && !path.ends_with(" (deleted)")
        && !path.contains(['*', '?'])
        && path[1..].split('/').all(|s| !matches!(s, "" | "." | ".."))
}

pub(super) fn protected_path(path: &str) -> bool {
    let name = path
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    // Interpreters, shared launchers, the compositor, desktop/session helpers,
    // the optimizer and managed units are never standalone close targets.
    path.starts_with("/proc/")
        || path.starts_with("/dev/")
        || path.starts_with("/sys/")
        || [
            "kwin",
            "plasma",
            "kded",
            "kdeinit",
            "ksmserver",
            "kscreen",
            "kglobalaccel",
            "kactivitymanager",
            "kdeconnect",
            "kaccess",
            "knotifications",
            "gnome-",
            "gnome_",
            "gdm-",
            "xfce",
            "lxqt",
            "mate-",
            "systemd",
            "dbus",
            "xdg-",
            "polkit",
            "pipewire",
            "wireplumber",
            "pulseaudio",
            "webkit",
            "xwayland",
            "xorg",
            "nvidia-",
            "steam",
            "lutris",
            "wine",
            "wineserver",
            "proton",
            "pressure-vessel",
            "umu-",
            "python",
            "sunshine",
            "dynamic-vram-optimizer",
            "electron",
            "sway",
            "hyprland",
            "cosmic-",
            "sddm",
            "networkmanager",
            "nm-applet",
            "wpa_supplicant",
            "iwd",
            "bluetoothd",
            "tailscaled",
        ]
        .iter()
        .any(|prefix| name.starts_with(prefix))
        || matches!(
            name.as_str(),
            "init"
                | "x"
                | "wayfire"
                | "weston"
                | "mutter"
                | "cinnamon"
                | "niri"
                | "i3"
                | "bash"
                | "dash"
                | "fish"
                | "zsh"
                | "sh"
                | "env"
                | "busybox"
                | "ksh"
                | "java"
                | "node"
                | "ruby"
                | "perl"
                | "flatpak"
                | "bwrap"
                | "reaper"
                | "gamescope"
                | "kstart"
                | "startplasma-wayland"
                | "startplasma-x11"
                | "klauncher"
                | "baloo_file"
                | "ksecretd"
                | "kconf_update"
                | "ssh-agent"
                | "gpg-agent"
                | "at-spi-bus-launcher"
                | "xsettingsd"
                | "xwaylandvideobridge"
                | "xembedsniproxy"
        )
}

fn request_close(pid: u32, start: u64, path: &str) -> io::Result<OwnedFd> {
    let denied = || io::Error::from(io::ErrorKind::PermissionDenied);
    if pid <= 1 || pid == std::process::id() || !valid_path(path) || protected_path(path) {
        return Err(denied());
    }
    // SAFETY: Linux pidfd_open takes the numeric PID and zero flags. Fail
    // closed if the kernel lacks pidfds. There is no kill(pid) fallback.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0u32) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a successful pidfd_open gives us ownership.
    let fd = unsafe { OwnedFd::from_raw_fd(fd as i32) };
    let dir = Path::new("/proc").join(pid.to_string());
    let exe = dir.join("exe");
    // Reject privilege transitions and inherited launcher sessions even if
    // their wrapper already exited before the first scan.
    let status = fs::read_to_string(dir.join("status"))?;
    // SAFETY: geteuid has no arguments or preconditions.
    let uid = unsafe { libc::geteuid() };
    let ids = status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))
        .ok_or_else(denied)?;
    if uid == 0
        || !ids
            .split_whitespace()
            .map(|s| s.parse::<u32>().ok())
            .eq([Some(uid); 4])
    {
        return Err(denied());
    }
    let environment = super::read_proc(&dir.join("environ"), 131_072).ok_or_else(denied)?;
    if environment.len() == 131_072
        || super::lutris::uuid(&environment).is_some()
        || environment
            .split(|&v| v == 0)
            .any(|line| line.starts_with(b"STEAM_COMPAT_APP_ID="))
    {
        return Err(denied());
    }
    if identity(&dir).map(|(_, time)| time) != Some(start)
        || fs::read_link(&exe)?.to_str() != Some(path)
        || fs::canonicalize(path)?.to_str() != Some(path)
        || fs::canonicalize(std::env::current_exe()?)? == Path::new(path)
    {
        return Err(denied());
    }
    // SAFETY: the live descriptor still refers to this specific process.
    // Passing a null siginfo and zero flags requests a normal SIGTERM.
    let result = unsafe {
        libc::syscall(
            libc::SYS_pidfd_send_signal,
            fd.as_raw_fd(),
            libc::SIGTERM,
            std::ptr::null::<libc::siginfo_t>(),
            0u32,
        )
    };
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(fd)
}

fn exited(fd: &OwnedFd) -> bool {
    let mut p = libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one writable entry, a live pidfd and a nonblocking poll.
    unsafe { libc::poll(&mut p, 1, 0) == 1 && p.revents & libc::POLLIN != 0 }
}

/// A close request that has not exited after this delay no longer blocks a
/// prepared launch. The process keeps its own shutdown time.
const EXIT_WAIT: Duration = Duration::from_secs(10);

enum Attempt {
    Done,
    Requested {
        fd: OwnedFd,
        row: Process,
        mib: u64,
        since: Instant,
        late: bool,
    },
    Stopped(Process),
}

#[derive(Default)]
pub(super) struct Session {
    attempts: HashMap<String, Attempt>,
}

impl Session {
    /// True while a close request is younger than EXIT_WAIT and not finished.
    pub fn busy(&self) -> bool {
        self.attempts
            .values()
            .any(|a| matches!(a, Attempt::Requested { late: false, .. }))
    }

    pub fn tick(
        &mut self,
        effective: &Effective,
        playing: bool,
        found: &Detected,
        previous: &[Process],
        events: &mut Vec<Event>,
        outcomes: &mut Vec<Outcome>,
    ) -> Vec<Process> {
        let mut stopped = Vec::new();
        self.apply(
            effective,
            playing,
            found,
            previous,
            &mut stopped,
            events,
            outcomes,
            request_close,
        );
        stopped
    }

    #[allow(clippy::too_many_arguments)]
    fn apply(
        &mut self,
        effective: &Effective,
        playing: bool,
        found: &Detected,
        previous: &[Process],
        rows: &mut Vec<Process>,
        events: &mut Vec<Event>,
        outcomes: &mut Vec<Outcome>,
        close: impl Fn(u32, u64, &str) -> io::Result<OwnedFd>,
    ) {
        if !playing {
            self.attempts.clear();
            return;
        }
        for rule in effective.app_rules {
            if rule.action == Action::Keep {
                continue;
            }
            let path = &rule.executable_path;
            let name = &rule.name;
            let targets: Vec<_> = found
                .table
                .entries
                .iter()
                .filter(|(_, entry)| entry.path.as_ref() == Some(path))
                .collect();
            if let Some(attempt) = self.attempts.get_mut(path) {
                if let Attempt::Requested {
                    fd,
                    row,
                    mib,
                    since,
                    late,
                } = attempt
                {
                    if exited(fd) {
                        events.push(Event::new(
                            "success",
                            format!("{name} · Proces zakończony."),
                            format!("{name} · Process exited."),
                        ));
                        let mut outcome =
                            Outcome::app(name, path, "close", "exited").latency(since.elapsed());
                        outcome.mib = Some(*mib);
                        outcomes.push(outcome);
                        *attempt = Attempt::Stopped(row.clone());
                    } else if !*late && since.elapsed() >= EXIT_WAIT {
                        *late = true;
                        events.push(Event::new(
                            "warning",
                            format!("{name} · Proces nie zakończył się w ciągu 10 s. Może zapisywać dane albo zignorować prośbę."),
                            format!("{name} · The process did not exit within 10 s. It may be saving data or ignoring the request."),
                        ));
                        outcomes.push(
                            Outcome::app(name, path, "close", "noExit").latency(since.elapsed()),
                        );
                    }
                }
                if let Attempt::Stopped(row) = attempt {
                    if targets.is_empty() {
                        rows.push(row.clone());
                    } else {
                        // The user reopened the app. Retire the old row and
                        // never close the new instance within this session.
                        *attempt = Attempt::Done;
                    }
                }
                continue;
            }
            if targets.is_empty() {
                continue;
            }
            self.attempts.insert(path.clone(), Attempt::Done);
            let base = super::basename(path);
            let shielded = if effective.excepted(base) || effective.excepted(name) {
                Some("exception")
            } else if effective.spec.streaming && protection::streaming(base) {
                Some("streaming")
            } else {
                None
            };
            if let Some(reason) = shielded {
                events.push(Event::new(
                    "info",
                    format!("{name} · Pominięto: proces jest na liście chronionych."),
                    format!("{name} · Skipped: the process is on the protected list."),
                ));
                outcomes.push(
                    Outcome::app(name, path, action_name(rule.action), "protected").reason(reason),
                );
                continue;
            }
            if rule.action == Action::Notify {
                events.push(Event::new(
                    "notice",
                    format!("{name} działa podczas sesji VIP."),
                    format!("{name} is running during a VIP session."),
                ));
                outcomes.push(Outcome::app(name, path, "notify", "notified"));
                continue;
            }
            // Avoid signaling each renderer or guessing between independent
            // instances. One unambiguous top-level process per exact path.
            let mut roots = targets
                .iter()
                .filter(|(_, entry)| !targets.iter().any(|(&pid, _)| pid == entry.parent));
            let Some(&(&pid, entry)) = roots.next() else {
                continue;
            };
            let ambiguous = roots.next().is_some();
            if ambiguous || targets.iter().any(|(&pid, _)| !found.may_close(pid)) {
                events.push(Event::new(
                    "warning",
                    format!("{name} · Proces chroniony lub wiele instancji. Pominięto zamknięcie."),
                    format!("{name} · Protected process or multiple instances. Skipped closing."),
                ));
                outcomes.push(
                    Outcome::app(name, path, "close", "skipped").reason(if ambiguous {
                        "ambiguous"
                    } else {
                        "vipTree"
                    }),
                );
                continue;
            }
            let mib: u64 = previous
                .iter()
                .filter(|p| targets.iter().any(|(&t, _)| t == p.pid))
                .map(|p| p.used_mib)
                .sum();
            match close(pid, entry.started, path) {
                Ok(fd) => {
                    let row = Process::stopped(
                        previous
                            .iter()
                            .find(|p| p.pid == pid && p.executable_path.as_ref() == Some(path)),
                        pid,
                        name,
                        Some(path.clone()),
                    );
                    self.attempts.insert(
                        path.clone(),
                        Attempt::Requested {
                            fd,
                            row,
                            mib,
                            since: Instant::now(),
                            late: false,
                        },
                    );
                    events.push(Event::new(
                        "info",
                        format!("{name} · Wysłano prośbę o zamknięcie."),
                        format!("{name} · Requested exit."),
                    ));
                    let mut outcome = Outcome::app(name, path, "close", "requested");
                    outcome.mib = Some(mib);
                    outcomes.push(outcome);
                }
                Err(error) => {
                    let denied = error.kind() == io::ErrorKind::PermissionDenied;
                    events.push(Event::new(
                        "warning",
                        format!("{name} · Nie udało się wysłać prośby o zamknięcie."),
                        format!("{name} · Could not request exit."),
                    ));
                    outcomes.push(Outcome::app(
                        name,
                        path,
                        "close",
                        if denied { "denied" } else { "failed" },
                    ));
                }
            }
        }
    }
}

fn action_name(action: Action) -> &'static str {
    match action {
        Action::Keep => "keep",
        Action::Notify => "notify",
        Action::Close => "close",
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        detection::{Entry, Vip},
        AppRule, Settings,
    };
    use super::*;
    use std::{cell::Cell, io::Write, os::unix::net::UnixStream};

    #[test]
    fn rejects_shared_runtimes_core_components_and_fuzzy_paths() {
        for p in [
            "/usr/bin/python3.14",
            "/usr/bin/kwin_wayland",
            "/usr/bin/steam",
            "/usr/bin/plasmazonesd",
            "/usr/bin/sunshine",
            "/usr/bin/lutris-wrapper",
            "/usr/bin/dynamic-vram-optimizer",
            "/usr/bin/NetworkManager",
            "/usr/bin/pipewire-pulse",
        ] {
            assert!(protected_path(p), "{p}");
        }
        for p in [
            "app",
            "/opt/../app",
            "/path/",
            "/usr/bin/*",
            "/opt/game (deleted)",
        ] {
            assert!(!valid_path(p), "{p}");
        }
    }

    fn vip() -> Vip {
        Vip {
            source: "process",
            id: "a".into(),
            name: "Editor".into(),
            pids: vec![10],
            triggers: true,
            reason: "profile",
            phase: None,
            gpu_mib: None,
        }
    }

    #[test]
    fn only_one_close_request_for_a_session_and_only_exited_apps_are_stopped() {
        let path = "/opt/Tools/Background App";
        let mut settings = Settings {
            preset: "autoGaming".into(),
            ..Settings::default()
        };
        settings.rules_mut().app_rules = vec![AppRule {
            id: "target".into(),
            name: "Background".into(),
            executable_path: path.into(),
            action: Action::Close,
        }];
        let effective = settings.effective();
        let mut found = Detected::default();
        found.table.insert(
            98,
            Entry {
                path: Some(path.into()),
                started: 12,
                ..Entry::default()
            },
        );
        found.table.insert(
            99,
            Entry {
                path: Some("/other/Background App".into()),
                ..Entry::default()
            },
        );
        found.vips = vec![vip(), vip()];
        let mut session = Session::default();
        let calls = Cell::new(0);
        // Use a socket pair as a controllable stand-in for an exit-ready pidfd.
        let (reader, mut writer) = UnixStream::pair().unwrap();
        let close = |pid, start, target: &str| {
            assert_eq!((pid, start, target), (98, 12, path));
            calls.set(calls.get() + 1);
            Ok(reader.try_clone().unwrap().into())
        };
        let mut events = Vec::new();
        let mut rows = Vec::new();
        let mut out = Vec::new();
        let previous = [Process {
            pid: 98,
            name: "Background".into(),
            used_mib: 700,
            kind: "graphics".into(),
            status: "readonly",
            executable_path: Some(path.into()),
            may_close: true,
            unit: None,
        }];
        found.protected.insert(98);
        session.apply(
            &effective,
            true,
            &found,
            &previous,
            &mut rows,
            &mut events,
            &mut out,
            close,
        );
        assert_eq!(calls.get(), 0);
        assert_eq!(out.last().unwrap().result, "skipped");
        session.apply(
            &effective,
            false,
            &found,
            &previous,
            &mut rows,
            &mut events,
            &mut out,
            close,
        );
        found.protected.clear();
        session.apply(
            &effective,
            true,
            &found,
            &previous,
            &mut rows,
            &mut events,
            &mut out,
            close,
        );
        assert!(session.busy());
        found.vips.pop();
        session.apply(
            &effective,
            true,
            &found,
            &previous,
            &mut rows,
            &mut events,
            &mut out,
            close,
        );
        assert_eq!(calls.get(), 1);
        assert_eq!(out.last().unwrap().result, "requested");
        assert_eq!(out.last().unwrap().mib, Some(700));
        found.table.entries.remove(&98);
        session.apply(
            &effective,
            true,
            &found,
            &[],
            &mut rows,
            &mut events,
            &mut out,
            close,
        );
        assert!(rows.is_empty());
        writer.write_all(b"exit").unwrap();
        for _ in 0..2 {
            rows.clear();
            session.apply(
                &effective,
                true,
                &found,
                &[],
                &mut rows,
                &mut events,
                &mut out,
                close,
            );
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].status, "stopped");
            assert_eq!(rows[0].used_mib, 0);
        }
        assert!(!session.busy());
        assert!(out
            .iter()
            .any(|o| o.result == "exited" && o.mib == Some(700)));
        rows.clear();
        session.apply(
            &effective,
            false,
            &found,
            &[],
            &mut rows,
            &mut events,
            &mut out,
            close,
        );
        assert!(rows.is_empty());
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn exceptions_and_streaming_protection_beat_rules() {
        let path = "/opt/obs/obs";
        let mut settings = Settings {
            preset: "autoStreaming".into(),
            ..Settings::default()
        };
        let obs = vec![AppRule {
            id: "o".into(),
            name: "OBS".into(),
            executable_path: path.into(),
            action: Action::Close,
        }];
        settings.rules_mut().app_rules = obs.clone();
        let mut found = Detected::default();
        found.table.insert(
            50,
            Entry {
                path: Some(path.into()),
                ..Entry::default()
            },
        );
        found.vips = vec![vip()];
        let never = |_: u32, _: u64, _: &str| -> io::Result<OwnedFd> { panic!("must not close") };
        let mut out = Vec::new();
        Session::default().apply(
            &settings.effective(),
            true,
            &found,
            &[],
            &mut vec![],
            &mut vec![],
            &mut out,
            never,
        );
        assert_eq!(
            (out[0].result, out[0].reason),
            ("protected", Some("streaming"))
        );
        settings.preset = "autoGaming".into();
        settings.rules_mut().app_rules = obs;
        settings.exceptions = vec!["obs".into()];
        out.clear();
        Session::default().apply(
            &settings.effective(),
            true,
            &found,
            &[],
            &mut vec![],
            &mut vec![],
            &mut out,
            never,
        );
        assert_eq!(
            (out[0].result, out[0].reason),
            ("protected", Some("exception"))
        );
    }
}
