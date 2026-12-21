//! Reversible systemd changes for units discovered from running processes.
//! Unit names are validated and passed as one argv element: no shell, sudo or
//! interactive policy prompt. Only a stop recorded by Optimizer is undone.
use super::{
    access::{Link, Route},
    atomic_json, read_json,
    sessions::Outcome,
    Effective, Event, Process, Scope, Service, ServiceAction,
};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub(crate) use super::unit_policy::valid_unit;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) struct Unit {
    pub scope: Scope,
    pub name: String,
}

/// Map a cgroup v2 path to the innermost real service. Desktop launches
/// (`app-*.service` and scopes) are applications, not services.
pub(super) fn parse_cgroup(path: &str) -> Option<Unit> {
    let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let user = parts
        .iter()
        .position(|p| p.starts_with("user@") && p.ends_with(".service"));
    let (scope, rest) = match user {
        Some(index) => (Scope::User, &parts[index + 1..]),
        None => (Scope::System, &parts[..]),
    };
    let name = *rest.iter().rev().find(|p| p.ends_with(".service"))?;
    if name.starts_with("app-") || name.starts_with("user@") || !valid_unit(name) {
        return None;
    }
    Some(Unit::new(scope, name))
}

pub(super) fn unit_of(pid: u32) -> Option<Unit> {
    let text = fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    let path = text.lines().find_map(|line| line.strip_prefix("0::"))?;
    parse_cgroup(path)
}

/// Units with an open recovery record, including the 0.2.0 file names.
pub(super) fn journals(dir: &Path) -> Vec<Unit> {
    let mut units = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return units;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(stem) = name
            .strip_prefix("restore-")
            .and_then(|s| s.strip_suffix(".json"))
        else {
            continue;
        };
        let unit = match stem {
            "plasmazones" => Unit::new(Scope::User, "plasmazones.service"),
            "sunshine" => Unit::new(Scope::System, "sunshine-prelogin.service"),
            _ => match stem.split_once('-') {
                Some(("user", unit)) if valid_unit(unit) => Unit::new(Scope::User, unit),
                Some(("system", unit)) if valid_unit(unit) => Unit::new(Scope::System, unit),
                _ => continue,
            },
        };
        if !units.contains(&unit) {
            units.push(unit);
        }
    }
    units.sort_by(|a, b| a.name.cmp(&b.name));
    units
}

impl Unit {
    pub fn new(scope: Scope, name: &str) -> Self {
        Self {
            scope,
            name: name.into(),
        }
    }

    pub fn key(&self) -> String {
        format!("{}:{}", self.scope_name(), self.name)
    }

