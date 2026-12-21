use crate::text::Lang;
use rusqlite::{Connection, OpenFlags};
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) const APP_ID: &str = "io.dynamic-vram.optimizer";
pub(crate) const APP_NAME: &str = "Dynamic VRAM Optimizer";

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "system" => Some(Self::System),
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }

    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

pub(crate) fn write_pref(directory: &Path, name: &str, value: &str) -> Result<(), String> {
    fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    let target = directory.join(name);
    let temporary = target.with_extension("native-tmp");
    fs::write(&temporary, value).map_err(|e| e.to_string())?;
    fs::rename(temporary, target).map_err(|e| e.to_string())
}

fn webkit_pref(db: &Connection, key: &str) -> Option<String> {
    let blob: Vec<u8> = db
        .query_row("SELECT value FROM ItemTable WHERE key = ?1", [key], |r| {
            r.get(0)
        })
        .ok()?;
    if blob.len() > 64 || blob.len() % 2 != 0 {
        return None;
    }
    String::from_utf16(
        &blob
            .chunks_exact(2)
            .map(|p| u16::from_le_bytes([p[0], p[1]]))
            .collect::<Vec<_>>(),
    )
    .ok()
}

pub(crate) fn load(directory: &Path, data: &Path) -> (Lang, Theme) {
    let lang = fs::read_to_string(directory.join("ui-language"))
        .ok()
        .and_then(|v| Lang::parse(&v));
    let theme = fs::read_to_string(directory.join("ui-theme"))
        .ok()
        .and_then(|v| Theme::parse(&v));
    if let (Some(lang), Some(theme)) = (lang, theme) {
        return (lang, theme);
    }
    let old = Connection::open_with_flags(
        data.join("localstorage/tauri_localhost_0.localstorage"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .ok();
    let legacy = |key| old.as_ref().and_then(|db| webkit_pref(db, key));
    (
        lang.or_else(|| Lang::parse(&legacy("dvo-language")?))
            .unwrap_or_default(),
        theme
            .or_else(|| Theme::parse(&legacy("dvo-theme")?))
            .unwrap_or_default(),
    )
}

fn autostart_path() -> PathBuf {
    gtk::glib::user_config_dir()
        .join("autostart")
        .join(format!("{APP_ID}.desktop"))
}

pub(crate) fn autostart() -> bool {
    autostart_path().is_file()
}

pub(crate) fn set_autostart(enabled: bool) -> Result<(), String> {
    let path = autostart_path();
    if !enabled {
        return match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("Nie można wyłączyć autostartu: {error}")),
        };
    }
    let exe = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok())
        .filter(|file| file.is_absolute() && file.is_file())
        .ok_or("Nie udało się ustalić położenia aplikacji.")?;
    let exe = exe
        .to_str()
        .filter(|s| !s.chars().any(char::is_control))
        .ok_or("Ścieżka zawiera nieobsługiwane znaki.")?;
    let mut escaped = String::new();
    for c in exe.chars() {
        match c {
            '\\' => escaped.push_str("\\\\\\\\"),
            '"' | '$' | '`' => {
                escaped.push_str("\\\\");
                escaped.push(c);
            }
            '%' => escaped.push_str("%%"),
            _ => escaped.push(c),
        }
    }
    let entry = format!("[Desktop Entry]\nType=Application\nName={APP_NAME}\nExec=\"{escaped}\" --background\nTerminal=false\n");
    write_pref(
        path.parent().unwrap(),
        path.file_name().unwrap().to_str().unwrap(),
        &entry,
    )
}

pub(crate) fn diagnostics() -> (String, String) {
    let os = fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|release| {
            release.lines().find_map(|line| {
                line.strip_prefix("PRETTY_NAME=")
                    .map(|name| name.trim_matches(['"', '\'']).to_owned())
            })
        })
        .unwrap_or_else(|| "Linux".into());
    let kernel = fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| s.trim().to_owned())
        .unwrap_or_else(|_| "—".into());
    (os, kernel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_old_webkit_utf16le_preferences() {
        let db = Connection::open_in_memory().unwrap();
        db.execute(
            "CREATE TABLE ItemTable (key TEXT PRIMARY KEY, value BLOB)",
            [],
        )
        .unwrap();
        for (key, value) in [("dvo-theme", "dark"), ("dvo-language", "en")] {
            let bytes: Vec<_> = value.encode_utf16().flat_map(u16::to_le_bytes).collect();
            db.execute(
                "INSERT INTO ItemTable VALUES (?1, ?2)",
                rusqlite::params![key, bytes],
            )
            .unwrap();
        }
        assert!(Theme::parse(&webkit_pref(&db, "dvo-theme").unwrap()) == Some(Theme::Dark));
        assert_eq!(
            Lang::parse(&webkit_pref(&db, "dvo-language").unwrap()),
            Some(Lang::En)
        );
        assert!(webkit_pref(&db, "unknown").is_none());
    }
}
