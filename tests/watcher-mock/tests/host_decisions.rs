//! Manual host check: the user's migrated settings against the live session.
//! Services go to the mock systemctl and the copy has no app rules, so this
//! only reports detection decisions. Run explicitly with --ignored.
use serde_json::{from_value, json, to_value};
use std::time::Duration;
use watcher_check::Watcher;

#[test]
#[ignore]
fn live_session_decisions() {
    let home = std::env::var("HOME").unwrap();
    let real = std::fs::read_to_string(format!("{home}/.config/io.dynamic-vram.optimizer/settings.json")).unwrap();
    let mut settings: serde_json::Value = serde_json::from_str(&real).unwrap();
    if settings.get("appRules").is_some() {
        settings["appRules"] = json!([]);
    }
    for preset in settings["builtinPresets"].as_object_mut().into_iter().flat_map(|m| m.values_mut()) {
        preset["appRules"] = json!([]);
    }
    for preset in settings["customPresets"].as_array_mut().into_iter().flatten() {
        preset["appRules"] = json!([]);
    }
    let dir = std::env::current_dir().unwrap().join(format!("config-host-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).unwrap();
    let w = Watcher::new(dir.clone());
    w.save_settings(from_value(settings).unwrap()).unwrap();
    std::thread::sleep(Duration::from_secs(5));
    let v = to_value(w.snapshot()).unwrap();
    for vip in v["activeVips"].as_array().unwrap() {
        println!("VIP {} | source={} triggers={} reason={} phase={} gpuMib={}", vip["name"], vip["source"], vip["triggers"], vip["reason"], vip["phase"], vip["gpuMib"]);
    }
    println!("GPU {}", v["gpu"]);
    w.shutdown().unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}
