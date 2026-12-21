//! One unprivileged peer per systemd socket activation. The only write verbs
//! are one stop per approved active incarnation and undoing that exact stop.
//! No GTK, paths, UID, environment or systemctl arguments from the client.
#[path = "../watcher/protocol.rs"]
mod protocol;
#[path = "../watcher/unit_policy.rs"]
mod unit_policy;

use protocol::{peer, receive, send, Request, Response, MAX_BATCH, MAX_GRANTS};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::{
    fs::{MetadataExt, OpenOptionsExt},
    io::{AsRawFd, FromRawFd},
    net::UnixStream,
};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const STATE: &str = "/var/lib/dvo-service";
type Names = BTreeSet<String>;

fn checked(names: &[String], limit: usize) -> bool {
    (1..=limit).contains(&names.len())
        && names.iter().all(|n| unit_policy::eligible(n))
        && names.iter().collect::<BTreeSet<_>>().len() == names.len()
}

fn disconnected(fd: i32) -> bool {
    let mut watch = libc::pollfd {
        fd,
        events: libc::POLLRDHUP,
        revents: 0,
    };
    // SAFETY: watch is a valid one-element pollfd array for this call.
    unsafe { libc::poll(&mut watch, 1, 0) > 0 && watch.revents != 0 }
}

fn run(mut cmd: Command, timeout: u64, caller: Option<i32>) -> io::Result<String> {
    let mut child = cmd
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let now = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                return Err(io::Error::other("command failed"));
            }
            let mut out = String::new();
            child
                .stdout
                .take()
                .unwrap()
                .take(8192)
                .read_to_string(&mut out)?;
            return Ok(out);
        }
        if now.elapsed() > Duration::from_secs(timeout) || caller.is_some_and(disconnected) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::ErrorKind::TimedOut.into());
        }
        thread::sleep(Duration::from_millis(25));
    }
}

struct Subject {
    uid: u32,
    pid: i32,
    since: u64,
}
impl Subject {
    fn start(pid: i32) -> io::Result<u64> {
        // Field 22, after the final ')' of comm which itself can contain ')'.
        fs::read_to_string(format!("/proc/{pid}/stat"))?
            .rsplit_once(')')
            .and_then(|(_, rest)| rest.split_whitespace().nth(19)?.parse().ok())
            .filter(|&t| t > 0)
            .ok_or(io::ErrorKind::InvalidData.into())
    }

    fn from(socket: &UnixStream) -> io::Result<Self> {
        let c = peer(socket)?;
        if c.uid == 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(Self {
            uid: c.uid,
            pid: c.pid,
            since: Self::start(c.pid)?,
        })
    }

    fn authorize(&self, permanent: bool, names: &Names, fd: i32) -> bool {
        if disconnected(fd) {
            return false;
        }
        let mut cmd = Command::new("/usr/bin/pkcheck");
        cmd.args([
            "--process",
            &format!("{},{},{}", self.pid, self.since, self.uid),
            "--action-id",
            if permanent {
                "io.dynamic-vram.optimizer.grant"
            } else {
                "io.dynamic-vram.optimizer.session"
            },
            "--detail",
            "uid",
            &self.uid.to_string(),
            "--detail",
            "units",
            &names.iter().cloned().collect::<Vec<_>>().join(", "),
            "--allow-user-interaction",
        ]);
        run(cmd, 120, Some(fd)).is_ok()
            && !disconnected(fd)
            && Self::start(self.pid).ok() == Some(self.since)
    }
}

fn lock(dir: &Path) -> io::Result<File> {
    let file = File::open(dir)?;
    // SAFETY: file remains open for the entire critical section.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(file)
}

fn save(path: &Path, data: &impl Serialize) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&tmp)?;
    file.write_all(&serde_json::to_vec(data)?)?;
    file.sync_all()?;
    fs::rename(tmp, path)?;
    File::open(path.parent().unwrap())?.sync_all()
}

