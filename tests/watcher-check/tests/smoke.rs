use serde_json::*;
use std::time::Duration;
use watcher_check::Watcher;
#[test]
fn smoke() {
    let path = std::env::current_dir()
        .unwrap()
        .join(format!("test-config-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    let w = Watcher::new(path.clone());
    let snapshot = || serde_json::to_value(w.snapshot()).unwrap();
    w.set_manual(true).unwrap();
    let v = snapshot();
    assert!(v["manual"].as_bool().unwrap());
    assert_eq!(v["settings"]["preset"], "manual");
    println!(
        "gpu: {:?}; services: {:?}; error {:?}; processes {:?}",
        v["gpu"],
        v["services"],
        v["error"],
        v["processes"].as_array().unwrap().len()
    );
    assert!(v["gpu"]["totalMib"].as_u64().unwrap() > 0);
    // 0.3.0: only services with a rule or an open recovery record are listed.
    assert_eq!(v["services"].as_array().unwrap().len(), 0);
    let mut settings = v["settings"].clone();
    settings["profiles"] =
        json!([{"id":"test","name":"read-only matching","executable":"systemd","enabled":true}]);
    settings["alertBelowMib"] = json!(1048576);
    w.save_settings(from_value(settings.clone()).unwrap())
        .unwrap();
    w.set_manual(false).unwrap();
    let v = snapshot();
    println!(
        "events: {:?}; matches: {:?}",
        v["events"], v["activeProfiles"]
    );
    assert_eq!(v["activeProfiles"], json!(["test"]));
    assert_eq!(
        v["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["severity"] == "notice"
                && e["message"].as_str().unwrap().starts_with("Mało wolnej pamięci VRAM"))
            .count(),
        1
    );
    w.set_window_visible(false);
    w.set_manual(false).unwrap();
    assert_eq!(snapshot()["processes"], json!([]));
    settings["enabled"] = json!(false);
    w.save_settings(from_value(settings.clone()).unwrap())
        .unwrap();
    assert!(w.set_manual(true).is_err());
    assert_eq!(snapshot()["activeProfiles"], json!([]));
    w.shutdown().unwrap();
    let w = Watcher::new(path.clone());
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(
        serde_json::to_value(w.snapshot()).unwrap()["settings"],
        settings
    );
    w.shutdown().unwrap();
    std::fs::remove_dir_all(path).unwrap();
}
