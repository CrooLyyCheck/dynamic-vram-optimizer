//! "Prepare VRAM and launch": apply accepted rules, wait until the targets
//! have actually exited and free memory stopped changing (bounded), then
//! start the chosen Lutris entry, Steam game or program. The started
//! session is adopted as VIP until it ends, whatever the preset switches say.
use super::{
    applications, detection::Detected, lutris, now_ms, sessions::Episodes, valid, Event, Gpu,
    Settings,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum LaunchTarget {
    Lutris {
        id: String,
    },
    Steam {
        #[serde(rename = "appId")]
        app_id: u32,
    },
    Program {
        path: String,
        #[serde(default)]
        args: Vec<String>,
    },
    External {
        label: String,
    },
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SteamApp {
    pub(crate) app_id: u32,
    pub(crate) name: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LutrisEntry {
    pub(crate) id: String,
    pub(crate) name: String,
}

#[derive(Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Targets {
    pub(crate) lutris: Vec<LutrisEntry>,
    pub(crate) steam: Vec<SteamApp>,
}

impl Targets {
    pub(super) fn new(tracker: &lutris::Tracker, library: &Library) -> Self {
        Self {
            lutris: tracker
                .catalog
                .iter()
                .map(|(name, id)| LutrisEntry {
                    id: id.clone(),
                    name: name.clone(),
                })
                .collect(),
            steam: library.apps.clone(),
        }
    }
}

/// Installed Steam games read from library manifests, without writing.
#[derive(Default)]
pub(super) struct Library {
    apps: Vec<SteamApp>,
    refresh: Option<Instant>,
}

fn quoted(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c != '"' {
            continue;
        }
        let mut value = String::new();
        while let Some(c) = chars.next() {
            match c {
                '\\' => {
                    if let Some(next) = chars.next() {
                        value.push(next);
                    }
                }
                '"' => break,
                _ => value.push(c),
            }
        }
        out.push(value);
    }
    out
}

fn value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let parts = quoted(line);
        (parts.len() == 2 && parts[0].eq_ignore_ascii_case(key)).then(|| parts[1].clone())
    })
}

pub(super) fn parse_manifest(text: &str) -> Option<SteamApp> {
    let app_id: u32 = value(text, "appid")?.parse().ok()?;
    let name = value(text, "name")?;
    let flags: u32 = value(text, "StateFlags")
        .and_then(|f| f.parse().ok())
        .unwrap_or(4);
    let tool = [
        "Proton",
        "Steam Linux Runtime",
        "Steamworks Common",
        "Steam Runtime",
    ]
    .iter()
    .any(|t| name.starts_with(t));
    (flags & 4 != 0 && !tool && valid(&name, 255) && app_id > 0)
        .then_some(SteamApp { app_id, name })
}

impl Library {
    pub fn refresh(&mut self) {
        if self.refresh.is_some_and(|at| Instant::now() < at) {
            return;
        }
        self.refresh = Some(Instant::now() + Duration::from_secs(60));
        let Some(home) = env::var_os("HOME").map(PathBuf::from) else {
            return;
        };
        let mut roots: Vec<PathBuf> = [
            ".local/share/Steam",
            ".steam/steam",
            ".var/app/com.valvesoftware.Steam/.local/share/Steam",
        ]
        .iter()
        .map(|p| home.join(p))
        .collect();
        let mut libraries = Vec::new();
        for root in roots.drain(..) {
            let Ok(root) = fs::canonicalize(root) else {
                continue;
            };
            let file = root.join("steamapps/libraryfolders.vdf");
            if let Ok(text) = fs::read_to_string(file) {
                for line in text.lines() {
                    let parts = quoted(line);
                    if parts.len() == 2 && parts[0] == "path" {
                        libraries.push(PathBuf::from(&parts[1]));
                    }
                }
            }
            libraries.push(root);
        }
        let mut seen = HashSet::new();
        let mut apps = Vec::new();
        for library in libraries {
            let Ok(library) = fs::canonicalize(library) else {
                continue;
            };
            if !seen.insert(library.clone()) {
                continue;
            }
            let Ok(entries) = fs::read_dir(library.join("steamapps")) else {
                continue;
            };
            for entry in entries.flatten().take(4000) {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
                    continue;
                }
                if let Some(app) = fs::read_to_string(entry.path())
                    .ok()
                    .as_deref()
                    .and_then(parse_manifest)
                {
                    if !apps.iter().any(|a: &SteamApp| a.app_id == app.app_id) {
                        apps.push(app);
                    }
                }
            }
        }
        apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        self.apps = apps;
    }

    fn get(&self, app_id: u32) -> Option<&SteamApp> {
        self.apps.iter().find(|a| a.app_id == app_id)
    }
}

