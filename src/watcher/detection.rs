//! One same-UID /proc scan per poll. Keep process identities and matches,
//! never the original command lines or environment.
use super::{
    applications, basename, command_names, lutris, prepare::Adoption, protection, read_proc, steam,
    Effective, Matcher, Settings,
};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// Production software recognized by executable name. A name is a reason to
/// observe, never a reason to close anything.
/// GPU memory a Wine program outside Steam and Lutris must hold to count as
/// a game. Background Windows tools stay far below it.
const WINE_GAME_MIB: u64 = 256;

pub(super) const PRODUCTIVE: &[&str] = &[
    "blender",
    "resolve",
    "kdenlive",
    "krita",
    "gimp",
    "gimp-2.10",
    "gimp-3.0",
    "inkscape",
    "darktable",
    "rawtherapee",
    "natron",
    "olive-editor",
    "shotcut",
    "openshot-qt",
    "freecad",
    "houdini",
    "houdinifx",
    "maya",
    "maya.bin",
    "godot",
    "godot4",
    "unrealeditor",
    "unity",
    "substancepainter",
    "cinelerra",
    "handbrake",
    "ghb",
    "flowblade",
    "lmstudio",
    "ollama",
    "comfyui",
    "olive",
    "fusion",
    "nuke",
    "zbrush",
    "marmoset",
    "mari",
    "bforartists",
];

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Vip {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) pids: Vec<u32>,
    pub(crate) source: &'static str,
    pub(crate) triggers: bool,
    /// Why it triggers rules or why it was skipped.
    pub(crate) reason: &'static str,
    /// Lutris only: launcher, rendering or remote.
    pub(crate) phase: Option<&'static str>,
    pub(crate) gpu_mib: Option<u64>,
}

#[derive(Default)]
pub(super) struct Entry {
    pub parent: u32,
    pub started: u64,
    pub path: Option<String>,
    pub title: Option<String>,
    pub uuid: Option<String>,
    pub steam: Option<steam::Game>,
    pub windows: Option<String>,
    pub productive: bool,
    pub(super) matches: Vec<String>,
}

#[derive(Default)]
pub(super) struct Table {
    pub entries: BTreeMap<u32, Entry>,
    children: HashMap<u32, Vec<u32>>,
}

impl Table {
    pub fn insert(&mut self, pid: u32, entry: Entry) {
        self.children.entry(entry.parent).or_default().push(pid);
        self.entries.insert(pid, entry);
    }

    pub fn descendants(&self, roots: &[u32]) -> Vec<u32> {
        let mut pending = roots.to_vec();
        let mut seen = HashSet::new();
        while let Some(pid) = pending.pop() {
            if seen.insert(pid) {
                if let Some(children) = self.children.get(&pid) {
                    pending.extend(children);
                }
            }
        }
        let mut pids: Vec<_> = seen.into_iter().collect();
        pids.sort_unstable();
        pids
    }
}

pub(super) struct Context<'a> {
    pub heavy: &'a HashSet<u32>,
    pub gpu: &'a HashMap<u32, u64>,
    pub adoption: &'a Adoption,
    pub effective: &'a Effective<'a>,
}

#[derive(Default)]
pub(super) struct Detected {
    pub table: Table,
    pub profiles: Vec<String>,
    pub vips: Vec<Vip>,
    pub steam_games: Vec<steam::Game>,
    pub steam_pids: BTreeMap<u32, Vec<u32>>,
    pub lutris_games: Vec<lutris::Game>,
    pub protected: HashSet<u32>,
    pub vip_pids: HashSet<u32>,
}

pub(super) fn identity(dir: &Path) -> Option<(u32, u64)> {
    // SAFETY: geteuid has no arguments or preconditions.
    if dir.metadata().ok()?.uid() != unsafe { libc::geteuid() } {
        return None;
    }
    let stat = fs::read(dir.join("stat")).ok()?;
    // The parenthesized comm may itself contain spaces, ')' or non-UTF8.
    let mut fields = std::str::from_utf8(stat.rsplit(|&b| b == b')').next()?)
        .ok()?
        .split_whitespace();
    if matches!(fields.next()?, "Z" | "X") {
        return None;
    }
    let parent = fields.next()?.parse().ok()?; // field 4
    let start = fields.nth(17)?.parse().ok()?; // field 22
    Some((parent, start))
}

