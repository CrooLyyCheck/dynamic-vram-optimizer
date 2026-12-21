//! Decision preview and suggestions for background GPU work. A recognized
//! name or a high VRAM figure is evidence for a suggestion, never a reason to
//! close an unknown program: only an explicit user rule acts. The preset's
//! suggestion profile decides which roles are only shown and kept.
use super::{
    applications, atomic_json, basename, detection::Detected, protection, read_json,
    services::Unit, sessions::Outcome, Effective, Process, Scope, ServiceAction, Settings,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Default, Clone, Serialize, Deserialize)]
struct Entry {
    runs: u32,
    total_mib: u64,
    last: u64,
}

/// How much memory earlier actions released, per target.
#[derive(Default)]
pub(super) struct History {
    path: PathBuf,
    data: BTreeMap<String, Entry>,
}

impl History {
    pub fn load(dir: &Path) -> Self {
        let path = dir.join("history.json");
        let data = read_json(&path).ok().flatten().unwrap_or_default();
        Self { path, data }
    }

    pub fn observe(&mut self, outcomes: &[Outcome]) {
        let mut changed = false;
        for outcome in outcomes {
            let Some(mib) = outcome.mib else { continue };
            if !matches!(outcome.result, "exited" | "stopped") {
                continue;
            }
            let entry = self.data.entry(outcome.key.clone()).or_default();
            entry.runs = entry.runs.saturating_add(1);
            entry.total_mib = entry.total_mib.saturating_add(mib);
            entry.last = outcome.at;
            changed = true;
        }
        if self.data.len() > 256 {
            let mut keys: Vec<_> = self.data.iter().map(|(k, e)| (e.last, k.clone())).collect();
            keys.sort();
            for (_, key) in keys.into_iter().take(self.data.len() - 256) {
                self.data.remove(&key);
            }
        }
        if changed && !self.path.as_os_str().is_empty() {
            let _ = atomic_json(&self.path, &self.data);
        }
    }

    fn get(&self, key: &str) -> Option<&Entry> {
        self.data.get(key).filter(|e| e.runs > 0)
    }
}

pub(super) fn role(name: &str) -> &'static str {
    let name = name.to_ascii_lowercase();
    let name = name.trim_end_matches(".service");
    let any = |list: &[&str]| list.iter().any(|p| name.starts_with(p));
    if protection::streaming(name) {
        "streaming"
    } else if super::detection::PRODUCTIVE.contains(&name) {
        "productive"
    } else if any(&[
        "firefox",
        "librewolf",
        "chrome",
        "chromium",
        "brave",
        "vivaldi",
        "opera",
        "msedge",
        "zen",
        "floorp",
        "thorium",
        "waterfox",
        "epiphany",
        "falkon",
    ]) {
        "browser"
    } else if any(&[
        "code",
        "codium",
        "kate",
        "kwrite",
        "libreoffice",
        "soffice",
        "obsidian",
        "zed",
        "gedit",
        "sublime",
        "idea",
        "pycharm",
        "clion",
        "rider",
        "webstorm",
        "android-studio",
        "onlyoffice",
        "wps",
        "notion",
        "logseq",
        "joplin",
        "okular",
        "dolphin",
    ]) {
        "editor"
    } else if any(&[
        "discord",
        "vesktop",
        "slack",
        "telegram",
        "signal",
        "element",
        "spotify",
        "teams",
        "zoom",
        "whatsapp",
        "thunderbird",
        "betterbird",
    ]) {
        "communication"
    } else {
        "other"
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Candidate {
    pub(crate) key: String,
    pub(crate) name: String,
    pub(crate) kind: &'static str,
    pub(crate) path: Option<String>,
    pub(crate) unit: Option<String>,
    pub(crate) scope: Option<Scope>,
    pub(crate) pids: Vec<u32>,
    pub(crate) vram_mib: u64,
    pub(crate) role: &'static str,
    pub(crate) predicted_mib: u64,
    pub(crate) verdict: &'static str,
    pub(crate) action: Option<&'static str>,
    /// Rule action a "suggest" verdict proposes: `close` for an app,
    /// `stopRestore` for a service Optimizer can stop and restore, `notify`
    /// otherwise. The user still confirms it in the rule editor.
    pub(crate) proposed: Option<&'static str>,
    pub(crate) reasons: Vec<&'static str>,
    pub(crate) history_runs: u32,
    pub(crate) history_avg_mib: Option<u64>,
}

struct Group<'a> {
    rows: Vec<&'a Process>,
    unit: Option<Unit>,
    path: Option<String>,
}