    fn scope_name(&self) -> &'static str {
        match self.scope {
            Scope::User => "user",
            Scope::System => "system",
        }
    }

    pub fn display(&self) -> String {
        match self.name.as_str() {
            "plasmazones.service" => "PlasmaZones".into(),
            "sunshine-prelogin.service" | "sunshine.service" => "Sunshine".into(),
            name => name.trim_end_matches(".service").into(),
        }
    }

    fn journal(&self, dir: &Path) -> PathBuf {
        // Keep 0.2.0 recovery files readable and writable under their names.
        let name = match (self.scope, self.name.as_str()) {
            (Scope::User, "plasmazones.service") => "restore-plasmazones.json".into(),
            (Scope::System, "sunshine-prelogin.service") => "restore-sunshine.json".into(),
            _ => format!("restore-{}-{}.json", self.scope_name(), self.name),
        };
        dir.join(name)
    }

    fn systemctl(&self, action: &str) -> io::Result<String> {
        let scope = match self.scope {
            Scope::User => "--user",
            Scope::System => "--system",
        };
        let mut cmd = Command::new("/usr/bin/systemctl");
        cmd.args([scope, "--no-pager", "--no-ask-password", action, &self.name])
            .env_remove("LD_LIBRARY_PATH")
            .env_remove("LD_PRELOAD")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if action == "show" {
            cmd.arg("--property=LoadState,ActiveState,ActiveEnterTimestampMonotonic,InactiveEnterTimestampMonotonic,Job");
        }
        let mut child = cmd.spawn()?;
        let limit = Duration::from_secs(if action == "show" { 2 } else { 6 });
        let start = Instant::now();
        loop {
            if let Some(status) = child.try_wait()? {
                if !status.success() {
                    let mut err = String::new();
                    if let Some(pipe) = child.stderr.take() {
                        let _ = pipe.take(4096).read_to_string(&mut err);
                    }
                    let lower = err.to_ascii_lowercase();
                    if lower.contains("access denied")
                        || lower.contains("authentication")
                        || lower.contains("permission")
                        || status.code() == Some(4)
                    {
                        return Err(io::ErrorKind::PermissionDenied.into());
                    }
                    return Err(io::Error::other("systemctl"));
                }
                let mut out = String::new();
                if let Some(pipe) = child.stdout.take() {
                    pipe.take(8192).read_to_string(&mut out)?;
                }
                return Ok(out);
            }
            if start.elapsed() >= limit {
                // Only terminate this worker's timed-out systemctl client. The
                // manager may still have the job, so keep its recovery record.
                let _ = child.kill();
                let _ = child.wait();
                return Err(io::ErrorKind::TimedOut.into());
            }
            thread::sleep(Duration::from_millis(15));
        }
    }

    fn status(&self) -> Status {
        let output = self.systemctl("show").unwrap_or_default();
        let property = |name| output.lines().find_map(|line| line.strip_prefix(name));
        let load = property("LoadState=").unwrap_or("unknown");
        let available = load == "loaded";
        let state = if available {
            property("ActiveState=").unwrap_or("unknown")
        } else {
            load
        };
        Status {
            available,
            active: state == "active",
            state: state.into(),
            busy: property("Job=").is_some_and(|job| !job.is_empty()),
            active_since: property("ActiveEnterTimestampMonotonic=").and_then(|v| v.parse().ok()),
            inactive_since: property("InactiveEnterTimestampMonotonic=")
                .and_then(|v| v.parse().ok()),
        }
    }
}

struct Status {
    available: bool,
    active: bool,
    state: String,
    busy: bool,
    active_since: Option<u64>,
    inactive_since: Option<u64>,
}

// Persist the intent *before* stopping an active unit. Monotonic timestamps
// distinguish our stop from a subsequent restart and stop by the user.
#[derive(Serialize, Deserialize)]
struct Record {
    boot: String,
    active_since: u64,
    inactive_since: Option<u64>,
}

#[derive(Debug, PartialEq)]
enum Recovery {
    Forget,
    Wait,
    Restore,
}

impl Record {
    fn recovery(&self, boot: &str, status: &Status) -> Recovery {
        if self.boot != boot {
            return Recovery::Forget;
        }
        if status.busy || !status.available {
            return Recovery::Wait;
        }
        if status.active
            || status.active_since.is_some_and(|t| t > self.active_since)
            || self
                .inactive_since
                .zip(status.inactive_since)
                .is_some_and(|(ours, current)| current > ours)
        {
            return Recovery::Forget;
        }
        if matches!(status.state.as_str(), "inactive" | "failed") {
            Recovery::Restore
        } else {
            Recovery::Wait
        }
    }
}

pub(super) struct Managed {
    pub unit: Unit,
    journal: PathBuf,
    boot: String,
    owned: Option<Record>,
    helper: Option<Link>,
    last_rule: Option<ServiceAction>,
    retry: Option<Instant>,
    status: Status,
    blocked: bool,
    previous: Option<Process>,
    noted: bool,
    stopped_at: Option<Instant>,
}