// Caller holds the directory lock for all read-modify-write operations.
fn acl(dir: &Path, uid: u32, change: Option<&Request>) -> io::Result<Names> {
    let path = dir.join(format!("grants-{uid}.json"));
    let mut grants: Names = match fs::read(&path) {
        Ok(data) => serde_json::from_slice(&data)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Names::new(),
        Err(e) => return Err(e),
    };
    match change {
        Some(Request::Grant(names)) => grants.extend(names.iter().cloned()),
        Some(Request::Revoke(names)) => grants.retain(|n| !names.contains(n)),
        Some(Request::RevokeAll) => grants.clear(),
        _ => return Ok(grants),
    }
    if grants.len() > MAX_GRANTS {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    save(&path, &grants)?;
    Ok(grants)
}

#[derive(Clone, Debug)]
struct Status {
    state: String,
    active: u64,
    inactive: u64,
}

fn parse(name: &str, text: &str) -> Option<Status> {
    let field = |key: &str| text.lines().find_map(|line| line.strip_prefix(key));
    if field("Id=")? != name
        || field("LoadState=")? != "loaded"
        || field("Transient=")? != "no"
        || !field("Job=")?.is_empty()
    {
        return None;
    }
    Some(Status {
        state: field("ActiveState=")?.to_owned(),
        active: field("ActiveEnterTimestampMonotonic=")?.parse().ok()?,
        inactive: field("InactiveEnterTimestampMonotonic=")?.parse().ok()?,
    })
}

trait Manager {
    fn status(&self, name: &str) -> Option<Status>;
    fn change(&self, name: &str, start: bool) -> bool;
}

struct Systemd;
impl Manager for Systemd {
    fn status(&self, name: &str) -> Option<Status> {
        let mut cmd = Command::new("/usr/bin/systemctl");
        cmd.args(["--system","--no-pager","--no-ask-password","show","--all",
            "--property=Id,Transient,ActiveState,LoadState,ActiveEnterTimestampMonotonic,InactiveEnterTimestampMonotonic,Job","--",name]);
        parse(name, &run(cmd, 3, None).ok()?)
    }
    fn change(&self, name: &str, start: bool) -> bool {
        let mut cmd = Command::new("/usr/bin/systemctl");
        cmd.args([
            "--system",
            "--no-pager",
            "--no-ask-password",
            "--job-mode=fail",
            if start { "start" } else { "stop" },
            "--",
            name,
        ]);
        run(cmd, 8, None).is_ok()
    }
}

#[derive(Serialize, Deserialize, Debug)]
struct Stop {
    name: String,
    boot: String,
    active: u64,
    inactive: u64,
}

impl Stop {
    fn undo(&self, manager: &impl Manager, boot: &str) -> Response {
        if self.boot != boot || !unit_policy::eligible(&self.name) {
            return Response::Changed;
        }
        let Some(now) = manager.status(&self.name) else {
            return Response::Busy;
        };
        if now.active != self.active
            || (self.inactive != 0 && now.inactive != self.inactive)
            || now.state == "active"
        {
            return Response::Changed;
        }
        if now.state == "inactive"
            && now.inactive > self.active
            && manager.change(&self.name, true)
            && manager
                .status(&self.name)
                .is_some_and(|s| s.state == "active")
        {
            Response::Restored
        } else {
            Response::Busy
        }
    }
}

// One locked file per owned stop. New helper instances can recover orphaned
// entries, but cannot take ownership away from a live session.
struct Lease {
    stop: Stop,
    file: PathBuf,
    _guard: File,
}
fn lease_file(path: &Path, create: bool) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(create)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(path)?;
    // SAFETY: the guard stays alive for the lifetime of the lease.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(file)
}