fn parse_key(key: &str) -> Option<Unit> {
    let (scope, name) = key.split_once(':')?;
    let scope = match scope {
        "user" => Scope::User,
        "system" => Scope::System,
        _ => return None,
    };
    Some(Unit::new(scope, name))
}

pub(super) fn list(
    settings: &Settings,
    effective: &Effective,
    found: &Detected,
    rows: &[Process],
    history: &History,
) -> Vec<Candidate> {
    if !settings.enabled {
        return Vec::new();
    }
    let mut groups: BTreeMap<String, Group> = BTreeMap::new();
    for row in rows.iter().filter(|r| r.status != "stopped" && r.pid > 0) {
        let unit = row.unit.as_deref().and_then(parse_key);
        let key = match (&unit, &row.executable_path) {
            (Some(unit), _) => format!("svc:{}", unit.key()),
            (None, Some(path)) => format!("app:{path}"),
            (None, None) => format!("pid:{}", row.pid),
        };
        groups
            .entry(key)
            .or_insert_with(|| Group {
                rows: Vec::new(),
                unit,
                path: row.executable_path.clone(),
            })
            .rows
            .push(row);
    }
    let mut list = Vec::new();
    for (key, group) in groups {
        let first = group.rows[0];
        let pids: Vec<u32> = group.rows.iter().map(|r| r.pid).collect();
        let vram: u64 = group.rows.iter().map(|r| r.used_mib).sum();
        let name = match (&group.unit, &group.path) {
            (Some(unit), _) => unit.display(),
            (None, Some(path)) => basename(path).into(),
            (None, None) => first.name.clone(),
        };
        let program = group
            .path
            .as_deref()
            .map(basename)
            .unwrap_or(first.name.as_str())
            .to_string();
        let role = role(
            group
                .unit
                .as_ref()
                .map_or(program.as_str(), |u| u.name.as_str()),
        );
        let mut reasons = Vec::new();
        let protected = if group.unit.is_none() && pids.iter().any(|&p| protection::other_user(p)) {
            Some("otherUser")
        } else if pids.iter().any(|p| found.vip_pids.contains(p)) {
            Some("vipTree")
        } else if group
            .unit
            .as_ref()
            .is_some_and(|u| protection::critical_unit(&u.name))
            || protection::critical_name(&program).is_some()
        {
            Some("critical")
        } else if group.unit.is_none()
            && (group
                .path
                .as_deref()
                .is_some_and(applications::protected_path)
                || pids.iter().any(|p| found.protected.contains(p)))
        {
            Some("launcher")
        } else if effective.spec.streaming && role == "streaming" {
            Some("streaming")
        } else if effective.excepted(&program)
            || effective.excepted(&name)
            || group
                .unit
                .as_ref()
                .is_some_and(|u| effective.excepted(&u.name))
        {
            Some("exception")
        } else {
            None
        };
        let rule = match (&group.unit, &group.path) {
            (Some(unit), _) => effective
                .service_rules
                .iter()
                .find(|r| r.scope == unit.scope && r.unit == unit.name)
                .and_then(|r| match r.action {
                    ServiceAction::Keep => None,
                    ServiceAction::Notify => Some("notify"),
                    ServiceAction::StopRestore => Some("stopRestore"),
                }),
            (None, Some(path)) => effective
                .app_rules
                .iter()
                .find(|r| &r.executable_path == path)
                .and_then(|r| match r.action {
                    super::Action::Keep => None,
                    super::Action::Notify => Some("notify"),
                    super::Action::Close => Some("close"),
                }),
            _ => None,
        };
        let verdict = if let Some(reason) = protected {
            reasons.push(reason);
            "protected"
        } else if rule.is_some() {
            reasons.push("explicitRule");
            "rule"
        } else if settings.excluded.contains(&key) {
            reasons.push("userExcluded");
            "excluded"
        } else if effective.profile.keeps(role) {
            reasons.push("profileKeeps");
            "kept"
        } else if vram < effective.threshold_mib {
            reasons.push("belowThreshold");
            "below"
        } else {
            "suggest"
        };
        if verdict != "protected" {
            if matches!(role, "editor" | "productive" | "browser" | "communication") {
                reasons.push("unsavedRisk");
            }
            if group.unit.is_some() {
                reasons.push("serviceRestorable");
                if group
                    .unit
                    .as_ref()
                    .is_some_and(|u| u.scope == Scope::System)
                {
                    reasons.push("needsPermission");
                }
            } else if group.path.is_none() {
                reasons.push("noPath");
            } else {
                let roots = group
                    .rows
                    .iter()
                    .filter(|r| {
                        let parent = found.table.entries.get(&r.pid).map(|e| e.parent);
                        !group.rows.iter().any(|o| Some(o.pid) == parent)
                    })
                    .count();
                if roots > 1 {
                    reasons.push("ambiguous");
                }
                if role == "other" {
                    reasons.push("unknownApp");
                }
                reasons.push("foregroundUnknown");
            }
        }
        // A unit Optimizer may stop and later restore itself.
        let restorable = group.unit.as_ref().is_some_and(|u| {
            super::valid_unit(&u.name)
                && !protection::critical_unit(&u.name)
                && (u.scope == Scope::User || super::unit_policy::eligible(&u.name))
        });
        let proposed = (verdict == "suggest").then(|| match (&group.unit, &group.path) {
            (Some(_), _) if restorable => "stopRestore",
            (None, Some(path)) if !applications::protected_path(path) => "close",
            _ => "notify",
        });
        if group.unit.is_some() && !restorable && verdict != "protected" {
            reasons.retain(|r| *r != "serviceRestorable");
            reasons.push("notRestorable");
        }
        let past = history.get(&key);
        let avg = past.map(|e| e.total_mib / u64::from(e.runs.max(1)));
        list.push(Candidate {
            key,
            name,
            kind: if group.unit.is_some() {
                "service"
            } else {
                "app"
            },
            path: group.path.clone(),
            unit: group.unit.as_ref().map(|u| u.name.clone()),
            scope: group.unit.as_ref().map(|u| u.scope),
            pids,
            vram_mib: vram,
            role,
            predicted_mib: avg.unwrap_or(vram),
            verdict,
            action: rule,
            proposed,
            reasons,
            history_runs: past.map_or(0, |e| e.runs),
            history_avg_mib: avg,
        });
    }
    let rank = |v: &str| match v {
        "rule" => 0,
        "suggest" => 1,
        "below" => 2,
        "kept" => 3,
        "excluded" => 4,
        _ => 5,
    };
    list.sort_by(|a, b| {
        rank(a.verdict)
            .cmp(&rank(b.verdict))
            .then(b.vram_mib.cmp(&a.vram_mib))
    });
    list.truncate(64);
    list
}

