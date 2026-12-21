use serde_json::{from_value, json, to_value};
use std::fs;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use watcher_check::Watcher;

struct Wrappers(Vec<Child>);
impl Drop for Wrappers {
    fn drop(&mut self) {
        for child in &mut self.0 {
            let _ = child.wait();
        }
    }
}

#[test]
fn detects_three_actual_lutris_wrappers_and_a_non_game_vip_together() {
    let path = std::env::current_dir().unwrap().join(format!("launcher-check-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let w = Watcher::new(path.join("config"));
    let snapshot = || to_value(w.snapshot()).unwrap();
    let mut settings = snapshot()["settings"].clone();
    settings["intervalSeconds"] = json!(1);
    settings["preset"] = json!("custom");
    settings["profiles"] = json!([
        {"id":"fortnite", "name":"Fortnite", "executable":"Fortnite", "matcher":"lutris", "enabled":true},
        {"id":"forza", "name":"Forza Horizon 6", "executable":"Forza Horizon 6", "matcher":"lutris", "enabled":true},
        {"id":"gta", "name":"Grand Theft Auto VI", "executable":"Grand Theft Auto VI", "matcher":"lutris", "enabled":true},
        {"id":"desktop", "name":"Desktop test", "executable":"vip-dvo-fixture", "enabled":true}
    ]);
    w.save_settings(from_value(settings).unwrap()).unwrap();
    let fixture = path.join("vip-dvo-fixture");
    fs::copy("/usr/bin/sleep", &fixture).unwrap();
    let mut running = Wrappers(Vec::new());
    for (index, name) in ["Fortnite", "Forza Horizon 6", "Grand Theft Auto VI"].iter().enumerate() {
        let child = Command::new("/usr/share/lutris/bin/lutris-wrapper")
            .args([name, &"0", &"0", &"/usr/bin/sleep", &"6"])
            .env("LUTRIS_GAME_UUID", format!("f0f00ffc-ecf3-4753-b0d7-{index:012}"))
            .env("LUTRIS_RETURN_CODE_FILE", path.join(format!("wrapper-{index}")))
            .stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        running.0.push(child);
    }
    running.0.push(Command::new(fixture).arg("6").spawn().unwrap());
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let s = snapshot();
        let vips = s["activeVips"].as_array().unwrap();
        if vips.len() >= 4 {
            println!("Detected titles and app: {}", s["activeVips"]);
            assert!(s["lutrisGames"].as_array().unwrap().iter().any(|g| g["name"] == "Fortnite" && g["id"] == "2"));
            assert!(s["lutrisGames"].as_array().unwrap().iter().any(|g| g["name"] == "Forza Horizon 6" && g["id"] == "19"));
            assert!(s["lutrisGames"].as_array().unwrap().iter().any(|g| g["name"] == "Grand Theft Auto VI" && g["id"] == "1"));
            assert!(vips.iter().any(|vip| vip["id"] == "profile:desktop" && vip["source"] == "process" && vip["triggers"] == true));
            w.shutdown().unwrap();
            drop(running);
            fs::remove_dir_all(path).unwrap();
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("Detection timeout: {}", snapshot()["activeVips"]);
}