fn wine_loader(exe: &Path) -> bool {
    exe.file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|name| {
            matches!(
                name,
                "wine" | "wine64" | "wine-preloader" | "wine64-preloader"
            )
        })
}

fn scan(settings: &Settings, tracker: &lutris::Tracker, ctx: &Context) -> io::Result<Table> {
    let spec = ctx.effective.spec;
    let mut table = Table::default();
    let mut wanted: HashMap<String, Vec<&str>> = HashMap::new();
    for p in settings
        .profiles
        .iter()
        .filter(|p| p.matcher == Matcher::Executable)
    {
        wanted
            .entry(p.executable.to_lowercase())
            .or_default()
            .push(&p.id);
    }
    let protect_apps = ctx
        .effective
        .app_rules
        .iter()
        .any(|r| r.action == super::Action::Close);
    let watch_lutris = protect_apps
        || settings.auto_detect_lutris
        || settings
            .profiles
            .iter()
            .any(|p| p.matcher == Matcher::Lutris);
    let watch_games = spec.games || protect_apps;
    let mut need_uuids = tracker.tracking();
    for entry in fs::read_dir("/proc")?.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let dir = entry.path();
        let Some((parent, started)) = identity(&dir) else {
            continue;
        };
        let exe = fs::read_link(dir.join("exe")).ok();
        let path = exe.as_deref().and_then(Path::to_str).map(str::to_owned);
        let mut item = Entry {
            parent,
            started,
            productive: path
                .as_deref()
                .is_some_and(|p| PRODUCTIVE.contains(&basename(p).to_ascii_lowercase().as_str())),
            path,
            ..Entry::default()
        };
        if pid != std::process::id() {
            let runtime = exe
                .as_deref()
                .filter(|_| settings.auto_detect_steam || protect_apps)
                .and_then(steam::candidate);
            let wine = watch_games && exe.as_deref().is_some_and(wine_loader);
            let args = if runtime.is_some() || wine || !wanted.is_empty() || watch_lutris {
                read_proc(&dir.join("cmdline"), 65_536)
            } else {
                None
            };
            if args.as_ref().is_some_and(Vec::is_empty) {
                continue;
            }
            if watch_lutris {
                item.title = args.as_deref().and_then(lutris::title);
                need_uuids |= item.title.is_some();
            }
            let first = args
                .as_deref()
                .and_then(|a| std::str::from_utf8(a.split(|&v| v == 0).next()?).ok());
            if wine {
                item.windows = first.and_then(steam::windows_game).map(str::to_owned);
            }
            if let (Some(runtime), Some(exe), Some(first)) = (runtime, &exe, first) {
                if let Some(env) = read_proc(&dir.join("environ"), 131_072) {
                    item.steam = steam::identify(runtime, exe, first, &env);
                }
            }
            if !wanted.is_empty() {
                let mut check = |name: &str| {
                    if let Some(ids) = wanted.get(&name.to_lowercase()) {
                        item.matches.extend(ids.iter().map(|id| id.to_string()));
                    }
                };
                if let Some(name) = exe
                    .as_deref()
                    .and_then(Path::file_name)
                    .and_then(|s| s.to_str())
                {
                    check(name);
                }
                if let Some(args) = &args {
                    command_names(args).for_each(&mut check);
                }
                if let Ok(comm) = fs::read_to_string(dir.join("comm")) {
                    let name = comm.trim_end_matches('\n');
                    if name.len() < 15 {
                        check(name);
                    } // longer comm may be truncated
                }
                item.matches.sort_unstable();
                item.matches.dedup();
            }
        }
        table.insert(pid, item);
    }
    if need_uuids {
        for (&pid, item) in &mut table.entries {
            item.uuid = read_proc(
                &Path::new("/proc").join(pid.to_string()).join("environ"),
                131_072,
            )
            .as_deref()
            .and_then(lutris::uuid);
        }
    }
    Ok(table)
}

