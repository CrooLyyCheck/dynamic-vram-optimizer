use super::{
    detection::Detected, lutris, valid_match, Matcher, Process, Settings,
};
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Suggestion {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) executable: String,
    pub(crate) matcher: Matcher,
    pub(crate) source: &'static str,
    pub(crate) used_mib: Option<u64>,
}

pub(super) fn list(
    settings: &Settings,
    found: &Detected,
    tracker: &lutris::Tracker,
    rows: &[Process],
) -> Vec<Suggestion> {
    // The selected preset decides whether to suggest and from how much VRAM.
    let preset = settings.rules();
    if !settings.enabled || !preset.suggestions {
        return Vec::new();
    }
    let mut results = Vec::new();
    let mut recognized = HashSet::new();
    let mut suggest = |source, id, name: &str, matcher, used_mib| {
        if !valid_match(name, matcher)
            || settings.profiles.iter().any(|p| {
                p.matcher == matcher
                    && if matcher == Matcher::Lutris {
                        p.executable == name
                    } else {
                        p.executable.to_lowercase() == name.to_lowercase()
                    }
            })
        {
            return;
        }
        results.push(Suggestion {
            id,
            name: name.into(),
            executable: name.into(),
            matcher,
            source,
            used_mib,
        });
    };
    let mut usage = |pids: &[u32]| {
        recognized.extend(pids.iter().copied());
        rows.iter()
            .filter(|row| pids.contains(&row.pid))
            .map(|row| row.used_mib)
            .reduce(|a, b| a + b)
    };
    if settings.auto_detect_lutris {
        for game in &found.lutris_games {
            suggest(
                "lutris",
                format!("lutris:{}", game.id),
                &game.name,
                Matcher::Lutris,
                usage(&game.pids),
            );
        }
        for (name, id) in &tracker.catalog {
            if !found.lutris_games.iter().any(|g| &g.name == name) {
                suggest(
                    "lutris",
                    format!("lutris:{id}"),
                    name,
                    Matcher::Lutris,
                    None,
                );
            }
        }
    }
    for game in &found.steam_games {
        suggest(
            "steam",
            format!("steam:{}", game.app_id),
            &game.executable,
            Matcher::Executable,
            usage(&found.steam_pids[&game.app_id]),
        );
    }
    let mut by_path = BTreeMap::<&str, u64>::new();
    for row in rows
        .iter()
        .filter(|r| r.may_close && !recognized.contains(&r.pid))
    {
        if let Some(path) = row.executable_path.as_deref() {
            *by_path.entry(path).or_default() += row.used_mib;
        }
    }
    let minimum = preset.priority_threshold_mib;
    let mut seen = HashSet::new();
    for (path, mib) in by_path {
        let name = super::basename(path);
        if mib >= minimum && seen.insert(name.to_lowercase()) {
            suggest(
                "gpu",
                format!("gpu:{name}"),
                name,
                Matcher::Executable,
                Some(mib),
            );
        }
    }
    results.sort_by_key(|s| std::cmp::Reverse(s.used_mib));
    results
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sums_by_path_and_keeps_launcher_recognition_independent_of_threshold() {
        let mut settings = Settings::default();
        let mut tracker = lutris::Tracker::default();
        tracker.catalog.insert("Example game".into(), "8".into());
        let rows = [18, 19].map(|pid| Process {
            pid,
            name: "3D".into(),
            kind: "graphics".into(),
            used_mib: 256,
            status: "readonly",
            may_close: true,
            executable_path: Some("/opt/3D".into()),
            unit: None,
        });
        let detect = |settings: &Settings| list(settings, &Detected::default(), &tracker, &rows);
        let suggestions = detect(&settings);
        assert_eq!(suggestions.len(), 2);
        assert_eq!(suggestions[0].used_mib, Some(512));
        assert_eq!(suggestions[1].source, "lutris");
        assert_eq!(suggestions[1].used_mib, None);
        settings.rules_mut().priority_threshold_mib = 1024;
        assert_eq!(detect(&settings).len(), 1);
        settings.rules_mut().suggestions = false;
        assert!(detect(&settings).is_empty());
        // Another preset keeps its own suggestion settings.
        settings.preset = "autoProductive".into();
        assert_eq!(detect(&settings).len(), 2);
    }
}
