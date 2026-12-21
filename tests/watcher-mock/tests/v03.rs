//! 0.3.0 behavior against a mock systemctl and harmless test processes.
//! No real service is touched; closed targets are copies of /usr/bin/sleep.
use serde_json::{from_value, json, to_value, Value};
use std::fs;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use watcher_check::{LaunchTarget, Watcher};

struct Kids(Vec<Child>);
impl Drop for Kids {
    fn drop(&mut self) {
        for child in &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn setup(tag: &str) -> (PathBuf, PathBuf) {
    let config = std::env::current_dir()
        .unwrap()
        .join(format!("config-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&config);
    fs::create_dir(&config).unwrap();
    let bin = std::env::temp_dir().join(format!("dvo-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&bin);
    fs::create_dir(&bin).unwrap();
    fs::create_dir_all("state").unwrap();
    fs::write("state/log", "").unwrap();
    fs::write("state/plasmazones.service", "active 30 20").unwrap();
    fs::write("state/sunshine-prelogin.service", "active 30 20").unwrap();
    (config, bin)
}

fn copy(bin: &Path, name: &str) -> PathBuf {
    let file = bin.join(name);
    fs::copy("/usr/bin/sleep", &file).unwrap();
    fs::canonicalize(file).unwrap()
}

/// Start a process outside the test's own tree: the watcher protects its
/// own descendants, as the real app does. Returns the detached PID.
fn detached(program: &Path, arg: &str, ignore_term: bool) -> u32 {
    let trap = if ignore_term { "trap '' TERM; " } else { "" };
    let out = Command::new("/bin/sh")
        .arg("-c")
        .arg(format!("{trap}\"$0\" \"$1\" >/dev/null 2>&1 & echo $!"))
        .arg(program)
        .arg(arg)
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().parse().unwrap()
}

fn alive(pid: u32) -> bool {
    fs::read_to_string(format!("/proc/{pid}/stat"))
        .is_ok_and(|s| !matches!(s.rsplit(')').next().unwrap_or("").split_whitespace().next(), Some("Z") | Some("X")))
}

fn kill(pid: u32) {
    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
    }
}

fn log() -> String {
    fs::read_to_string("state/log").unwrap_or_default()
}

fn wait_for(w: &Watcher, what: &str, secs: u64, test: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        let v = to_value(w.snapshot()).unwrap();
        if test(&v) {
            return v;
        }
        if Instant::now() > deadline {
            panic!("timeout waiting for {what}: vips={} prepare={} events={}", v["activeVips"], v["prepare"], v["events"]);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn forza(v: &Value) -> Option<&Value> {
    v["activeVips"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["name"] == "Forza Horizon 6" && x["source"] == "lutris")
}

fn events(v: &Value) -> String {
    v["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["message"].as_str().unwrap().to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The reported FH6 case reproduced with a Lutris-style wrapper title:
/// detected but skipped while Lutris-as-VIP is off; after changing the
/// option the same session becomes VIP and an accepted rule really closes
/// a harmless target. Services are restored after the session.
#[test]
fn lutris_session_skip_reason_then_rule_on_harmless_target() {
    let (config, bin) = setup("fh6");
    let wrapper = copy(&bin, "wrapper-fixture");
    let target = copy(&bin, "dvo-harmless-target");
    let w = Watcher::new(config.clone());
    let mut settings = to_value(w.snapshot()).unwrap()["settings"].clone();
    settings["intervalSeconds"] = json!(1);
    settings["preset"] = json!("autoGaming");
    settings["autoDetectLutris"] = json!(true);
    settings["applyPresetToLutrisGames"] = json!(false);
    settings["appRules"] = json!([{"id":"t","name":"Harmless target","executablePath":target,"action":"close"}]);
    settings["serviceRules"] = json!([{"unit":"plasmazones.service","scope":"user","action":"stopRestore"}]);
    w.save_settings(from_value(settings.clone()).unwrap()).unwrap();
    let mut kids = Kids(vec![]);
    let target_pid = detached(&target, "120", false);
    kids.0.push(
        Command::new(&wrapper)
            .arg0("lutris-wrapper: Forza Horizon 6")
            .arg("120")
            .spawn()
            .unwrap(),
    );
    let v = wait_for(&w, "FH6 detection", 8, |v| forza(v).is_some());
    let session = forza(&v).unwrap().clone();
    let forza_vip = &session;
    assert_eq!(forza_vip["triggers"], false);
    assert_eq!(forza_vip["reason"], "sourceDisabled");
    assert_eq!(forza_vip["phase"], "launcher");
    std::thread::sleep(Duration::from_millis(1500));
    assert!(alive(target_pid), "target must not be closed");
    assert_eq!(log(), "", "no service change without automation");
    let text = events(&to_value(w.snapshot()).unwrap());
    assert!(text.contains("Wykryto · Forza Horizon 6 · Lutris · pominięto"), "{text}");
    println!("Skipped decision: {}", forza_vip);

    settings["applyPresetToLutrisGames"] = json!(true);
    w.save_settings(from_value(settings.clone()).unwrap()).unwrap();
    let v = wait_for(&w, "VIP", 6, |v| forza(v).is_some_and(|x| x["triggers"] == true));
    assert_eq!(forza(&v).unwrap()["reason"], "presetSource");
    let deadline = Instant::now() + Duration::from_secs(6);
    while alive(target_pid) {
        assert!(Instant::now() < deadline, "harmless target was not closed");
        std::thread::sleep(Duration::from_millis(100));
    }
    let v = wait_for(&w, "exit outcome", 6, |v| {
        v["episodes"][0]["outcomes"].as_array().unwrap().iter().any(|o| o["result"] == "exited")
    });
    let episode = &v["episodes"][0];
    let phases: Vec<_> = episode["measurements"].as_array().unwrap().iter().map(|m| m["phase"].as_str().unwrap()).collect();
    assert!(phases.starts_with(&["beforeRules"]), "{phases:?}");
    assert!(phases.contains(&"targetsDone"), "{phases:?}");
    assert_eq!(log(), "plasmazones.service stop\n");
    let text = events(&v);
    assert!(text.contains("Zmiana decyzji · Forza Horizon 6 · VIP z aktywnym presetem"), "{text}");
    assert!(text.contains("Harmless target · Proces zakończony."), "{text}");
    println!("Episode: {}", episode);

    // Ending the session restores only what Optimizer stopped.
    kids.0[0].kill().unwrap();
    kids.0[0].wait().unwrap();
    let v = wait_for(&w, "restore", 8, |v| v["episodes"][0]["ended"].is_number());
    assert_eq!(log(), "plasmazones.service stop\nplasmazones.service start\n");
    // A short Lutris session without any GPU process is reported as a
    // launcher that ended before the game, not as a normal session end.
    let text = events(&v);
    assert!(text.contains("Forza Horizon 6 · Sesja Lutris zakończyła się po"), "{text}");
    w.shutdown().unwrap();
    drop(kids);
    fs::remove_dir_all(config).unwrap();
    fs::remove_dir_all(bin).unwrap();
}

/// Several simultaneous VIPs keep rules until the last one ends; an Auto
/// Streaming preset never stops a streaming service even with a stop rule.
#[test]
fn multiple_vips_and_streaming_protection() {
    let (config, bin) = setup("multi");
    let game = copy(&bin, "MultiGameA");
    let editor = copy(&bin, "MultiEditorB");
    let w = Watcher::new(config.clone());
    let mut settings = to_value(w.snapshot()).unwrap()["settings"].clone();
    settings["intervalSeconds"] = json!(1);
    settings["preset"] = json!("autoStreaming");
    settings["serviceRules"] = json!([
        {"unit":"plasmazones.service","scope":"user","action":"stopRestore"},
        {"unit":"sunshine-prelogin.service","scope":"system","action":"stopRestore"}
    ]);
    settings["profiles"] = json!([
        {"id":"a","name":"Game A","executable":"MultiGameA","enabled":true},
        {"id":"b","name":"Editor B","executable":"MultiEditorB","enabled":true}
    ]);
    w.save_settings(from_value(settings).unwrap()).unwrap();
    let mut a = Command::new(&game).arg("2").spawn().unwrap();
    let mut b = Command::new(&editor).arg("5").spawn().unwrap();
    let v = wait_for(&w, "two VIPs", 6, |v| v["activeProfiles"].as_array().unwrap().len() == 2);
    assert!(v["activeVips"].as_array().unwrap().iter().all(|x| x["triggers"] == true));
    wait_for(&w, "stop", 6, |_| log().contains("plasmazones.service stop"));
    a.wait().unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(log(), "plasmazones.service stop\n", "one VIP still runs");
    b.wait().unwrap();
    let v = wait_for(&w, "restore after last VIP", 8, |_| log().contains("start"));
    assert_eq!(log(), "plasmazones.service stop\nplasmazones.service start\n");
    assert!(events(&v).contains("Sunshine · Pominięto zatrzymanie: usługa jest chroniona (streaming)"), "{}", events(&v));
    w.shutdown().unwrap();
    fs::remove_dir_all(config).unwrap();
    fs::remove_dir_all(bin).unwrap();
}

/// Cancelling a prepared launch while a target still runs restores the
/// stopped service and starts nothing. Without NVML the launch is ready
/// once targets exit and the decision notes the missing GPU data.
#[test]
fn prepared_launch_cancel_and_complete_without_gpu_data() {
    let (config, bin) = setup("prep");
    let stubborn = copy(&bin, "dvo-stubborn-target");
    let polite = copy(&bin, "dvo-polite-target");
    let game = copy(&bin, "dvo-prepared-game");
    let w = Watcher::new(config.clone());
    let mut settings = to_value(w.snapshot()).unwrap()["settings"].clone();
    settings["intervalSeconds"] = json!(2);
    settings["preset"] = json!("manual");
    settings["prepareTimeoutSeconds"] = json!(30);
    settings["appRules"] = json!([
        {"id":"s","name":"Stubborn","executablePath":stubborn,"action":"close"},
        {"id":"p","name":"Polite","executablePath":polite,"action":"close"}
    ]);
    settings["serviceRules"] = json!([{"unit":"plasmazones.service","scope":"user","action":"stopRestore"}]);
    w.save_settings(from_value(settings).unwrap()).unwrap();
    let stubborn_pid = detached(&stubborn, "60", true);
    std::thread::sleep(Duration::from_millis(300));
    let target = LaunchTarget::Program { path: game.to_str().unwrap().into(), args: vec!["3".into()] };
    let json_target: LaunchTarget = from_value(json!({"kind":"program","path":game,"args":["3"]})).unwrap();
    w.prepare_launch(json_target).unwrap();
    assert!(w.prepare_launch(target).is_err(), "only one preparation at a time");
    let v = wait_for(&w, "preparing", 4, |v| v["prepare"]["phase"] == "preparing" && v["prepare"]["pending"] == true);
    assert!(log().contains("plasmazones.service stop"));
    println!("Preparing: {}", v["prepare"]);
    w.cancel_prepare().unwrap();
    let v = wait_for(&w, "cancel restore", 6, |v| v["prepare"].is_null() && log().contains("start"));
    assert_eq!(log(), "plasmazones.service stop\nplasmazones.service start\n");
    assert!(v["episodes"][0]["cancelled"] == true);
    assert!(!v["activeVips"].as_array().unwrap().iter().any(|x| x["source"] == "launched"));
    assert!(events(&v).contains("Anulowano przygotowanie"));
    assert!(alive(stubborn_pid), "SIGTERM was ignored, nothing escalates");
    kill(stubborn_pid);

    // Complete run: the polite target exits, then the program starts and is
    // adopted as VIP until it exits; then the service is restored.
    fs::write("state/log", "").unwrap();
    fs::write("state/plasmazones.service", "active 30 20").unwrap();
    let polite_pid = detached(&polite, "60", false);
    std::thread::sleep(Duration::from_millis(300));
    let started = Instant::now();
    w.prepare_launch(from_value(json!({"kind":"program","path":game,"args":["3"]})).unwrap()).unwrap();
    let v = wait_for(&w, "launched VIP", 15, |v| {
        v["activeVips"].as_array().unwrap().iter().any(|x| x["source"] == "launched" && x["triggers"] == true)
    });
    assert!(!alive(polite_pid), "target exited before launch");
    let episode = &v["episodes"][0];
    let phases: Vec<_> = episode["measurements"].as_array().unwrap().iter().map(|m| m["phase"].as_str().unwrap()).collect();
    assert_eq!(&phases[..4], ["beforeRules", "targetsDone", "ready", "launched"], "{episode}");
    assert!(episode["measurements"][0]["freeMib"].is_null(), "no NVML in this environment");
    println!("Prepared episode after {:?}: {}", started.elapsed(), episode);
    let v = wait_for(&w, "restore after launched program", 12, |v| v["episodes"][0]["ended"].is_number());
    assert_eq!(log(), "plasmazones.service stop\nplasmazones.service start\n");
    assert!(events(&v).contains("Gotowe po"), "{}", events(&v));
    w.shutdown().unwrap();
    fs::remove_dir_all(config).unwrap();
    fs::remove_dir_all(bin).unwrap();
}

/// 0.2.0 configuration with an open recovery record: migrated without new
/// automation, the record is honored after a restart of the application.
#[test]
fn migration_from_0_2_0_and_restore_after_restart() {
    let (config, _bin) = setup("migrate");
    fs::write(
        config.join("settings.json"),
        r#"{"enabled":true,"preset":"local","intervalSeconds":3,"alertBelowMib":1024,
        "autoDetectSteam":true,"applyPresetToSteamGames":true,"autoDetectLutris":true,
        "applyPresetToLutrisGames":false,"suggestionsEnabled":true,"suggestionLevel":"normal",
        "appRules":[],"rules":{"plasmazones":"stopRestore","sunshine":"notify"},
        "profiles":[{"id":"x","name":"Old","executable":"old-game","enabled":true}]}"#,
    )
    .unwrap();
    // Optimizer stopped PlasmaZones, then the app was killed.
    fs::write("state/plasmazones.service", "inactive 30 40").unwrap();
    fs::write(
        config.join("restore-plasmazones.json"),
        fs::read_to_string("/proc/sys/kernel/random/boot_id")
            .map(|boot| json!({"boot": boot, "active_since": 30, "inactive_since": 40}).to_string())
            .unwrap(),
    )
    .unwrap();
    let w = Watcher::new(config.clone());
    // The mock logs before systemctl exits; also wait for the journal removal.
    let record = config.join("restore-plasmazones.json");
    let v = wait_for(&w, "restore", 6, |_| log().contains("start") && !record.exists());
    assert_eq!(log(), "plasmazones.service start\n");
    assert!(!config.join("restore-plasmazones.json").exists());
    let s = &v["settings"];
    assert_eq!(s["preset"], "autoGaming");
    assert_eq!(s["version"], 6);
    assert_eq!(s["applyPresetToLutrisGames"], false);
    assert_eq!(s["applyPresetToProcesses"], false);
    assert!(s.get("serviceRules").is_none());
    for id in ["autoGaming", "autoProductive", "autoUniversal", "autoStreaming", "manual"] {
        assert_eq!(s["builtinPresets"][id]["serviceRules"][0]["unit"], "plasmazones.service");
    }
    assert!(s.get("rules").is_none());
    assert!(config.join("settings-0.2.0.json").exists());
    let saved: Value = serde_json::from_str(&fs::read_to_string(config.join("settings.json")).unwrap()).unwrap();
    assert_eq!(saved["preset"], "autoGaming");
    w.shutdown().unwrap();
    fs::remove_dir_all(config).unwrap();
}

/// Launcher integration (Lutris/Steam pre-launch command): without the
/// user's consent the request returns at once and nothing is closed; with
/// consent it answers "ready" only after the accepted rule's target exited.
#[test]
fn launcher_request_needs_consent_and_waits_for_targets() {
    let (config, bin) = setup("ext");
    let target = copy(&bin, "dvo-ext-target");
    let w = Watcher::new(config.clone());
    let mut settings = to_value(w.snapshot()).unwrap()["settings"].clone();
    assert_eq!(settings["launcherIntegration"], false, "off by default");
    settings["intervalSeconds"] = json!(2);
    settings["preset"] = json!("manual");
    settings["appRules"] = json!([{"id":"t","name":"Harmless target","executablePath":target,"action":"close"}]);
    w.save_settings(from_value(settings.clone()).unwrap()).unwrap();
    let pid = detached(&target, "60", false);
    std::thread::sleep(Duration::from_millis(300));
    let started = Instant::now();
    assert_eq!(w.prepare_external("FH6 test".into()), "disabled");
    assert!(started.elapsed() < Duration::from_secs(1));
    assert!(alive(pid), "no consent, nothing closed");

    settings["launcherIntegration"] = json!(true);
    w.save_settings(from_value(settings).unwrap()).unwrap();
    let started = Instant::now();
    assert_eq!(w.prepare_external("FH6 test".into()), "ready");
    assert!(!alive(pid), "ready only after the target exited");
    let v = wait_for(&w, "external waiting", 4, |v| v["prepare"]["phase"] == "waiting");
    assert_eq!(v["prepare"]["label"], "FH6 test");
    assert_eq!(v["prepare"]["kind"], "external");
    assert_eq!(v["prepare"]["phase"], "waiting");
    assert_eq!(v["prepare"]["note"], "noGpuData");
    println!("External ready after {:?}: {}", started.elapsed(), v["prepare"]);
    w.cancel_prepare().unwrap();
    wait_for(&w, "external cancelled", 6, |v| v["prepare"].is_null() && v["episodes"][0]["ended"].is_number());
    w.shutdown().unwrap();
    fs::remove_dir_all(config).unwrap();
    fs::remove_dir_all(bin).unwrap();
}

/// 0.3.2–0.5.1 wrote schema 3, where all built-in presets shared one rule
/// list. Starting 0.5.2 migrates it once: a byte-exact backup, an own copy of
/// the shared rules for every built-in preset, unchanged global values, and a
/// pending restore record from the old release is still honored.
/// DVO_QA_SETTINGS may point to a copy of real 0.5.1 settings.
#[test]
fn schema_3_from_0_5_1_migrates_once_and_keeps_pending_restore() {
    let (config, _bin) = setup("schema3");
    let previous = std::env::var_os("DVO_QA_SETTINGS")
        .map(|path| fs::read(path).expect("0.5.1 settings copy"))
        .unwrap_or_else(|| {
            let mut settings = to_value(watcher_check::Settings::default()).unwrap();
            settings.as_object_mut().unwrap().remove("builtinPresets");
            settings["version"] = json!(3);
            settings["preset"] = json!("autoStreaming");
            settings["suggestionLevel"] = json!("relaxed");
            settings["profiles"] = json!([{
                "id":"a", "name":"Test", "executable":"test.exe", "enabled":true
            }]);
            settings["launcherIntegration"] = json!(true);
            settings["appRules"] = json!([{"id":"t","name":"Tool","executablePath":"/opt/tool/tool","action":"notify"}]);
            settings["serviceRules"] = json!([{"unit":"plasmazones.service","scope":"user","action":"stopRestore"}]);
            settings["exceptions"] = json!(["obs"]);
            settings["customPresets"] = json!([{"id":"c","name":"Mój","base":"manual","games":true,
                "productive":true,"protectStreaming":false,"thresholdMib":0,"appRules":[],
                "serviceRules":[],"exceptions":["Discord"]}]);
            serde_json::to_vec_pretty(&settings).unwrap()
        });
    let old: Value = serde_json::from_slice(&previous).unwrap();
    assert_eq!(old["version"], 3);
    let path = config.join("settings.json");
    fs::write(&path, &previous).unwrap();
    fs::write(config.join("ui-language"), "en").unwrap();
    fs::write("state/dvo-v3-helper.service", "inactive 30 40").unwrap();
    let journal = config.join("restore-user-dvo-v3-helper.service.json");
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap();
    fs::write(&journal, json!({"boot": boot, "active_since": 30, "inactive_since": 40}).to_string()).unwrap();
    let watcher = Watcher::new(config.clone());
    // The mock logs before systemctl exits. Wait for the worker's subsequent
    // state check and removal of the restore journal.
    let snap = wait_for(&watcher, "schema 3 recovery", 6, |_| log().contains("start") && !journal.exists());
    assert_eq!(log(), "dvo-v3-helper.service start\n");
    assert!(!journal.exists());
    watcher.shutdown().unwrap();

    let s = &snap["settings"];
    assert_eq!(s["version"], 6);
    for (key, value) in old.as_object().unwrap() {
        if !matches!(key.as_str(), "version" | "appRules" | "serviceRules" | "customPresets" | "exceptions") {
            assert_eq!(&s[key], value, "global value {key}");
        }
    }
    let level = match old["suggestionLevel"].as_str() {
        Some("aggressive") => 128,
        Some("relaxed") => 1024,
        _ => 512,
    };
    let empty = json!([]);
    for id in ["autoGaming", "autoProductive", "autoUniversal", "autoStreaming", "manual"] {
        let preset = &s["builtinPresets"][id];
        assert_eq!(preset["appRules"], *old.get("appRules").unwrap_or(&empty), "{id}");
        assert_eq!(preset["serviceRules"], *old.get("serviceRules").unwrap_or(&empty), "{id}");
        assert_eq!(preset["thresholdMib"], level, "{id}");
    }
    let customs = old.get("customPresets").and_then(Value::as_array).cloned().unwrap_or_default();
    assert_eq!(s["customPresets"].as_array().unwrap().len(), customs.len());
    let mut exceptions: Vec<Value> = old.get("exceptions").and_then(Value::as_array).cloned().unwrap_or_default();
    for (new, old) in s["customPresets"].as_array().unwrap().iter().zip(&customs) {
        for key in ["id", "name", "base", "games", "productive", "protectStreaming"] {
            assert_eq!(new[key], old[key], "custom {key}");
        }
        assert_eq!(new["appRules"], *old.get("appRules").unwrap_or(&empty));
        assert_eq!(new["serviceRules"], *old.get("serviceRules").unwrap_or(&empty));
        let threshold = old["thresholdMib"].as_u64().unwrap_or(0);
        assert_eq!(new["thresholdMib"], if threshold == 0 { level } else { threshold });
        assert!(new.get("exceptions").is_none());
        let base = new["base"].as_str().unwrap();
        assert_eq!(new["suggestionProfile"], base, "a copy gets its base preset's profile");
        exceptions.extend(old.get("exceptions").and_then(Value::as_array).cloned().unwrap_or_default());
    }
    for item in exceptions {
        let name = item.as_str().unwrap().to_lowercase();
        assert!(s["exceptions"].as_array().unwrap().iter().any(|e| e.as_str().unwrap().to_lowercase() == name));
    }
    // Byte-exact backup, migrated file on disk, other files untouched.
    assert_eq!(fs::read(config.join("settings-0.5.1.json")).unwrap(), previous);
    let written = fs::read(&path).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&written).unwrap(), *s);
    assert_eq!(fs::read_to_string(config.join("ui-language")).unwrap(), "en");

    // A second start finds schema 4 and changes nothing.
    let watcher = Watcher::new(config.clone());
    let again = to_value(watcher.snapshot()).unwrap();
    watcher.shutdown().unwrap();
    assert_eq!(again["settings"], *s);
    assert_eq!(fs::read(&path).unwrap(), written);
    assert_eq!(fs::read(config.join("settings-0.5.1.json")).unwrap(), previous);
    for id in ["autoGaming", "autoProductive", "autoUniversal", "autoStreaming", "manual"] {
        assert!(s["builtinPresets"][id].get("suggestionProfile").is_none(), "{id} uses its own profile");
    }
    println!(
        "schema 3 → 5: preset {}, {} built-in copies, {} custom presets, {} exceptions",
        s["preset"],
        s["builtinPresets"].as_object().unwrap().len(),
        customs.len(),
        s["exceptions"].as_array().unwrap().len()
    );
    fs::remove_dir_all(config).unwrap();
}

/// Schema 6 (0.5.6) moves the global priority-suggestion switch and
/// sensitivity into every preset, keeping their old values.
fn with_suggestions(mut rules: Value, old: &Value) -> Value {
    let minimum = match old["suggestionLevel"].as_str() {
        Some("aggressive") => 128,
        Some("relaxed") => 1024,
        _ => 512,
    };
    rules["suggestions"] = old.get("suggestionsEnabled").cloned().unwrap_or(json!(true));
    rules["priorityThresholdMib"] = json!(minimum);
    rules
}

/// 0.5.2 wrote schema 4 without suggestion profiles. 0.5.3 keeps a byte-exact
/// backup, leaves every rule as it was and gives each copy its base's profile.
#[test]
fn schema_4_from_0_5_2_gets_default_profiles() {
    let (config, _bin) = setup("schema4");
    let mut settings = to_value(watcher_check::Settings::default()).unwrap();
    settings["version"] = json!(4);
    settings["preset"] = json!("custom:c");
    settings["builtinPresets"] = json!({"manual": {"thresholdMib": 512, "appRules": [],
        "serviceRules": [{"unit":"plasmazones.service","scope":"user","action":"stopRestore"}]}});
    settings["customPresets"] = json!([{"id":"c","name":"Mój","base":"autoStreaming","games":true,
        "productive":false,"protectStreaming":true,"thresholdMib":300,"appRules":[],
        "serviceRules":[{"unit":"a.service","scope":"user","action":"notify"}]}]);
    let previous = match std::env::var_os("DVO_QA_SETTINGS_V4") {
        Some(path) => fs::read(path).expect("0.5.2 settings copy"),
        None => serde_json::to_vec_pretty(&settings).unwrap(),
    };
    let settings: Value = serde_json::from_slice(&previous).unwrap();
    assert_eq!(settings["version"], 4);
    let path = config.join("settings.json");
    fs::write(&path, &previous).unwrap();
    let watcher = Watcher::new(config.clone());
    let s = to_value(watcher.snapshot()).unwrap()["settings"].clone();
    watcher.shutdown().unwrap();
    assert_eq!(s["version"], 6);
    for (key, value) in settings.as_object().unwrap() {
        if !matches!(key.as_str(), "version" | "customPresets" | "builtinPresets") {
            assert_eq!(&s[key], value, "unchanged {key}");
        }
    }
    let defaults = json!({"thresholdMib": 512, "appRules": [], "serviceRules": []});
    for (id, new) in s["builtinPresets"].as_object().unwrap() {
        let old = settings["builtinPresets"].get(id).cloned().unwrap_or(defaults.clone());
        assert_eq!(*new, with_suggestions(old, &settings), "built-in {id} keeps its rules");
    }
    if let Some(old) = settings["builtinPresets"].as_object() {
        assert!(old.keys().all(|id| s["builtinPresets"].get(id).is_some()));
    }
    let customs = settings["customPresets"].as_array().cloned().unwrap_or_default();
    for (new, old) in s["customPresets"].as_array().unwrap().iter().zip(&customs) {
        let mut expected = old.clone();
        expected["suggestionProfile"] = old["base"].clone();
        let expected = with_suggestions(expected, &settings);
        assert_eq!(*new, expected, "a copy keeps its rules and gets its base's profile");
    }
    println!("schema 4 → 6: preset {}, {} custom presets", s["preset"], customs.len());
    assert_eq!(fs::read(config.join("settings-0.5.2.json")).unwrap(), previous);
    assert!(!config.join("settings-0.5.1.json").exists());
    let written: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(written, s);
    fs::remove_dir_all(config).unwrap();
}