impl Managed {
    pub(super) fn load(unit: Unit, dir: &Path, events: &mut Vec<Event>) -> Self {
        let name = unit.display();
        let journal = unit.journal(dir);
        let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default();
        let record = read_json(&journal);
        let blocked = record.is_err() || boot.is_empty();
        if blocked {
            events.push(Event::new(
                "error",
                format!("{name} · Nie można odczytać danych przywracania. Zmiany zablokowane."),
                format!("{name} · Cannot read recovery data. Changes are blocked."),
            ));
        }
        let status = unit.status();
        let mut managed = Self {
            unit,
            journal,
            boot,
            status,
            blocked,
            previous: None,
            owned: record.ok().flatten(),
            helper: None,
            last_rule: None,
            retry: None,
            noted: false,
            stopped_at: None,
        };
        if !blocked
            && managed
                .owned
                .as_ref()
                .is_some_and(|r| r.recovery(&managed.boot, &managed.status) == Recovery::Forget)
        {
            managed.release(events);
        }
        managed
    }

    pub(super) fn remember(&mut self, processes: &[Process]) {
        let key = self.unit.key();
        if let Some(row) = processes
            .iter()
            .find(|row| row.status != "stopped" && row.unit.as_deref() == Some(key.as_str()))
        {
            self.previous = Some(row.clone());
        }
    }

    pub(super) fn show_stopped(&self, rows: &mut Vec<Process>) {
        if self.status.state != "inactive"
            || !self.owned.as_ref().is_some_and(|record| {
                record.recovery(&self.boot, &self.status) == Recovery::Restore
            })
        {
            return;
        }
        let key = self.unit.key();
        if !rows.iter().any(|p| p.unit.as_deref() == Some(key.as_str())) {
            let mut row = Process::stopped(self.previous.as_ref(), 0, &self.unit.display(), None);
            row.unit = Some(key);
            rows.push(row);
        }
    }

    pub(super) fn view(&self, effective: &Effective) -> Service {
        Service {
            id: self.unit.key(),
            unit: self.unit.name.clone(),
            scope: self.unit.scope,
            name: self.unit.display(),
            available: self.status.available,
            active: self.status.active,
            state: self.status.state.clone(),
            rule: effective
                .service_rules
                .iter()
                .find(|r| r.scope == self.unit.scope && r.unit == self.unit.name)
                .map_or(ServiceAction::Keep, |r| r.action),
            owned: self.owned.is_some(),
        }
    }

    pub(super) fn pending(&self) -> bool {
        self.owned.is_some()
    }

    pub(super) fn retry_in(&self) -> Option<Duration> {
        self.retry
            .map(|at| at.saturating_duration_since(Instant::now()))
    }

    pub(super) fn note_protected(
        &mut self,
        reason: &'static str,
        events: &mut Vec<Event>,
        outcomes: &mut Vec<Outcome>,
    ) {
        if self.noted {
            return;
        }
        self.noted = true;
        let name = self.unit.display();
        events.push(Event::new(
            "info",
            format!("{name} · Pominięto zatrzymanie: usługa jest chroniona ({reason})."),
            format!("{name} · Stop skipped: the service is protected ({reason})."),
        ));
        outcomes.push(
            Outcome::new(&self.unit.key(), "service", "stopRestore", "protected").reason(reason),
        );
    }

    fn release(&mut self, events: &mut Vec<Event>) {
        self.owned = None;
        self.retry = None;
        if self.helper.take().is_some() {
            return;
        }
        if let Err(e) = fs::remove_file(&self.journal) {
            if e.kind() != io::ErrorKind::NotFound {
                self.blocked = true;
                let name = self.unit.display();
                events.push(Event::new(
                    "error",
                    format!("{name} · Nie można usunąć wpisu przywracania."),
                    format!("{name} · Could not remove recovery record."),
                ));
            }
        }
    }

    pub(super) fn candidate(&mut self) -> Option<String> {
        if self.unit.scope != Scope::System
            || self.blocked
            || self.pending()
            || !super::access::eligible(&self.unit.name)
        {
            return None;
        }
        self.status = self.unit.status();
        (self.status.active && !self.status.busy).then(|| self.unit.name.clone())
    }

