use std::fs;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::time::{Duration, Instant};
use watcher_check::Watcher;

#[test]
fn detects_native_steam_and_proton_fixtures() {
    let path = std::env::current_dir().unwrap().join(format!("steam-test-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let install = path.join("steamapps/common/Test");
    fs::create_dir_all(&install).unwrap();
    let native_bin = install.join("test-native");
    fs::copy("/usr/bin/sleep", &native_bin).unwrap();
    let mut native = Command::new(native_bin).arg("30")
        .env("SteamAppId", "730")
        .env("STEAM_COMPAT_INSTALL_PATH", &install)
        .spawn().unwrap();
    let fixture = path.join("wine64-preloader");
    fs::copy("/usr/bin/sleep", &fixture).unwrap();
    let start = |name| Command::new(&fixture)
        .arg0(name)
        .arg("30")
        .env("SteamAppId", "123456789")
        .env("STEAM_COMPAT_DATA_PATH", "/fixture/compatdata/123456789")
        .env("WINEPREFIX", "/fixture/compatdata/123456789/pfx")
        .spawn().unwrap();
    let mut game = start(r"Z:\Games\Example Game.exe");
    let mut helper = start(r"C:\windows\system32\services.exe");
    let watcher = Watcher::new(path.join("config"));
    let sample = || serde_json::to_value(watcher.snapshot()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let initial = loop {
        let v = sample();
        if v["steamGames"].as_array().is_some_and(|games| games.len() == 2) { break v; }
        assert!(Instant::now() < deadline, "Steam detection timed out: {}", v["steamGames"]);
        std::thread::sleep(Duration::from_millis(50));
    };
    println!("Steam detections: {}", initial["steamGames"]);
    assert_eq!(initial["activeProfiles"].as_array().unwrap().len(), 0);
    assert_eq!(initial["settings"]["applyPresetToSteamGames"], false);
    let list = initial["steamGames"].as_array().unwrap();
    assert!(list.iter().any(|g| g["runtime"] == "native" && g["appId"] == 730));
    assert!(list.iter().any(|g| g["runtime"] == "proton" && g["appId"] == 123456789 && g["executable"] == "Example Game.exe"));
    game.kill().unwrap();
    game.wait().unwrap();
    watcher.set_manual(false).unwrap();
    std::thread::sleep(Duration::from_millis(150));
    assert!(!sample()["steamGames"].as_array().unwrap().iter().any(|g| g["appId"] == 123456789));
    native.kill().unwrap();
    native.wait().unwrap();
    helper.kill().unwrap();
    helper.wait().unwrap();
    watcher.shutdown().unwrap();
    fs::remove_dir_all(path).unwrap();
}