/// Which sessions a prepared launch adopts as VIP.
struct Pending {
    keys: Vec<String>,
    any: bool,
    baseline: HashSet<String>,
}

#[derive(Default)]
pub(super) struct Adoption {
    keys: HashSet<String>,
    pending: Option<Pending>,
    root: Option<u32>,
    label: String,
}

impl Adoption {
    pub fn adopted(&self, key: &str) -> bool {
        self.keys.contains(key)
            || self.pending.as_ref().is_some_and(|p| {
                p.keys.iter().any(|k| k == key) || (p.any && !p.baseline.contains(key))
            })
    }

    pub fn wants_lutris(&self) -> bool {
        self.keys.iter().any(|k| k.starts_with("lutris:"))
            || self
                .pending
                .as_ref()
                .is_some_and(|p| p.any || p.keys.iter().any(|k| k.starts_with("lutris:")))
    }

    pub fn wants_steam(&self) -> bool {
        self.keys.iter().any(|k| k.starts_with("steam:"))
            || self
                .pending
                .as_ref()
                .is_some_and(|p| p.any || p.keys.iter().any(|k| k.starts_with("steam:")))
    }

    pub fn root(&self) -> Option<u32> {
        self.root
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    /// Keep adopted sessions until they end.
    pub fn update(&mut self, found: &Detected) {
        for vip in found.vips.iter().filter(|v| v.reason == "prepared") {
            self.keys.insert(vip.id.clone());
        }
        self.keys.retain(|k| found.vips.iter().any(|v| &v.id == k));
        if let Some(root) = self.root {
            if !found.table.entries.contains_key(&root) {
                self.root = None;
            }
        }
    }

    fn stop_matching(&mut self) {
        self.pending = None;
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct View {
    pub(crate) label: String,
    pub(crate) kind: &'static str,
    pub(crate) phase: &'static str,
    pub(crate) elapsed_ms: u64,
    pub(crate) timeout_seconds: u64,
    pub(crate) pending: bool,
    pub(crate) free_mib: Option<u64>,
    pub(crate) note: Option<&'static str>,
    pub(crate) started: u64,
}

#[derive(PartialEq)]
enum Phase {
    Preparing,
    Waiting,
}

pub(super) struct Prepare {
    pub label: String,
    target: LaunchTarget,
    phase: Phase,
    started: Instant,
    started_ms: u64,
    deadline: Instant,
    waiting_until: Option<Instant>,
    last_free: Option<(u64, Instant)>,
    external: Option<mpsc::Sender<String>>,
    baseline: HashSet<String>,
    pending: bool,
    free: Option<u64>,
    note: Option<&'static str>,
    timeout: u64,
}

fn which(name: &str) -> Option<PathBuf> {
    let appdir = env::var_os("APPDIR").filter(|d| !d.is_empty());
    let path = env::var_os("PATH").unwrap_or_default();
    env::split_paths(&path)
        .filter(|dir| appdir.as_ref().is_none_or(|a| !dir.starts_with(a)))
        .chain(["/usr/local/bin", "/usr/bin", "/bin"].map(PathBuf::from))
        .map(|dir| dir.join(name))
        .find(|file| {
            fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

/// Remove what the AppImage runtime added so launched programs see the
/// desktop environment, not Optimizer's bundled libraries and data.
pub(crate) fn clean_environment(cmd: &mut Command) {
    let appdir: Option<OsString> = env::var_os("APPDIR").filter(|d| !d.is_empty());
    for key in [
        "LD_LIBRARY_PATH",
        "LD_PRELOAD",
        "APPDIR",
        "APPIMAGE",
        "ARGV0",
        "OWD",
        "APPIMAGE_EXTRACT_AND_RUN",
    ] {
        cmd.env_remove(key);
    }
    let Some(appdir) = appdir else { return };
    let appdir = appdir.to_string_lossy().into_owned();
    cmd.env_remove("GTK_THEME");
    cmd.env_remove("GTK_USE_PORTAL");
    for (key, value) in env::vars_os() {
        let text = value.to_string_lossy();
        if !text.contains(&appdir) {
            continue;
        }
        let list = matches!(
            key.to_str(),
            Some(
                "PATH"
                    | "XDG_DATA_DIRS"
                    | "XDG_CONFIG_DIRS"
                    | "GI_TYPELIB_PATH"
                    | "QT_PLUGIN_PATH"
                    | "PYTHONPATH"
                    | "PERLLIB"
                    | "GST_PLUGIN_SYSTEM_PATH"
                    | "GST_PLUGIN_SYSTEM_PATH_1_0"
            )
        );
        let kept: Vec<&str> = text
            .split(':')
            .filter(|p| !p.is_empty() && !p.starts_with(&appdir))
            .collect();
        if list && !kept.is_empty() {
            cmd.env(&key, kept.join(":"));
        } else {
            cmd.env_remove(&key);
        }
    }
}

fn spawn(program: &Path, args: &[String]) -> io::Result<u32> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    if let Some(home) = env::var_os("HOME") {
        cmd.current_dir(home);
    }
    clean_environment(&mut cmd);
    let mut child = cmd.spawn()?;
    let pid = child.id();
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(pid)
}

fn executable(path: &str) -> bool {
    applications::valid_path(path)
        && fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

impl Prepare {
    pub fn new(
        target: LaunchTarget,
        settings: &Settings,
        tracker: &lutris::Tracker,
        library: &Library,
        found: &Detected,
        external: Option<mpsc::Sender<String>>,
        events: &mut Vec<Event>,
    ) -> Result<Self, String> {
        let label = match &target {
            LaunchTarget::Lutris { id } => tracker
                .catalog
                .iter()
                .find(|(_, value)| *value == id)
                .map(|(name, _)| name.clone())
                .ok_or("Nie znaleziono wpisu Lutris.")?,
            LaunchTarget::Steam { app_id } => library
                .get(*app_id)
                .map(|a| a.name.clone())
                .ok_or("Nie znaleziono gry Steam.")?,
            LaunchTarget::Program { path, args } => {
                if !executable(path)
                    || args.len() > 32
                    || args
                        .iter()
                        .any(|a| a.len() > 1024 || a.chars().any(char::is_control))
                {
                    return Err("Wybierz istniejący plik wykonywalny.".into());
                }
                super::basename(path).into()
            }
            LaunchTarget::External { label } => {
                if valid(label, 128) {
                    label.clone()
                } else {
                    "Launcher".into()
                }
            }
        };
        events.push(Event::new(
            "info",
            format!("Przygotowanie VRAM · {label} · stosuję zaakceptowane reguły przed startem."),
            format!("Preparing VRAM · {label} · applying accepted rules before launch."),
        ));
        let timeout = settings.prepare_timeout_seconds;
        Ok(Self {
            label,
            target,
            phase: Phase::Preparing,
            started: Instant::now(),
            started_ms: now_ms(),
            deadline: Instant::now() + Duration::from_secs(timeout),
            waiting_until: None,
            last_free: None,
            external,
            baseline: found.vips.iter().map(|v| v.id.clone()).collect(),
            pending: true,
            free: None,
            note: None,
            timeout,
        })
    }

    fn kind(&self) -> &'static str {
        match self.target {
            LaunchTarget::Lutris { .. } => "lutris",
            LaunchTarget::Steam { .. } => "steam",
            LaunchTarget::Program { .. } => "program",
            LaunchTarget::External { .. } => "external",
        }
    }

    pub fn view(&self) -> View {
        View {
            label: self.label.clone(),
            kind: self.kind(),
            phase: match self.phase {
                Phase::Preparing => "preparing",
                Phase::Waiting => "waiting",
            },
            elapsed_ms: self.started.elapsed().as_millis() as u64,
            timeout_seconds: self.timeout,
            pending: self.pending,
            free_mib: self.free,
            note: self.note,
            started: self.started_ms,
        }
    }

    pub fn poll_interval(&self) -> Duration {
        match self.phase {
            Phase::Preparing => Duration::from_millis(250),
            Phase::Waiting => Duration::from_secs(1),
        }
    }

    fn launch(&self, adoption: &mut Adoption) -> Result<(), String> {
        let missing = |name: &str| format!("Nie znaleziono programu {name}.");
        let (keys, any) = match &self.target {
            LaunchTarget::Lutris { id } => {
                let (program, args) = match id.strip_prefix("flatpak:") {
                    Some(number) => (
                        which("flatpak").ok_or_else(|| missing("flatpak"))?,
                        vec![
                            "run".into(),
                            "net.lutris.Lutris".into(),
                            format!("lutris:rungameid/{number}"),
                        ],
                    ),
                    None => (
                        which("lutris").ok_or_else(|| missing("Lutris"))?,
                        vec![format!("lutris:rungameid/{id}")],
                    ),
                };
                spawn(&program, &args).map_err(|e| e.to_string())?;
                (vec![format!("lutris:{id}")], false)
            }
            LaunchTarget::Steam { app_id } => {
                let url = format!("steam://rungameid/{app_id}");
                let program = which("steam")
                    .or_else(|| which("xdg-open"))
                    .ok_or_else(|| missing("Steam"))?;
                spawn(&program, &[url]).map_err(|e| e.to_string())?;
                (vec![format!("steam:{app_id}")], false)
            }
            LaunchTarget::Program { path, args } => {
                let pid = spawn(Path::new(path), args).map_err(|e| e.to_string())?;
                adoption.root = Some(pid);
                adoption.label = self.label.clone();
                (vec![format!("launched:{pid}")], false)
            }
            LaunchTarget::External { .. } => (Vec::new(), true),
        };
        adoption.pending = Some(Pending {
            keys,
            any,
            baseline: self.baseline.clone(),
        });
        Ok(())
    }

    /// Returns true when the preparation is finished.
    pub fn advance(
        &mut self,
        pending: bool,
        gpu: Option<&Gpu>,
        found: &Detected,
        adoption: &mut Adoption,
        episodes: &mut Episodes,
        events: &mut Vec<Event>,
    ) -> bool {
        let now = Instant::now();
        self.pending = pending;
        self.free = gpu.map(|g| g.free_mib);
        match self.phase {
            Phase::Preparing => {
                let mut ready = None;
                if !pending {
                    match gpu {
                        None => ready = Some("noGpuData"),
                        Some(g) => match self.last_free {
                            Some((free, at)) if g.free_mib.abs_diff(free) <= 64 => {
                                if now.duration_since(at) >= Duration::from_millis(500) {
                                    ready = Some("stable");
                                }
                            }
                            _ => self.last_free = Some((g.free_mib, now)),
                        },
                    }
                }
                if ready.is_none() && now >= self.deadline {
                    ready = Some("timeout");
                }
                let Some(note) = ready else { return false };
                self.note = Some(note);
                episodes.record("ready", gpu);
                if note == "timeout" {
                    events.push(Event::new(
                        "warning",
                        format!("{} · Upłynął limit {} s. Uruchamiam mimo niezakończonych celów.", self.label, self.timeout),
                        format!("{} · The {} s limit passed. Launching although some targets have not exited.", self.label, self.timeout),
                    ));
                }
                if let Err(error) = self.launch(adoption) {
                    events.push(Event::new(
                        "error",
                        format!("{} · Nie udało się uruchomić: {error}", self.label),
                        format!("{} · Could not launch: {error}", self.label),
                    ));
                    if let Some(reply) = self.external.take() {
                        let _ = reply.send("error".into());
                    }
                    adoption.stop_matching();
                    return true;
                }
                episodes.record("launched", gpu);
                let free = gpu.map_or("—".into(), |g| format!("{} MiB", g.free_mib));
                events.push(Event::new(
                    "success",
                    format!(
                        "{} · Gotowe po {:.1} s, wolny VRAM {free}. Uruchomiono.",
                        self.label,
                        self.started.elapsed().as_secs_f32()
                    ),
                    format!(
                        "{} · Ready after {:.1} s, free VRAM {free}. Launched.",
                        self.label,
                        self.started.elapsed().as_secs_f32()
                    ),
                ));
                if let Some(reply) = self.external.take() {
                    let _ = reply.send("ready".into());
                }
                self.phase = Phase::Waiting;
                self.waiting_until = Some(now + Duration::from_secs(180));
                false
            }
            Phase::Waiting => {
                if found.vips.iter().any(|v| v.reason == "prepared") {
                    events.push(Event::new(
                        "info",
                        format!("{} · Wykryto uruchomioną sesję. Reguły obowiązują do jej zakończenia.", self.label),
                        format!("{} · The launched session was detected. Rules stay in effect until it ends.", self.label),
                    ));
                    adoption.stop_matching();
                    return true;
                }
                if self.waiting_until.is_some_and(|t| now >= t) {
                    events.push(Event::new(
                        "warning",
                        format!(
                            "{} · Nie wykryto startu w ciągu 3 min. Przywracam stan.",
                            self.label
                        ),
                        format!(
                            "{} · No start detected within 3 min. Restoring.",
                            self.label
                        ),
                    ));
                    adoption.stop_matching();
                    return true;
                }
                false
            }
        }
    }

    pub fn cancel(mut self, adoption: &mut Adoption, events: &mut Vec<Event>) {
        adoption.stop_matching();
        if let Some(reply) = self.external.take() {
            let _ = reply.send("cancelled".into());
        }
        let (pl, en) = if self.phase == Phase::Preparing {
            (
                "Anulowano przygotowanie. Przywracam zmienione usługi.",
                "Preparation cancelled. Restoring changed services.",
            )
        } else {
            (
                "Przestano czekać na start.",
                "Stopped waiting for the launch.",
            )
        };
        events.push(Event::new(
            "info",
            format!("{} · {pl}", self.label),
            format!("{} · {en}", self.label),
        ));
    }
}

impl Drop for Prepare {
    fn drop(&mut self) {
        if let Some(reply) = self.external.take() {
            let _ = reply.send("cancelled".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_manifests_skip_tools_and_uninstalled_entries() {
        let game = "\"AppState\"\n{\n\t\"appid\"\t\t\"1551360\"\n\t\"name\"\t\t\"Forza Horizon 5\"\n\t\"StateFlags\"\t\t\"4\"\n}";
        let app = parse_manifest(game).unwrap();
        assert_eq!(
            (app.app_id, app.name.as_str()),
            (1551360, "Forza Horizon 5")
        );
        assert!(parse_manifest(&game.replace("\"4\"", "\"2\"")).is_none());
        assert!(parse_manifest(&game.replace("Forza Horizon 5", "Proton 9.0")).is_none());
        assert_eq!(
            quoted(r#"  "path"   "/mnt/Gry \"S\"" "#),
            ["path", "/mnt/Gry \"S\""]
        );
    }

    #[test]
    fn launch_targets_parse_from_the_gui() {
        let t: LaunchTarget = serde_json::from_str(r#"{"kind":"steam","appId":730}"#).unwrap();
        assert!(matches!(t, LaunchTarget::Steam { app_id: 730 }));
        let t: LaunchTarget =
            serde_json::from_str(r#"{"kind":"program","path":"/opt/My Game/run"}"#).unwrap();
        assert!(matches!(t, LaunchTarget::Program { ref args, .. } if args.is_empty()));
        assert!(
            serde_json::from_str::<LaunchTarget>(r#"{"kind":"lutris","id":"19","x":1}"#).is_err()
        );
    }

    #[test]
    fn adoption_matches_only_the_new_session() {
        let mut adoption = Adoption::default();
        adoption.pending = Some(Pending {
            keys: vec![],
            any: true,
            baseline: ["steam:1".to_string()].into(),
        });
        assert!(!adoption.adopted("steam:1"));
        assert!(adoption.adopted("lutris:19"));
        assert!(adoption.wants_lutris());
        adoption.pending = Some(Pending {
            keys: vec!["lutris:19".into()],
            any: false,
            baseline: HashSet::new(),
        });
        assert!(adoption.adopted("lutris:19") && !adoption.adopted("lutris:2"));
        adoption.stop_matching();
        assert!(!adoption.adopted("lutris:19"));
    }
}