    fn stop(&mut self, route: Route, events: &mut Vec<Event>, outcomes: &mut Vec<Outcome>) {
        let name = self.unit.display();
        let key = self.unit.key();
        if !self.status.available || self.status.busy || self.status.active_since.is_none() {
            events.push(Event::new(
                "warning",
                format!("{name} · Usługa jest niedostępna lub zmienia stan."),
                format!("{name} · Service unavailable or changing state."),
            ));
            outcomes.push(Outcome::new(&key, "service", "stopRestore", "unavailable"));
            return;
        }
        if !self.status.active {
            outcomes.push(Outcome::new(&key, "service", "stopRestore", "notRunning"));
            return; // It was already stopped. Never claim or start it.
        }
        let mut record = Record {
            boot: self.boot.clone(),
            active_since: self.status.active_since.unwrap_or_default(),
            inactive_since: None,
        };
        if matches!(route, Route::Native) && atomic_json(&self.journal, &record).is_err() {
            events.push(Event::new(
                "error",
                format!("{name} · Nie można zapisać stanu. Usługa pozostaje aktywna."),
                format!("{name} · Cannot save service state. The service remains active."),
            ));
            outcomes.push(Outcome::new(&key, "service", "stopRestore", "failed"));
            return;
        }
        let started = Instant::now();
        let native = matches!(route, Route::Native);
        let result = match route {
            Route::Native => self.unit.systemctl("stop").map(|_| ()),
            Route::Helper(link) => link.stop(&self.unit.name).map(|(active, inactive)| {
                record.active_since = active;
                record.inactive_since = Some(inactive);
                self.helper = Some(link);
            }),
            _ => Err(io::ErrorKind::PermissionDenied.into()),
        };
        self.status = self.unit.status();
        if let Err(err) = result {
            if !native {
                // A failed helper transaction retains its own root-side lease.
                // Never acquire a second restore path based on a client error.
            } else if err.kind() != io::ErrorKind::TimedOut
                && self.status.active
                && !self.status.busy
            {
                self.release(events);
            } else {
                // A failed client or stop job can still have changed the
                // unit. Check its state again when restoring this session.
                self.owned = Some(record);
            }
            let denied = err.kind() == io::ErrorKind::PermissionDenied;
            events.push(Event::new(
                "error",
                if denied {
                    format!("{name} · Brak uprawnień systemd do zatrzymania usługi. Sprawdź zgody w Regułach usług.")
                } else {
                    format!("{name} · Nie udało się zatrzymać usługi. Sprawdź uprawnienia systemd lub wybierz powiadomienie.")
                },
                if denied {
                    format!("{name} · No systemd permission to stop the service. Check permissions in Service rules.")
                } else {
                    format!("{name} · Could not stop service. Check systemd permissions or choose Notify.")
                },
            ));
            outcomes.push(
                Outcome::new(
                    &key,
                    "service",
                    "stopRestore",
                    if denied { "denied" } else { "failed" },
                )
                .latency(started.elapsed()),
            );
            return;
        }
        if native && self.status.state == "inactive" {
            record.inactive_since = self.status.inactive_since;
            if atomic_json(&self.journal, &record).is_err() {
                events.push(Event::new(
                    "warning",
                    format!("{name} · Nie udało się uzupełnić wpisu przywracania."),
                    format!("{name} · Could not update the recovery record."),
                ));
            }
        }
        self.owned = Some(record);
        self.stopped_at = Some(Instant::now());
        let mib = self.previous.as_ref().map(|p| p.used_mib);
        events.push(Event::new(
            "success",
            format!("{name} · Zatrzymano usługę na czas sesji."),
            format!("{name} · Service stopped for this session."),
        ));
        let mut outcome =
            Outcome::new(&key, "service", "stopRestore", "stopped").latency(started.elapsed());
        outcome.mib = mib;
        outcomes.push(outcome);
    }