/// Whether an observed session triggers rules, and why.
fn decide(ctx: &Context, key: &str, class: bool, flag: bool) -> (bool, &'static str) {
    if ctx.adoption.adopted(key) {
        (true, "prepared")
    } else if ctx.effective.spec.manual {
        (false, "manualPreset")
    } else if !class {
        (false, "presetClass")
    } else if !flag {
        (false, "sourceDisabled")
    } else {
        (true, "presetSource")
    }
}

impl Detected {
    pub fn poll(
        settings: &Settings,
        tracker: &mut lutris::Tracker,
        ctx: &Context,
    ) -> io::Result<Self> {
        if !settings.enabled {
            *tracker = lutris::Tracker::default();
            return Ok(Self::default());
        }
        if settings.auto_detect_lutris
            || settings
                .profiles
                .iter()
                .any(|p| p.matcher == Matcher::Lutris)
            || ctx.adoption.wants_lutris()
        {
            tracker.refresh();
        }
        let table = scan(settings, tracker, ctx)?;
        Ok(Self::resolve(settings, tracker, table, ctx))
    }

    fn gpu_sum(ctx: &Context, pids: &[u32]) -> Option<u64> {
        let sum: u64 = pids.iter().filter_map(|pid| ctx.gpu.get(pid)).sum();
        pids.iter()
            .any(|pid| ctx.gpu.contains_key(pid))
            .then_some(sum)
    }