fn recover(dir: &Path, manager: &impl Manager, boot: &str) -> io::Result<()> {
    for entry in fs::read_dir(dir)?.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|x| x != "service") {
            continue;
        }
        let Ok(file) = lease_file(&path, false) else {
            continue;
        };
        // An older inode can have been opened before the owner atomically
        // replaced its pending intent with a confirmed record.
        if !fs::metadata(&path).is_ok_and(|s| s.ino() == file.metadata().map_or(0, |f| f.ino())) {
            continue;
        }
        let Ok(stop) = serde_json::from_reader::<_, Stop>(&file) else {
            continue;
        };
        if path.file_name().and_then(|n| n.to_str()) != Some(stop.name.as_str()) {
            continue;
        }
        if matches!(
            stop.undo(manager, boot),
            Response::Restored | Response::Changed
        ) {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

#[derive(Default)]
struct Session {
    // one-shot active timestamps + whether a persistent grant must still exist
    allowed: BTreeMap<String, (u64, bool)>,
    owned: BTreeMap<String, Lease>,
}

impl Session {
    fn stop(
        &mut self,
        dir: &Path,
        manager: &impl Manager,
        boot: &str,
        uid: u32,
        name: String,
    ) -> io::Result<Response> {
        let Some((active, permanent)) = self.allowed.remove(&name) else {
            return Ok(Response::Denied);
        };
        let path = dir.join(&name);
        let mut lease = {
            let _lock = lock(dir)?;
            if permanent && !acl(dir, uid, None)?.contains(&name) {
                return Ok(Response::Denied);
            }
            if path.exists() {
                return Ok(Response::Busy);
            }
            let mut file = lease_file(&path, true)?;
            let stop = Stop {
                name: name.clone(),
                boot: boot.into(),
                active,
                inactive: 0,
            };
            // Zero is a pending intent, never a successful stop timestamp.
            // No call to systemd until the durable intent exists.
            serde_json::to_writer(&mut file, &stop)?;
            file.sync_all()?;
            File::open(dir)?.sync_all()?;
            Lease {
                stop,
                file: path.clone(),
                _guard: file,
            }
        };
        if !manager
            .status(&name)
            .is_some_and(|s| s.state == "active" && s.active == active)
        {
            fs::remove_file(path)?;
            return Ok(Response::Changed);
        }
        let accepted = manager.change(&name, false);
        let current = (0..4).find_map(|i| {
            if i > 0 {
                thread::sleep(Duration::from_millis(100));
            }
            manager.status(&name)
        });
        // A timeout only kills systemctl. A job already queued in PID 1
        // can still complete. Never discard an ambiguous, busy stop.
        let Some(status) = current else {
            self.owned.insert(name, lease);
            return Err(io::Error::other("stop still pending"));
        };
        if status.active != active || status.state == "active" {
            fs::remove_file(path)?;
            return Ok(if accepted {
                Response::Changed
            } else {
                Response::Failed
            });
        }
        if status.state != "inactive" || status.inactive <= active {
            self.owned.insert(name, lease);
            return Err(io::Error::other("stop state unconfirmed"));
        }
        let inactive = status.inactive;
        lease.stop.inactive = inactive;
        self.owned.insert(name.clone(), lease);
        // Keep the previous inode locked until its locked replacement is
        // atomically committed. Only a confirmed inactive timestamp is stored.
        let lease = self.owned.get_mut(&name).unwrap();
        let tmp = dir.join(format!("pending-{}.tmp", std::process::id()));
        let _ = fs::remove_file(&tmp);
        let mut replacement = lease_file(&tmp, true)?;
        serde_json::to_writer(&mut replacement, &lease.stop)?;
        replacement.sync_all()?;
        fs::rename(tmp, path)?;
        lease._guard = replacement;
        File::open(dir)?.sync_all()?;
        Ok(Response::Stopped { active, inactive })
    }
    fn restore(
        &mut self,
        dir: &Path,
        manager: &impl Manager,
        boot: &str,
        name: &str,
    ) -> io::Result<Response> {
        let Some(lease) = self.owned.get(name) else {
            return Ok(Response::Denied);
        };
        let result = lease.stop.undo(manager, boot);
        if matches!(result, Response::Restored | Response::Changed) {
            fs::remove_file(&lease.file)?;
            File::open(dir)?.sync_all()?;
            self.owned.remove(name);
        }
        Ok(result)
    }
    fn finish(&mut self, dir: &Path, manager: &impl Manager, boot: &str) {
        for delay in [0, 2, 10] {
            if self.owned.is_empty() {
                break;
            }
            thread::sleep(Duration::from_secs(delay));
            for name in self.owned.keys().cloned().collect::<Vec<_>>() {
                let _ = self.restore(dir, manager, boot, &name);
            }
        }
    }
}
fn serve(
    socket: &mut UnixStream,
    uid: u32,
    manager: &impl Manager,
    authorize: impl Fn(bool, &Names) -> bool,
    dir: &Path,
    boot: &str,
    session: &mut Session,
) -> io::Result<()> {
    let request = receive::<Request>(socket)?;
    let names = match &request {
        Request::List | Request::RevokeAll => None,
        Request::Grant(names) if checked(names, MAX_BATCH) => {
            if names.iter().any(|name| manager.status(name).is_none()) {
                return send(socket, &Response::Invalid);
            }
            if !authorize(true, &names.iter().cloned().collect()) {
                return send(socket, &Response::Denied);
            }
            None
        }
        // Removed units are still revocable.
        Request::Revoke(names)
            if names.len() <= MAX_GRANTS && names.iter().all(|n| unit_policy::valid_unit(n)) =>
        {
            None
        }
        Request::Session { names, interactive } if checked(names, MAX_BATCH) => {
            Some((names, *interactive))
        }
        _ => return send(socket, &Response::Invalid),
    };
    let grants = {
        let _lock = lock(dir)?;
        acl(dir, uid, Some(&request))?
    };
    let Some((names, interactive)) = names else {
        return send(socket, &Response::Grants(grants.into_iter().collect()));
    };
    let mut missing = Names::new();
    for name in names {
        if let Some(s) = manager
            .status(name)
            .filter(|s| s.state == "active" && s.active > 0)
        {
            let permanent = grants.contains(name);
            if !permanent {
                missing.insert(name.clone());
            }
            session.allowed.insert(name.clone(), (s.active, permanent));
        }
    }
    let denied = !missing.is_empty() && interactive && !authorize(false, &missing);
    if !interactive || denied {
        session.allowed.retain(|_, (_, permanent)| *permanent);
    }
    let pending = if interactive {
        vec![]
    } else {
        missing.into_iter().collect()
    };
    send(
        socket,
        &Response::Session {
            allowed: session.allowed.keys().cloned().collect(),
            pending,
            denied,
        },
    )?;
    // Idle lifetime is bounded. An individual authorization can never be
    // reused to stop a unit twice or to add a new name to this batch.
    socket.set_read_timeout(Some(Duration::from_secs(86400)))?;
    while !session.allowed.is_empty() || !session.owned.is_empty() {
        let response = match receive::<Request>(socket)? {
            Request::Stop(name) => session.stop(dir, manager, boot, uid, name)?,
            Request::Restore(name) => session.restore(dir, manager, boot, &name)?,
            _ => Response::Invalid,
        };
        let invalid = matches!(response, Response::Invalid);
        send(socket, &response)?;
        if invalid {
            break;
        }
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let dir = Path::new(STATE);
    let meta = fs::symlink_metadata(dir)?;
    if unsafe { libc::geteuid() } != 0
        || !meta.is_dir()
        || meta.uid() != 0
        || meta.mode() & 0o077 != 0
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id")?;
    if boot.trim().is_empty() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    // SAFETY: systemd supplies an accepted connection as stdin. Duplicate it
    // so the standard input descriptor is not owned by two Rust objects.
    let fd = unsafe { libc::fcntl(0, libc::F_DUPFD_CLOEXEC, 3) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut socket = unsafe { UnixStream::from_raw_fd(fd) };
    socket.set_read_timeout(Some(Duration::from_secs(10)))?;
    socket.set_write_timeout(Some(Duration::from_secs(5)))?;
    let who = Subject::from(&socket)?;
    recover(dir, &Systemd, &boot)?;
    let mut session = Session::default();
    let caller = socket.as_raw_fd();
    let result = serve(
        &mut socket,
        who.uid,
        &Systemd,
        |permanent, names| who.authorize(permanent, names, caller),
        dir,
        &boot,
        &mut session,
    );
    session.finish(dir, &Systemd, &boot);
    if !session.owned.is_empty() {
        eprintln!("DVO: restore deferred to next connection");
    }
    if result.is_err() {
        let _ = send(&mut socket, &Response::Failed);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    const UNIT: &str = "demo.service";
    struct Fake(RefCell<Status>);
    impl Manager for Fake {
        fn status(&self, _: &str) -> Option<Status> {
            Some(self.0.borrow().clone())
        }
        fn change(&self, _: &str, start: bool) -> bool {
            let mut s = self.0.borrow_mut();
            if start {
                s.state = "active".into();
                s.active += 20;
            } else {
                s.state = "inactive".into();
                s.inactive = s.active + 1;
            }
            true
        }
    }
    fn fixture(name: &str) -> (PathBuf, Fake, Session) {
        let dir = std::env::temp_dir().join(format!("dvo-helper-{}-{name}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let fake = Fake(RefCell::new(Status {
            state: "active".into(),
            active: 5,
            inactive: 0,
        }));
        let mut s = Session::default();
        s.allowed.insert(UNIT.into(), (5, false));
        (dir, fake, s)
    }
    #[test]
    fn one_prompt_for_exact_batch_no_prompt_on_eof_or_foreign_restore() {
        let (dir, fake, _) = fixture("batch");
        let (mut client, mut server) = UnixStream::pair().unwrap();
        let names = vec![UNIT.to_string(), "second.service".into()];
        send(
            &mut client,
            &Request::Session {
                names: names.clone(),
                interactive: true,
            },
        )
        .unwrap();
        send(&mut client, &Request::Restore("foreign.service".into())).unwrap();
        send(&mut client, &Request::Stop(UNIT.into())).unwrap();
        client.shutdown(std::net::Shutdown::Write).unwrap();
        let mut s = Session::default();
        let calls = std::cell::Cell::new(0);
        let result = serve(
            &mut server,
            12,
            &fake,
            |permanent, units| {
                assert!(!permanent);
                assert_eq!(units, &names.iter().cloned().collect());
                calls.set(calls.get() + 1);
                true
            },
            &dir,
            "same",
            &mut s,
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        assert_eq!(
            receive::<Response>(&mut client).unwrap(),
            Response::Session {
                allowed: names,
                pending: vec![],
                denied: false
            }
        );
        assert_eq!(receive::<Response>(&mut client).unwrap(), Response::Denied);
        assert!(matches!(
            receive::<Response>(&mut client).unwrap(),
            Response::Stopped { .. }
        ));
        assert_eq!(fake.0.borrow().state, "inactive");
        s.finish(&dir, &fake, "same");
        assert_eq!(fake.0.borrow().state, "active");
        assert_eq!(calls.get(), 1);
        assert!(acl(&dir, 12, None).unwrap().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn closing_client_signals_auth_cancellation() {
        let (client, server) = UnixStream::pair().unwrap();
        assert!(!disconnected(server.as_raw_fd()));
        drop(client);
        assert!(disconnected(server.as_raw_fd()));
    }
    #[test]
    fn automatic_detection_never_prompts_and_denial_never_stops() {
        let (dir, fake, _) = fixture("denial");
        for interactive in [false, true] {
            let (mut client, mut server) = UnixStream::pair().unwrap();
            let names = vec![UNIT.to_string()];
            send(
                &mut client,
                &Request::Session {
                    names: names.clone(),
                    interactive,
                },
            )
            .unwrap();
            let mut s = Session::default();
            serve(
                &mut server,
                12,
                &fake,
                |_, _| {
                    assert!(interactive);
                    false
                },
                &dir,
                "same",
                &mut s,
            )
            .unwrap();
            assert_eq!(
                receive::<Response>(&mut client).unwrap(),
                Response::Session {
                    allowed: vec![],
                    pending: if interactive { vec![] } else { names },
                    denied: interactive
                }
            );
            assert!(s.owned.is_empty());
            assert_eq!(fake.0.borrow().state, "active");
        }
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn rejects_aliases_transient_units_templates_and_critical_services() {
        for n in [
            "dbus.service",
            "systemd-logind.service",
            "x@.service",
            "-x.service",
            "*.service",
            "dvo-service@1.service",
            "../bad.service",
        ] {
            assert!(!checked(&[n.into()], 64));
        }
        let status="Id=demo.service\nTransient=no\nLoadState=loaded\nActiveState=active\nJob=\nActiveEnterTimestampMonotonic=10\nInactiveEnterTimestampMonotonic=0";
        assert!(parse(UNIT, status).is_some());
        assert!(parse("alias.service", status).is_none());
        assert!(parse(UNIT, &status.replace("Transient=no", "Transient=yes")).is_none());
    }
    #[test]
    fn persistent_grants_are_uid_scoped_and_rechecked_but_undo_survives_revocation() {
        let (dir, fake, mut s) = fixture("grants");
        s.allowed.insert(UNIT.into(), (5, true));
        acl(
            &dir,
            11,
            Some(&Request::Grant(vec![UNIT.into(), "other.service".into()])),
        )
        .unwrap();
        assert!(acl(&dir, 12, None).unwrap().is_empty());
        assert!(matches!(
            s.stop(&dir, &fake, "boot", 11, UNIT.into()).unwrap(),
            Response::Stopped { .. }
        ));
        let left = acl(&dir, 11, Some(&Request::Revoke(vec![UNIT.into()]))).unwrap();
        assert_eq!(left, Names::from(["other.service".into()]));
        assert!(acl(&dir, 11, Some(&Request::RevokeAll)).unwrap().is_empty());
        s.finish(&dir, &fake, "boot");
        assert_eq!(fake.0.borrow().state, "active");
        s.allowed.insert(UNIT.into(), (25, true));
        assert_eq!(
            s.stop(&dir, &fake, "boot", 11, UNIT.into()).unwrap(),
            Response::Denied
        );
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn only_a_matching_stop_can_be_undone_and_live_leases_are_exclusive() {
        let (dir, fake, mut s) = fixture("lease");
        assert_eq!(
            s.restore(&dir, &fake, "boot", UNIT).unwrap(),
            Response::Denied
        );
        s.stop(&dir, &fake, "boot", 17, UNIT.into()).unwrap();
        assert_eq!(
            s.stop(&dir, &fake, "boot", 17, UNIT.into()).unwrap(),
            Response::Denied
        );
        recover(&dir, &fake, "boot").unwrap();
        assert_eq!(fake.0.borrow().state, "inactive");
        fake.0.borrow_mut().inactive += 1;
        s.finish(&dir, &fake, "boot");
        assert_eq!(fake.0.borrow().state, "inactive");
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn client_timeout_with_accepted_job_is_recovered_after_eof() {
        use std::cell::Cell;
        struct Late<'a>(&'a Fake, Cell<bool>);
        impl Manager for Late<'_> {
            fn status(&self, name: &str) -> Option<Status> {
                if self.1.get() {
                    None
                } else {
                    self.0.status(name)
                }
            }
            fn change(&self, _: &str, _: bool) -> bool {
                self.1.set(true);
                false
            }
        }
        let (dir, fake, mut s) = fixture("late");
        let late = Late(&fake, Cell::new(false));
        assert!(s.stop(&dir, &late, "same", 17, UNIT.into()).is_err());
        assert_eq!(s.owned.len(), 1);
        assert!(dir.join(UNIT).exists());
        drop(s);
        fake.change(UNIT, false);
        recover(&dir, &fake, "same").unwrap();
        assert_eq!(fake.0.borrow().state, "active");
        assert!(!dir.join(UNIT).exists());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn orphaned_stop_restored_only_on_same_boot() {
        for boot in ["same", "new"] {
            let (dir, fake, mut s) = fixture(boot);
            s.stop(&dir, &fake, "same", 17, UNIT.into()).unwrap();
            drop(s);
            recover(&dir, &fake, boot).unwrap();
            assert_eq!(fake.0.borrow().state == "active", boot == "same");
            fs::remove_dir_all(dir).unwrap();
        }
    }
}
