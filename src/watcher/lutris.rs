//! Lutris shortcuts often launch the same program for different titles. Only
//! a named wrapper establishes a session. Its children can outlive the wrapper.
use super::{basename, detection::Table, valid_match, Matcher, Settings};
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::env;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone, Serialize)]
pub(crate) struct Game {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) pids: Vec<u32>,
}

#[derive(Default)]
pub(super) struct Tracker {
    pub catalog: BTreeMap<String, String>, // exact title -> database id
    refresh: Option<Instant>,
    launches: HashMap<String, String>, // launch UUID -> exact title
}

fn database_paths() -> Vec<(PathBuf, &'static str)> {
    let home = env::var_os("HOME").map(PathBuf::from);
    let data = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home.as_ref().map(|p| p.join(".local/share")));
    let mut paths = Vec::new();
    if let Some(data) = data {
        paths.push((data.join("lutris/pga.db"), ""));
    }
    if let Some(home) = home {
        paths.push((
            home.join(".var/app/net.lutris.Lutris/data/lutris/pga.db"),
            "flatpak:",
        ));
    }
    paths
}

fn installed(path: &Path) -> rusqlite::Result<Vec<(String, i64)>> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(Duration::from_millis(50))?;
    let mut query = db.prepare("SELECT name, id FROM games WHERE installed = 1 ORDER BY id")?;
    let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    rows.collect()
}

pub(super) fn title(args: &[u8]) -> Option<String> {
    let mut argv = args.split(|&v| v == 0).map(std::str::from_utf8);
    let first = argv.next()?.ok()?;
    // setproctitle may replace the whole argv/environment region. Older
    // installations without that module leave the original argv intact.
    let name = if let Some(title) = first.strip_prefix("lutris-wrapper: ") {
        title
    } else {
        let script = if basename(first).starts_with("python") {
            argv.next()?.ok()?
        } else {
            first
        };
        if basename(script) != "lutris-wrapper" {
            return None;
        }
        argv.next()?.ok()?
    };
    valid_match(name, Matcher::Lutris).then(|| name.to_owned())
}

pub(super) fn uuid(env: &[u8]) -> Option<String> {
    let value = env
        .split(|&v| v == 0)
        .find_map(|s| s.strip_prefix(b"LUTRIS_GAME_UUID="))?;
    let id = std::str::from_utf8(value).ok()?;
    (!id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        .then(|| id.to_owned())
}

impl Tracker {
    pub fn refresh(&mut self) {
        if self.refresh.is_some_and(|at| Instant::now() < at) {
            return;
        }
        self.refresh = Some(Instant::now() + Duration::from_secs(60));
        let mut catalog = BTreeMap::new();
        for (path, prefix) in database_paths() {
            if path.is_file() {
                let Ok(entries) = installed(&path) else {
                    continue;
                };
                for (title, id) in entries {
                    if valid_match(&title, Matcher::Lutris) {
                        catalog
                            .entry(title)
                            .or_insert_with(|| format!("{prefix}{id}"));
                    }
                }
            }
        }
        self.catalog = catalog;
    }

    pub fn tracking(&self) -> bool {
        !self.launches.is_empty()
    }

    pub fn games(&mut self, table: &Table, settings: &Settings) -> Vec<Game> {
        let mut groups = BTreeMap::<String, Vec<u32>>::new();
        for (&pid, entry) in &table.entries {
            let Some(title) = &entry.title else { continue };
            if !self.catalog.is_empty()
                && !self.catalog.contains_key(title)
                && !settings
                    .profiles
                    .iter()
                    .any(|p| p.matcher == Matcher::Lutris && &p.executable == title)
            {
                continue;
            }
            groups.entry(title.clone()).or_default().push(pid);
        }
        // Some wrappers erase their own environment. Learn the UUID from the
        // child in that case, then follow detached processes by UUID too.
        for (title, roots) in &groups {
            for pid in table.descendants(roots) {
                if let Some(uuid) = &table.entries[&pid].uuid {
                    self.launches.insert(uuid.clone(), title.clone());
                }
            }
        }
        let mut current = HashMap::new();
        for (&pid, entry) in &table.entries {
            if let Some(uuid) = &entry.uuid {
                if let Some(title) = self.launches.get(uuid) {
                    current.insert(uuid.clone(), title.clone());
                    groups.entry(title.clone()).or_default().push(pid);
                }
            }
        }
        self.launches = current;
        groups
            .into_iter()
            .map(|(name, roots)| Game {
                id: self
                    .catalog
                    .get(&name)
                    .cloned()
                    .unwrap_or_else(|| format!("title:{name}")),
                name,
                pids: table.descendants(&roots),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_wrapper_titles_without_launcher_guessing() {
        assert_eq!(
            title(b"lutris-wrapper: Fortnite\0\0").as_deref(),
            Some("Fortnite")
        );
        assert_eq!(title(b"/usr/bin/python3\0/usr/share/lutris/bin/lutris-wrapper\0Forza Horizon 6\00\00\0xodus\0").as_deref(), Some("Forza Horizon 6"));
        assert_eq!(
            title(b"lutris-wrapper: Grand Theft Auto VI\0").as_deref(),
            Some("Grand Theft Auto VI")
        );
        for line in [
            b"Epic.AppImage\0Fortnite\0".as_slice(),
            b"xodus\0launch-game\0123\0",
            b"sh\0run.sh\0",
            b"echo\0lutris-wrapper: Fortnite\0",
        ] {
            assert!(title(line).is_none());
        }
        assert_eq!(
            uuid(b"X=1\0LUTRIS_GAME_UUID=ab3-15\0").as_deref(),
            Some("ab3-15")
        );
    }
}