    fn restore(&mut self, events: &mut Vec<Event>, outcomes: &mut Vec<Outcome>) {
        let name = self.unit.display();
        let key = self.unit.key();
        let Some(record) = &self.owned else { return };
        let recovery = if self.helper.is_some() {
            Recovery::Restore
        } else {
            record.recovery(&self.boot, &self.status)
        };
        match recovery {
            Recovery::Forget => {
                outcomes.push(Outcome::new(&key, "service", "restore", "changedByUser"));
                return self.release(events);
            }
            Recovery::Restore => {
                let started = Instant::now();
                let ok = if let Some(link) = &self.helper {
                    match link.restore(&self.unit.name) {
                        Ok(false) => {
                            outcomes.push(Outcome::new(
                                &key,
                                "service",
                                "restore",
                                "changedByUser",
                            ));
                            return self.release(events);
                        }
                        Ok(true) => true,
                        Err(err) if err.kind() == io::ErrorKind::WouldBlock => false,
                        Err(_) => {
                            self.status = self.unit.status();
                            // On disconnect the helper owns retries. A new
                            // connection also reconciles orphaned leases.
                            let _ = super::access::change(super::access::Change::List);
                            record.recovery(&self.boot, &self.status) == Recovery::Forget
                        }
                    }
                } else {
                    self.unit.systemctl("start").is_ok()
                };
                self.status = self.unit.status();
                if ok && (self.helper.is_some() || self.status.active) {
                    self.release(events);
                    events.push(Event::new(
                        "success",
                        format!("{name} · Przywrócono usługę."),
                        format!("{name} · Service restored."),
                    ));
                    outcomes.push(
                        Outcome::new(&key, "service", "restore", "restored")
                            .latency(started.elapsed()),
                    );
                    return;
                }
            }
            Recovery::Wait => {}
        }
        if self.retry.is_none() {
            events.push(Event::new(
                "error",
                format!("{name} · Przywracanie nie powiodło się. Kolejna próba za 15 s."),
                format!("{name} · Restore failed. Retrying in 15 s."),
            ));
            outcomes.push(Outcome::new(&key, "service", "restore", "retrying"));
        }
        self.retry = Some(Instant::now() + Duration::from_secs(15));
    }