    fn resolve(
        settings: &Settings,
        tracker: &mut lutris::Tracker,
        table: Table,
        ctx: &Context,
    ) -> Self {
        let spec = ctx.effective.spec;
        let mut found = Self {
            table,
            ..Self::default()
        };
        let mut steam_games = BTreeMap::new();
        let mut matches: HashMap<&str, Vec<u32>> = HashMap::new();
        let mut roots = vec![std::process::id()];
        for (&pid, entry) in &found.table.entries {
            for id in &entry.matches {
                matches.entry(id).or_default().push(pid);
            }
            if let Some(game) = &entry.steam {
                found.steam_pids.entry(game.app_id).or_default().push(pid);
                steam::keep_game(&mut steam_games, game.clone());
            }
            if entry.title.is_some()
                || entry.uuid.is_some()
                || entry.steam.is_some()
                || entry.windows.is_some()
                || !entry.matches.is_empty()
            {
                roots.push(pid);
            }
        }
        roots.extend(
            ctx.adoption
                .root()
                .filter(|pid| found.table.entries.contains_key(pid)),
        );
        found.protected.extend(found.table.descendants(&roots));
        // Also protect the ancestors of the watcher and active game trees.
        for mut pid in roots {
            while let Some(entry) = found.table.entries.get(&pid) {
                pid = entry.parent;
                if !found.protected.insert(pid) {
                    break;
                }
            }
        }
        let lutris_games = tracker.games(&found.table, settings);
        let mut vips: Vec<Vip> = Vec::new();
        for p in settings.profiles.iter().filter(|p| p.enabled) {
            let pids = match p.matcher {
                Matcher::Executable => matches.get(p.id.as_str()).cloned().unwrap_or_default(),
                Matcher::Lutris => lutris_games
                    .iter()
                    .find(|g| g.name == p.executable)
                    .map(|g| g.pids.clone())
                    .unwrap_or_default(),
            };
            if !pids.is_empty() {
                found.profiles.push(p.id.clone());
                let key = format!("profile:{}", p.id);
                let (triggers, reason) = if ctx.adoption.adopted(&key) {
                    (true, "prepared")
                } else if spec.manual {
                    (false, "manualPreset")
                } else {
                    (true, "profile")
                };
                vips.push(Vip {
                    id: key,
                    name: p.name.clone(),
                    gpu_mib: Self::gpu_sum(ctx, &pids),
                    pids,
                    source: if p.matcher == Matcher::Lutris {
                        "lutris"
                    } else {
                        "process"
                    },
                    triggers,
                    reason,
                    phase: None,
                });
            }
        }
        if let Some(root) = ctx.adoption.root() {
            if found.table.entries.contains_key(&root) {
                let pids = found.table.descendants(&[root]);
                add(
                    &mut vips,
                    Vip {
                        id: format!("launched:{root}"),
                        name: ctx.adoption.label().into(),
                        gpu_mib: Self::gpu_sum(ctx, &pids),
                        pids,
                        source: "launched",
                        triggers: true,
                        reason: "prepared",
                        phase: None,
                    },
                );
            }
        }
        if settings.auto_detect_steam || ctx.adoption.wants_steam() {
            found.steam_games = steam_games.into_values().collect();
            for game in &found.steam_games {
                let pids = found.steam_pids.get_mut(&game.app_id).unwrap();
                *pids = found.table.descendants(pids);
                let key = format!("steam:{}", game.app_id);
                let (triggers, reason) =
                    decide(ctx, &key, spec.games, settings.apply_preset_to_steam_games);
                add(
                    &mut vips,
                    Vip {
                        id: key,
                        name: game.executable.clone(),
                        gpu_mib: Self::gpu_sum(ctx, pids),
                        pids: pids.clone(),
                        source: "steam",
                        triggers,
                        reason,
                        phase: None,
                    },
                );
            }
        }
        if settings.auto_detect_lutris || ctx.adoption.wants_lutris() {
            found.lutris_games = lutris_games;
            for game in &found.lutris_games {
                let key = format!("lutris:{}", game.id);
                let (triggers, reason) =
                    decide(ctx, &key, spec.games, settings.apply_preset_to_lutris_games);
                let gpu = Self::gpu_sum(ctx, &game.pids).filter(|&m| m > 0);
                let remote = game.pids.iter().any(|pid| {
                    found.table.entries[pid]
                        .path
                        .as_deref()
                        .is_some_and(|p| protection::streaming(basename(p)))
                });
                let phase = if gpu.is_some() {
                    "rendering"
                } else if remote {
                    "remote"
                } else {
                    "launcher"
                };
                add(
                    &mut vips,
                    Vip {
                        id: key,
                        name: game.name.clone(),
                        gpu_mib: gpu,
                        pids: game.pids.clone(),
                        source: "lutris",
                        triggers,
                        reason,
                        phase: Some(phase),
                    },
                );
            }
        }
        // Wine games outside Steam and Lutris, then production software.
        if spec.games {
            let mut games: BTreeMap<String, Vec<u32>> = BTreeMap::new();
            for (&pid, entry) in &found.table.entries {
                if let Some(name) = &entry.windows {
                    if entry.steam.is_none() && !vips.iter().any(|v| v.pids.contains(&pid)) {
                        games.entry(name.to_lowercase()).or_default().push(pid);
                    }
                }
            }
            for (name, pids) in games {
                let pids = found.table.descendants(&pids);
                let key = format!("game:{name}");
                // Any Windows program runs through Wine (tools, launchers,
                // Stream Deck, chat). Only GPU memory in use marks a game.
                let gpu = Self::gpu_sum(ctx, &pids);
                if !ctx.adoption.adopted(&key) && gpu.unwrap_or(0) < WINE_GAME_MIB {
                    continue;
                }
                let (triggers, reason) =
                    decide(ctx, &key, true, settings.apply_preset_to_processes);
                let label = found.table.entries[&pids[0]]
                    .windows
                    .clone()
                    .unwrap_or(name);
                add(
                    &mut vips,
                    Vip {
                        id: key,
                        name: label,
                        gpu_mib: gpu,
                        pids,
                        source: "game",
                        triggers,
                        reason,
                        phase: None,
                    },
                );
            }
        }
        if spec.productive {
            let mut apps: BTreeMap<String, Vec<u32>> = BTreeMap::new();
            for (&pid, entry) in &found.table.entries {
                let Some(path) = &entry.path else { continue };
                if (entry.productive || ctx.heavy.contains(&pid))
                    && !applications::protected_path(path)
                    && !vips.iter().any(|v| v.pids.contains(&pid))
                {
                    apps.entry(path.clone()).or_default().push(pid);
                }
            }
            for (path, pids) in apps {
                // Only top-level instances; renderer children join their parent.
                let roots: Vec<u32> = pids
                    .iter()
                    .copied()
                    .filter(|pid| !pids.contains(&found.table.entries[pid].parent))
                    .collect();
                let pids = found.table.descendants(&roots);
                let key = format!("productive:{path}");
                let (triggers, reason) =
                    decide(ctx, &key, true, settings.apply_preset_to_processes);
                add(
                    &mut vips,
                    Vip {
                        id: key,
                        name: basename(&path).into(),
                        gpu_mib: Self::gpu_sum(ctx, &pids),
                        pids,
                        source: "productive",
                        triggers,
                        reason,
                        phase: None,
                    },
                );
            }
        }
        for vip in &vips {
            if vip.triggers {
                found.vip_pids.extend(&vip.pids);
            }
        }
        found.protected.extend(&found.vip_pids);
        found.vips = vips;
        found
    }

