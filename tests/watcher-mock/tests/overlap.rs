use watcher_check::Watcher;
use serde_json::*;
use std::fs;
use std::os::unix::process::CommandExt;
use std::process::Command;
#[test]
fn mock_overlap() {
    let path=std::env::current_dir().unwrap().join(format!("config-{}",std::process::id()));
    std::fs::create_dir(&path).unwrap();
    fs::create_dir_all("state").unwrap();
    let journal=path.join("restore-plasmazones.json");
    let log=||fs::read_to_string("state/log").unwrap_or_default();
    fs::write("state/log","").unwrap();
    fs::write("state/plasmazones.service","active 30 20").unwrap();
    fs::write("state/sunshine-prelogin.service","active 30 40").unwrap();
    let w=Watcher::new(path.clone());
    let mut settings=serde_json::to_value(w.snapshot()).unwrap()["settings"].clone();
    settings["preset"]=json!("stream");
    settings["rules"]=json!({"plasmazones":"stopRestore","sunshine":"stopRestore"});
    settings["profiles"]=json!([
        {"id":"a","name":"read-only matching","executable":"MockGame1.exe","enabled":true},
        {"id":"b","name":"read-only matching","executable":"MockGame2.exe","enabled":true}
    ]);
    let mut a=Command::new("/usr/bin/sleep").arg0("C:\\Games\\mockgame1.exe").arg("1").spawn().unwrap();
    let mut b=Command::new("/usr/bin/sleep").arg0("/tmp/MockGame2.exe").arg("2").spawn().unwrap();
    w.save_settings(from_value(settings.clone()).unwrap()).unwrap();
    w.set_manual(false).unwrap();
    assert!(journal.exists());
    assert_eq!(serde_json::to_value(w.snapshot()).unwrap()["activeProfiles"],json!(["a","b"]));
    assert_eq!(log(),"plasmazones.service stop\n");
    a.wait().unwrap();
    w.set_manual(false).unwrap();
    w.set_manual(false).unwrap();
    assert_eq!(serde_json::to_value(w.snapshot()).unwrap()["activeProfiles"],json!(["b"]));
    assert_eq!(log(),"plasmazones.service stop\n");
    b.wait().unwrap();
    w.set_manual(false).unwrap();
    w.set_manual(false).unwrap();
    assert_eq!(serde_json::to_value(w.snapshot()).unwrap()["activeProfiles"],json!([]));
    assert_eq!(log(),"plasmazones.service stop\nplasmazones.service start\n");
    assert!(!journal.exists());
    w.shutdown().unwrap();
    std::fs::remove_dir_all(path).unwrap();
}