    pub(super) fn tick(
        &mut self,
        rule: ServiceAction,
        access: &mut super::access::Session,
        refresh: bool,
        quit: bool,
        events: &mut Vec<Event>,
        outcomes: &mut Vec<Outcome>,
    ) {
        let changed = self.last_rule != Some(rule);
        let restore = self.pending()
            && rule != ServiceAction::StopRestore
            && (quit || self.retry.is_none_or(|t| Instant::now() >= t));
        if refresh
            || restore
            || (changed && rule != ServiceAction::Keep)
            || self.last_rule.is_none()
        {
            self.status = self.unit.status();
        }
        if rule == ServiceAction::Keep {
            self.noted = false;
        }
        if self.blocked {
            return;
        }
        if restore {
            self.restore(events, outcomes);
        }
        if changed {
            let route = if rule == ServiceAction::StopRestore
                && self.unit.scope == Scope::System
                && !self.pending()
            {
                access.route(&self.unit.name)
            } else {
                Route::Native
            };
            if matches!(route, Route::Wait) {
                return;
            }
            self.last_rule = Some(rule);
            if rule == ServiceAction::StopRestore {
                // A new game began during a recovery delay. Reuse the
                // existing stop until the last matching game exits.
                self.retry = None;
            }
            let name = self.unit.display();
            match rule {
                ServiceAction::Notify if self.status.active => {
                    events.push(Event::new(
                        "notice",
                        format!("{name} działa podczas sesji."),
                        format!("{name} is running during this session."),
                    ));
                    outcomes.push(Outcome::new(
                        &self.unit.key(),
                        "service",
                        "notify",
                        "notified",
                    ));
                }
                ServiceAction::StopRestore if !self.pending() => self.stop(route, events, outcomes),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(state: &str, active_since: u64, inactive_since: u64) -> Status {
        Status {
            available: true,
            active: state == "active",
            state: state.into(),
            busy: false,
            active_since: Some(active_since),
            inactive_since: Some(inactive_since),
        }
    }

    #[test]
    fn cgroups_map_to_real_services_but_not_desktop_launches() {
        let unit = parse_cgroup(
            "/user.slice/user-1000.slice/user@1000.service/app.slice/plasmazones.service",
        )
        .unwrap();
        assert_eq!(unit.key(), "user:plasmazones.service");
        assert_eq!(unit.display(), "PlasmaZones");
        let unit = parse_cgroup("/system.slice/sunshine-prelogin.service").unwrap();
        assert_eq!(unit.key(), "system:sunshine-prelogin.service");
        for path in [
            "/user.slice/user-1000.slice/user@1000.service/app.slice/app-firefox@9f2.service",
            "/user.slice/user-1000.slice/session-2.scope",
            "/user.slice/user-1000.slice/user@1000.service/app.slice/app-org.kde.konsole-3.scope",
            "/user.slice/user-1000.slice/user@1000.service",
            "/",
        ] {
            assert!(parse_cgroup(path).is_none(), "{path}");
        }
        for bad in [
            ".service",
            "../x.service",
            "x y.service",
            "-x.service",
            "x.socket",
        ] {
            assert!(!valid_unit(bad), "{bad}");
        }
        assert!(valid_unit("getty@tty1.service"));
    }

    #[test]
    fn legacy_and_new_journal_names_are_found() {
        let dir = std::env::temp_dir().join(format!("dvo-journals-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for name in [
            "restore-plasmazones.json",
            "restore-sunshine.json",
            "restore-user-obs-helper.service.json",
            "restore-bogus.json",
            "settings.json",
        ] {
            fs::write(dir.join(name), "{}").unwrap();
        }
        let units: Vec<_> = journals(&dir).iter().map(Unit::key).collect();
        assert_eq!(
            units,
            [
                "user:obs-helper.service",
                "user:plasmazones.service",
                "system:sunshine-prelogin.service"
            ]
        );
        assert_eq!(
            Unit::new(Scope::User, "obs-helper.service").journal(&dir),
            dir.join("restore-user-obs-helper.service.json")
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn stopped_service_row_requires_our_record_and_keeps_previous_identity() {
        let mut managed = Managed {
            unit: Unit::new(Scope::User, "plasmazones.service"),
            journal: PathBuf::new(),
            boot: "same".into(),
            owned: None,
            helper: None,
            last_rule: None,
            retry: None,
            blocked: false,
            previous: None,
            noted: false,
            stopped_at: None,
            status: status("inactive", 5, 12),
        };
        let mut rows = vec![];
        managed.show_stopped(&mut rows);
        assert!(rows.is_empty());
        managed.remember(&[Process {
            pid: 44,
            name: "plasmazonesd".into(),
            kind: "graphics".into(),
            used_mib: 30,
            status: "readonly",
            executable_path: None,
            may_close: false,
            unit: Some("user:plasmazones.service".into()),
        }]);
        managed.owned = Some(Record {
            boot: "same".into(),
            active_since: 5,
            inactive_since: Some(12),
        });
        managed.show_stopped(&mut rows);
        assert_eq!(
            (rows[0].pid, rows[0].status, rows[0].used_mib),
            (44, "stopped", 0)
        );
        managed.status.inactive_since = Some(25);
        rows.clear();
        managed.show_stopped(&mut rows);
        assert!(rows.is_empty());
    }

    #[test]
    fn only_restore_our_own_stop() {
        let record = Record {
            boot: "same".into(),
            active_since: 10,
            inactive_since: Some(20),
        };
        let mut status = status("inactive", 10, 20);
        assert_eq!(record.recovery("same", &status), Recovery::Restore);
        assert_eq!(record.recovery("reboot", &status), Recovery::Forget);
        status.busy = true;
        assert_eq!(record.recovery("same", &status), Recovery::Wait);
        status.busy = false;
        status.inactive_since = Some(40);
        assert_eq!(record.recovery("same", &status), Recovery::Forget);
        status.inactive_since = None;
        status.active_since = Some(30);
        assert_eq!(record.recovery("same", &status), Recovery::Forget);
    }
}