#[cfg(test)]
mod tests {
    use super::super::{detection::Entry, AppRule, ServiceRule};
    use super::*;

    fn row(pid: u32, name: &str, mib: u64, path: Option<&str>, unit: Option<&str>) -> Process {
        Process {
            pid,
            name: name.into(),
            used_mib: mib,
            kind: "graphics".into(),
            status: "readonly",
            executable_path: path.map(Into::into),
            may_close: true,
            unit: unit.map(Into::into),
        }
    }

    #[test]
    fn preview_explains_each_decision_and_only_rules_act() {
        let mut settings = Settings {
            preset: "autoStreaming".into(),
            excluded: vec!["app:/opt/discord/Discord".into()],
            ..Settings::default()
        };
        settings.rules_mut().app_rules = vec![AppRule {
            id: "x".into(),
            name: "Tool".into(),
            executable_path: "/opt/tool/tool".into(),
            action: super::super::Action::Close,
        }];
        settings.rules_mut().service_rules = vec![ServiceRule {
            unit: "plasmazones.service".into(),
            scope: Scope::User,
            action: ServiceAction::StopRestore,
        }];
        let mut found = Detected::default();
        for pid in 4_100_011..=4_100_017 {
            found.table.insert(pid, Entry::default());
        }
        found.vip_pids.insert(4_100_017);
        let rows = vec![
            row(4_100_011, "tool", 900, Some("/opt/tool/tool"), None),
            row(
                4_100_012,
                "plasmazonesd",
                40,
                Some("/usr/bin/plasmazonesd"),
                Some("user:plasmazones.service"),
            ),
            row(
                4_100_013,
                "firefox",
                700,
                Some("/usr/lib/firefox/firefox"),
                None,
            ),
            row(
                4_100_014,
                "sunshine",
                300,
                Some("/usr/bin/sunshine"),
                Some("system:sunshine-prelogin.service"),
            ),
            row(
                4_100_015,
                "Discord",
                600,
                Some("/opt/discord/Discord"),
                None,
            ),
            row(
                4_100_016,
                "kwin_wayland",
                500,
                Some("/usr/bin/kwin_wayland"),
                Some("user:plasma-kwin_wayland.service"),
            ),
            row(4_100_017, "game", 9000, Some("/games/game"), None),
        ];
        let mut history = History::default();
        history.observe(&[{
            let mut o = Outcome::app("Tool", "/opt/tool/tool", "close", "exited");
            o.mib = Some(800);
            o
        }]);
        let list = |s: &Settings, h: &History| super::list(s, &s.effective(), &found, &rows, h);
        let result = list(&settings, &history);
        let get = |k: &str| {
            result
                .iter()
                .find(|c| c.key == k)
                .unwrap_or_else(|| panic!("{k}"))
        };
        assert_eq!(get("app:/opt/tool/tool").verdict, "rule");
        assert_eq!(get("app:/opt/tool/tool").predicted_mib, 800);
        assert_eq!(get("app:/opt/tool/tool").history_runs, 1);
        assert_eq!(
            get("svc:user:plasmazones.service").action,
            Some("stopRestore")
        );
        let firefox = get("app:/usr/lib/firefox/firefox");
        assert_eq!(firefox.verdict, "suggest");
        assert!(firefox.reasons.contains(&"unsavedRisk"));
        assert_eq!(
            get("svc:system:sunshine-prelogin.service").reasons,
            ["streaming"]
        );
        assert_eq!(get("app:/opt/discord/Discord").verdict, "excluded");
        assert_eq!(
            get("svc:user:plasma-kwin_wayland.service").reasons,
            ["critical"]
        );
        assert_eq!(get("app:/games/game").reasons, ["vipTree"]);
        assert_eq!(result[0].verdict, "rule");
        // Outside Auto Streaming, Sunshine is a service candidate like others.
        settings.preset = "autoGaming".into();
        let result = list(&settings, &history);
        let sunshine = result
            .iter()
            .find(|c| c.key == "svc:system:sunshine-prelogin.service")
            .unwrap();
        assert_eq!(sunshine.verdict, "below");
        assert!(sunshine.reasons.contains(&"needsPermission"));
    }