    pub fn may_close(&self, pid: u32) -> bool {
        !self.protected.contains(&pid)
            && self
                .table
                .entries
                .get(&pid)
                .and_then(|p| p.path.as_deref())
                .is_some_and(|path| {
                    applications::valid_path(path) && !applications::protected_path(path)
                })
    }
}

/// When a session was already named by the user or another source, show
/// it once. A triggering decision wins over a skipped one.
fn add(vips: &mut Vec<Vip>, vip: Vip) {
    if let Some(existing) = vips
        .iter_mut()
        .find(|v| v.pids.iter().any(|pid| vip.pids.contains(pid)))
    {
        existing.pids.extend(&vip.pids);
        existing.pids.sort_unstable();
        existing.pids.dedup();
        if vip.triggers && !existing.triggers {
            existing.triggers = true;
            existing.reason = vip.reason;
        }
        if existing.phase.is_none() {
            existing.phase = vip.phase;
        }
        if vip.gpu_mib.is_some() {
            existing.gpu_mib = vip.gpu_mib;
        }
    } else {
        vips.push(vip);
    }
}

#[cfg(test)]
mod tests {
    use super::super::Profile;
    use super::*;

    fn sample() -> Table {
        let mut table = Table::default();
        table.insert(
            90,
            Entry {
                path: Some("/opt/launcher".into()),
                ..Entry::default()
            },
        );
        for pid in [101, 102] {
            table.insert(
                pid,
                Entry {
                    matches: vec!["render".into()],
                    parent: 90,
                    path: Some("/opt/render".into()),
                    ..Entry::default()
                },
            );
        }
        for (pid, name) in [
            (200, "Fortnite"),
            (300, "Forza Horizon 6"),
            (400, "Grand Theft Auto VI"),
        ] {
            table.insert(
                pid,
                Entry {
                    title: lutris::title(format!("lutris-wrapper: {name}\0").as_bytes()),
                    ..Entry::default()
                },
            );
            table.insert(
                pid + 1,
                Entry {
                    parent: pid,
                    path: Some("/opt/launcher".into()),
                    uuid: Some(format!("launch-{pid}")),
                    ..Entry::default()
                },
            );
            table.insert(
                pid + 2,
                Entry {
                    path: Some("/opt/game".into()),
                    uuid: Some(format!("launch-{pid}")),
                    ..Entry::default()
                },
            );
        }
        table.insert(
            500,
            Entry {
                steam: Some(steam::Game {
                    app_id: 730,
                    executable: "cs2".into(),
                    runtime: steam::Runtime::Native,
                }),
                path: Some("/games/steamapps/common/CS2/cs2".into()),
                ..Entry::default()
            },
        );
        table.insert(
            501,
            Entry {
                parent: 500,
                path: Some("/opt/game-child".into()),
                ..Entry::default()
            },
        );
        table.insert(
            600,
            Entry {
                path: Some("/usr/bin/blender".into()),
                productive: true,
                ..Entry::default()
            },
        );
        table.insert(
            700,
            Entry {
                path: Some("/usr/bin/wine64-preloader".into()),
                windows: Some("Witcher.exe".into()),
                ..Entry::default()
            },
        );
        table
    }

