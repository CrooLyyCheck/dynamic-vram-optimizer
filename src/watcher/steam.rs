use super::basename;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Runtime {
    Native,
    Proton,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Game {
    pub(crate) app_id: u32,
    pub(crate) executable: String,
    pub(crate) runtime: Runtime,
}

pub(super) fn candidate(executable: &Path) -> Option<Runtime> {
    let name = executable.file_name()?.to_str()?;
    match name {
        "wine" | "wine64" | "wine-preloader" | "wine64-preloader" => Some(Runtime::Proton),
        "reaper" | "pressure-vessel-wrap" | "pv-adverb" | "srt-bwrap" => None,
        _ if executable.to_str()?.contains("/steamapps/common/") => Some(Runtime::Native),
        _ => None,
    }
}

fn app_id(environment: &[u8]) -> Option<u32> {
    [b"SteamAppId=".as_slice(), b"STEAM_COMPAT_APP_ID="]
        .into_iter()
        .filter_map(|key| value(environment, key))
        .filter_map(|id| id.parse().ok())
        .find(|&id| id > 0)
}

fn value<'a>(environment: &'a [u8], key: &[u8]) -> Option<&'a str> {
    std::str::from_utf8(
        environment
            .split(|&byte| byte == 0)
            .find_map(|line| line.strip_prefix(key))?,
    )
    .ok()
}

pub(super) fn windows_game(first_argument: &str) -> Option<&str> {
    let executable = basename(first_argument);
    let name = executable.to_ascii_lowercase();
    let argument = first_argument.to_ascii_lowercase().replace('\\', "/");
    if !name.ends_with(".exe")
        || matches!(
            name.as_str(),
            "conhost.exe"
                | "cefsharp.browsersubprocess.exe"
                | "crashpad_handler.exe"
                | "explorer.exe"
                | "node.exe"
                | "qtwebengineprocess.exe"
                | "unitycrashhandler32.exe"
                | "unitycrashhandler64.exe"
                | "plugplay.exe"
                | "rpcss.exe"
                | "services.exe"
                | "start.exe"
                | "steam.exe"
                | "steamwebhelper.exe"
                | "svchost.exe"
                | "wineboot.exe"
                | "wineconsole.exe"
                | "winedevice.exe"
                | "winemenubuilder.exe"
        )
        || argument.contains("/windows/system32/")
        || argument.contains("/windows/syswow64/")
    {
        return None;
    }
    Some(executable)
}

pub(super) fn identify(
    runtime: Runtime,
    executable: &Path,
    first_argument: &str,
    environment: &[u8],
) -> Option<Game> {
    let app_id = app_id(environment)?;
    let name = match runtime {
        Runtime::Native => {
            let install = Path::new(value(environment, b"STEAM_COMPAT_INSTALL_PATH=")?);
            if !install.is_absolute() || !executable.starts_with(install) {
                return None;
            }
            executable.file_name()?.to_str()?
        }
        Runtime::Proton => {
            value(environment, b"STEAM_COMPAT_DATA_PATH=").filter(|path| !path.is_empty())?;
            value(environment, b"WINEPREFIX=").filter(|path| !path.is_empty())?;
            windows_game(first_argument)?
        }
    };
    Some(Game {
        app_id,
        executable: name.into(),
        runtime,
    })
}

pub(super) fn keep_game(games: &mut BTreeMap<u32, Game>, game: Game) {
    games
        .entry(game.app_id)
        .and_modify(|previous| {
            // On mixed launches Windows game processes take precedence over Linux
            // helpers. Keep the representative executable stable across scans.
            if (previous.runtime == Runtime::Native && game.runtime == Runtime::Proton)
                || (game.runtime == previous.runtime && game.executable < previous.executable)
            {
                *previous = game.clone();
            }
        })
        .or_insert(game);
}

#[cfg(test)]
mod tests {
    use super::*;
    const CS2: &[u8] = b"SteamAppId=730\0STEAM_COMPAT_INSTALL_PATH=/games/steamapps/common/CS2\0STEAM_COMPAT_APP_ID=730\0STEAM_COMPAT_DATA_PATH=/some/compatdata/730\0";
    const PROTON: &[u8] = b"SteamAppId=42\0STEAM_COMPAT_DATA_PATH=/games/compatdata/42\0WINEPREFIX=/games/compatdata/42/pfx\0";

    #[test]
    fn native_game_keeps_its_label_despite_steam_compat_variables() {
        let path = Path::new("/games/steamapps/common/CS2/game/bin/linuxsteamrt64/cs2");
        let game = identify(candidate(path).unwrap(), path, "./cs2", CS2).unwrap();
        assert_eq!(game.app_id, 730);
        assert!(game.runtime == Runtime::Native);
        assert!(identify(Runtime::Native, path, "./cs2", b"SteamAppId=730\0").is_none());
        let helper = Path::new("/games/steamapps/common/SteamLinuxRuntime_sniper/srt-bwrap");
        assert!(candidate(helper).is_none());
        assert!(identify(Runtime::Native, helper, "", CS2).is_none());
    }

    #[test]
    fn proton_game_ignores_wine_helpers_and_plain_wine() {
        let wine = Path::new("/steam/steamapps/common/Proton/files/bin/wine64-preloader");
        let game = identify(
            candidate(wine).unwrap(),
            wine,
            r"Z:\Games\Example Game.EXE",
            PROTON,
        )
        .unwrap();
        assert!(game.runtime == Runtime::Proton);
        assert_eq!(game.executable, "Example Game.EXE");
        for name in [
            r"C:\windows\system32\services.exe",
            "explorer.exe",
            "srt-bwrap",
            "wine",
        ] {
            assert!(
                identify(Runtime::Proton, wine, name, PROTON).is_none(),
                "{name}"
            );
        }
        assert!(identify(Runtime::Proton, wine, "Example Game.exe", CS2).is_none());
        assert!(identify(
            Runtime::Proton,
            wine,
            "Example Game.exe",
            b"WINEPREFIX=/path\0"
        )
        .is_none());
    }
}