    fn verdicts(settings: &Settings, rows: &[Process]) -> Vec<(String, &'static str, Option<&'static str>)> {
        let mut found = Detected::default();
        for r in rows {
            found.table.insert(r.pid, Entry::default());
        }
        list(settings, &settings.effective(), &found, rows, &History::default())
            .into_iter()
            .map(|c| (c.name, c.verdict, c.proposed))
            .collect()
    }

    fn of<'a>(v: &'a [(String, &'static str, Option<&'static str>)], name: &str) -> (&'static str, Option<&'static str>) {
        let item = v.iter().find(|c| c.0 == name).unwrap_or_else(|| panic!("{name}"));
        (item.1, item.2)
    }

    fn mixed() -> Vec<Process> {
        vec![
            row(4_200_001, "obs", 900, Some("/usr/bin/obs"), None),
            row(4_200_002, "blender", 900, Some("/opt/blender/blender"), None),
            row(4_200_003, "Discord", 900, Some("/opt/discord/Discord"), None),
            row(4_200_004, "firefox", 900, Some("/usr/lib/firefox/firefox"), None),
            row(4_200_005, "tool", 900, Some("/opt/tool/tool"), None),
            row(4_200_006, "code", 900, Some("/usr/bin/code"), None),
        ]
    }

    #[test]
    fn suggestion_profiles_keep_their_tools_and_propose_the_rest() {
        use super::super::SuggestionProfile as P;
        let mut settings = Settings::default();
        settings.clone_preset("autoGaming", "c", "C");
        let kept = |profile: P| {
            let mut s = settings.clone();
            s.set_profile(profile);
            let v = verdicts(&s, &mixed());
            ["obs", "blender", "Discord", "firefox", "tool", "code"]
                .into_iter()
                .filter(|name| of(&v, name).0 == "kept")
                .collect::<Vec<_>>()
        };
        assert!(kept(P::AutoGaming).is_empty());
        assert_eq!(kept(P::AutoProductive), ["blender", "code"]);
        assert_eq!(kept(P::AutoUniversal), ["blender", "firefox", "code"]);
        assert_eq!(kept(P::AutoStreaming), ["obs", "Discord"]);
        assert_eq!(kept(P::Manual), ["obs", "blender", "Discord", "code"]);
        // Proposed actions: close an app, nothing for a kept one.
        settings.set_profile(P::AutoProductive);
        let v = verdicts(&settings, &mixed());
        assert_eq!(of(&v, "tool"), ("suggest", Some("close")));
        assert_eq!(of(&v, "obs"), ("suggest", Some("close")));
        assert_eq!(of(&v, "blender"), ("kept", None));
        // The built-in Auto Streaming preset keeps OBS by hard protection too.
        settings.preset = "autoStreaming".into();
        let v = verdicts(&settings, &mixed());
        assert_eq!(of(&v, "obs"), ("protected", None));
        assert_eq!(of(&v, "Discord"), ("kept", None));
        assert_eq!(of(&v, "blender"), ("suggest", Some("close")));
        // Exclusions and the threshold still apply before a suggestion.
        settings.preset = "autoGaming".into();
        settings.excluded.push("app:/opt/tool/tool".into());
        settings.rules_mut().threshold_mib = 1000;
        let v = verdicts(&settings, &mixed());
        assert_eq!(of(&v, "tool"), ("excluded", None));
        assert_eq!(of(&v, "firefox"), ("below", None));
    }

    #[test]
    fn restartable_services_are_suggested_with_stop_and_restore() {
        let settings = Settings {
            preset: "autoGaming".into(),
            ..Settings::default()
        };
        let rows = vec![
            row(4_300_001, "helperd", 700, Some("/usr/bin/helperd"), Some("user:helper.service")),
            row(4_300_002, "sunshine", 700, Some("/usr/bin/sunshine"), Some("system:sunshine.service")),
            row(4_300_003, "agent", 700, Some("/usr/bin/agent"), Some("system:dvo-agent.service")),
            row(4_300_004, "kwin_wayland", 700, Some("/usr/bin/kwin_wayland"), Some("user:plasma-kwin_wayland.service")),
        ];
        let mut found = Detected::default();
        for r in &rows {
            found.table.insert(r.pid, Entry::default());
        }
        let list = list(&settings, &settings.effective(), &found, &rows, &History::default());
        let get = |unit: &str| list.iter().find(|c| c.unit.as_deref() == Some(unit)).unwrap();
        let user = get("helper.service");
        assert_eq!((user.verdict, user.proposed), ("suggest", Some("stopRestore")));
        assert!(user.reasons.contains(&"serviceRestorable"));
        let system = get("sunshine.service");
        assert_eq!((system.verdict, system.proposed), ("suggest", Some("stopRestore")));
        assert!(system.reasons.contains(&"needsPermission"));
        // The privileged helper refuses this unit: only a notification.
        let refused = get("dvo-agent.service");
        assert_eq!((refused.verdict, refused.proposed), ("suggest", Some("notify")));
        assert!(refused.reasons.contains(&"notRestorable"));
        let session = get("plasma-kwin_wayland.service");
        assert_eq!((session.verdict, session.proposed), ("protected", None));
        // Under Auto Streaming's profile the streaming service is kept.
        let streaming = Settings {
            preset: "autoStreaming".into(),
            ..Settings::default()
        };
        let list = super::list(&streaming, &streaming.effective(), &found, &rows, &History::default());
        let sunshine = list.iter().find(|c| c.unit.as_deref() == Some("sunshine.service")).unwrap();
        assert_ne!(sunshine.verdict, "suggest");
        assert_eq!(sunshine.proposed, None);
    }
}