    fn resolve(
        settings: &Settings,
        tracker: &mut lutris::Tracker,
        table: Table,
        gpu: &HashMap<u32, u64>,
        adoption: &Adoption,
    ) -> Detected {
        let effective = settings.effective();
        let heavy = HashSet::new();
        let ctx = Context {
            heavy: &heavy,
            gpu,
            adoption,
            effective: &effective,
        };
        Detected::resolve(settings, tracker, table, &ctx)
    }

    fn by_id<'a>(found: &'a Detected, id: &str) -> &'a Vip {
        found
            .vips
            .iter()
            .find(|v| v.id == id)
            .unwrap_or_else(|| panic!("{id}"))
    }

    #[test]
    fn union_includes_all_vips_and_all_instances_and_follows_launch_uuid() {
        let settings = Settings {
            preset: "autoUniversal".into(),
            profiles: vec![
                Profile {
                    id: "render".into(),
                    name: "3D".into(),
                    executable: "render".into(),
                    enabled: true,
                    matcher: Matcher::Executable,
                },
                Profile {
                    id: "racing".into(),
                    name: "Race".into(),
                    executable: "Forza Horizon 6".into(),
                    enabled: true,
                    matcher: Matcher::Lutris,
                },
            ],
            apply_preset_to_steam_games: true,
            apply_preset_to_lutris_games: true,
            apply_preset_to_processes: true,
            ..Settings::default()
        };
        let mut tracker = lutris::Tracker::default();
        let gpu = HashMap::from([(700, 900)]);
        let adoption = Adoption::default();
        let found = resolve(&settings, &mut tracker, sample(), &gpu, &adoption);
        assert_eq!(found.vips.len(), 7);
        assert!(found.vips.iter().all(|v| v.triggers));
        assert_eq!(found.profiles, ["render", "racing"]);
        assert_eq!(found.vips[0].pids, [101, 102]);
        assert_eq!(found.vips[1].pids, [300, 301, 302]);
        assert_eq!(by_id(&found, "productive:/usr/bin/blender").pids, [600]);
        assert_eq!(by_id(&found, "game:witcher.exe").name, "Witcher.exe");
        assert_eq!(found.vip_pids.len(), 15);
        assert!(found.vip_pids.iter().all(|&pid| !found.may_close(pid)));
        assert!(found.protected.contains(&90));
        assert!(!found.may_close(90));
        let manual = Settings {
            preset: "manual".into(),
            ..settings.clone()
        };
        let observed = resolve(
            &manual,
            &mut lutris::Tracker::default(),
            sample(),
            &gpu,
            &adoption,
        );
        assert_eq!(observed.vips.len(), 7);
        assert!(observed
            .vips
            .iter()
            .all(|vip| !vip.triggers && vip.reason == "manualPreset"));
        assert!(observed.vip_pids.is_empty());
        let mut detached = Table::default();
        detached.insert(
            302,
            Entry {
                uuid: Some("launch-300".into()),
                ..Entry::default()
            },
        );
        let single = resolve(&settings, &mut tracker, detached, &gpu, &adoption);
        assert_eq!(single.profiles, ["racing"]);
        assert_eq!(single.vips[0].pids, [302]);
        let done = resolve(&settings, &mut tracker, Table::default(), &gpu, &adoption);
        assert!(done.vips.is_empty());
        assert!(!tracker.tracking());
    }

    /// The reported FH6 case: Lutris detection on, Lutris as VIP off.
    #[test]
    fn lutris_session_without_automation_reports_why_it_was_skipped() {
        let mut settings = Settings {
            preset: "autoGaming".into(),
            apply_preset_to_steam_games: true,
            apply_preset_to_lutris_games: false,
            ..Settings::default()
        };
        let mut gpu = HashMap::new();
        let adoption = Adoption::default();
        let found = resolve(
            &settings,
            &mut lutris::Tracker::default(),
            sample(),
            &gpu,
            &adoption,
        );
        let forza = by_id(&found, "lutris:title:Forza Horizon 6");
        assert!(!forza.triggers);
        assert_eq!(forza.reason, "sourceDisabled");
        assert_eq!(forza.phase, Some("launcher"));
        assert!(by_id(&found, "steam:730").triggers);
        assert!(!found.vip_pids.contains(&302));
        // Changing the option turns the same session into a VIP.
        settings.apply_preset_to_lutris_games = true;
        gpu.insert(302, 5400);
        let found = resolve(
            &settings,
            &mut lutris::Tracker::default(),
            sample(),
            &gpu,
            &adoption,
        );
        let forza = by_id(&found, "lutris:title:Forza Horizon 6");
        assert!(forza.triggers);
        assert_eq!(forza.reason, "presetSource");
        assert_eq!(
            (forza.phase, forza.gpu_mib),
            (Some("rendering"), Some(5400))
        );
        assert!(found.vip_pids.contains(&302));
        // A preset without games classifies the session but never triggers.
        settings.preset = "autoProductive".into();
        let found = resolve(
            &settings,
            &mut lutris::Tracker::default(),
            sample(),
            &gpu,
            &adoption,
        );
        assert_eq!(
            by_id(&found, "lutris:title:Forza Horizon 6").reason,
            "presetClass"
        );
    }

    #[test]
    fn wine_tools_without_gpu_memory_are_not_games() {
        let settings = Settings {
            preset: "autoGaming".into(),
            apply_preset_to_processes: true,
            ..Settings::default()
        };
        let table = || {
            let mut table = sample();
            table.insert(
                800,
                Entry {
                    path: Some("/usr/bin/wine64-preloader".into()),
                    windows: Some("StreamDeck.exe".into()),
                    ..Entry::default()
                },
            );
            table
        };
        let quiet = HashMap::from([(700, 120), (800, 4)]);
        let found = resolve(
            &settings,
            &mut lutris::Tracker::default(),
            table(),
            &quiet,
            &Adoption::default(),
        );
        assert!(!found.vips.iter().any(|v| v.source == "game"));
        assert!(!found.vip_pids.contains(&800));
        let busy = HashMap::from([(700, 2400), (800, 4)]);
        let found = resolve(
            &settings,
            &mut lutris::Tracker::default(),
            table(),
            &busy,
            &Adoption::default(),
        );
        let games: Vec<_> = found.vips.iter().filter(|v| v.source == "game").collect();
        assert_eq!(games.len(), 1);
        assert_eq!(
            (games[0].name.as_str(), games[0].gpu_mib, games[0].triggers),
            ("Witcher.exe", Some(2400), true)
        );
        assert!(steam::windows_game("C:\\Program Files\\Tool\\crashpad_handler.exe").is_none());
        assert!(steam::windows_game("Z:\\opt\\QtWebEngineProcess.exe").is_none());
    }

    #[test]
    fn launcher_detection_alone_never_activates_rules() {
        let found = resolve(
            &Settings::default(),
            &mut lutris::Tracker::default(),
            sample(),
            &HashMap::new(),
            &Adoption::default(),
        );
        assert_eq!(found.steam_games.len(), 1);
        assert_eq!(found.lutris_games.len(), 3);
        assert!(found.vips.iter().all(|v| !v.triggers));
        for pid in [200, 201, 202, 500, 501, 700] {
            assert!(!found.may_close(pid));
        }
    }
}
