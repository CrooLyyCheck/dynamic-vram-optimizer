//! User-side client. A session is a single immutable batch. A second socket
//! may authorize its outstanding subset after an automatic detection notice.
use super::{
    protocol::{self, Request, Response, SOCKET},
    unit_policy, Event,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::{
    fs::{FileTypeExt, MetadataExt},
    net::UnixStream,
};
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

pub(crate) use super::unit_policy::eligible;

const SHA: Option<&str> = option_env!("DVO_HELPER_SHA256");
pub(crate) fn installed() -> bool {
    fs::symlink_metadata(SOCKET).is_ok_and(|m| m.uid() == 0 && m.file_type().is_socket())
}
pub(crate) fn supported() -> bool {
    SHA.is_some()
        && Path::new("/run/systemd/system").is_dir()
        && [
            "/usr/bin/python3",
            "/usr/bin/systemctl",
            "/usr/bin/pkexec",
            "/usr/bin/pkcheck",
        ]
        .iter()
        .all(|p| Path::new(p).is_file())
}

fn install() -> io::Result<()> {
    let digest = SHA
        .filter(|d| d.len() == 64 && d.bytes().all(|v| v.is_ascii_hexdigit()))
        .ok_or(io::ErrorKind::Unsupported)?;
    let path = std::env::current_exe()?.with_file_name("dvo-service-helper");
    if fs::metadata(&path)?.len() > 8388608 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let bytes = fs::read(path)?;
    let installer = include_str!("../../packaging/helper/install.py")
        .replace("@SHA256@", digest)
        .replace(
            "@SERVICE@",
            include_str!("../../packaging/helper/dvo-service@.service"),
        )
        .replace(
            "@SOCKET@",
            include_str!("../../packaging/helper/dvo-service.socket"),
        )
        .replace(
            "@POLICY@",
            include_str!("../../packaging/helper/io.dynamic-vram.optimizer.policy"),
        );
    let mut child = Command::new("/usr/bin/pkexec")
        .args([
            "--disable-internal-agent",
            "/usr/bin/python3",
            "-I",
            "-S",
            "-c",
            &installer,
        ])
        .env_remove("LD_LIBRARY_PATH")
        .env_remove("LD_PRELOAD")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    let written = child.stdin.take().unwrap().write_all(&bytes);
    let status = child.wait()?;
    if !status.success() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    written
}

fn connect() -> io::Result<UnixStream> {
    if !installed() {
        return Err(io::ErrorKind::NotFound.into());
    }
    let socket = UnixStream::connect(SOCKET)?;
    if protocol::peer(&socket)?.uid != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    socket.set_write_timeout(Some(Duration::from_secs(5)))?;
    socket.set_read_timeout(Some(Duration::from_secs(135)))?;
    Ok(socket)
}

#[derive(Clone)]
pub(crate) enum Change {
    Install,
    List,
    Grant(Vec<String>),
    Revoke(String),
    RevokeAll,
}
pub(crate) fn change(action: Change) -> io::Result<Vec<String>> {
    let request = match action {
        Change::Install => {
            install()?;
            Request::List
        }
        Change::List => Request::List,
        Change::Grant(names) => Request::Grant(names),
        Change::Revoke(name) => Request::Revoke(vec![name]),
        Change::RevokeAll => Request::RevokeAll,
    };
    let mut socket = connect()?;
    protocol::send(&mut socket, &request)?;
    match protocol::receive(&mut socket)? {
        Response::Grants(list) if list.len() <= protocol::MAX_GRANTS => Ok(list),
        Response::Denied => Err(io::ErrorKind::PermissionDenied.into()),
        Response::Invalid => Err(io::ErrorKind::InvalidInput.into()),
        _ => Err(io::Error::other("service helper")),
    }
}

#[derive(Clone)]
pub(super) struct Link(Rc<RefCell<UnixStream>>);
impl Link {
    fn call(&self, req: Request) -> io::Result<Response> {
        let mut sock = self.0.borrow_mut();
        protocol::send(&mut sock, &req)?;
        protocol::receive(&mut sock)
    }
    pub(super) fn stop(&self, name: &str) -> io::Result<(u64, u64)> {
        match self.call(Request::Stop(name.into()))? {
            Response::Stopped { active, inactive } => Ok((active, inactive)),
            Response::Denied => Err(io::ErrorKind::PermissionDenied.into()),
            _ => Err(io::Error::other("stop")),
        }
    }
    pub(super) fn restore(&self, name: &str) -> io::Result<bool> {
        match self.call(Request::Restore(name.into()))? {
            Response::Restored => Ok(true),
            Response::Changed => Ok(false),
            Response::Busy => Err(io::ErrorKind::WouldBlock.into()),
            _ => Err(io::Error::other("restore")),
        }
    }
}

pub(super) enum Route {
    Native,
    Wait,
    Denied,
    Helper(Link),
}
type Batch = io::Result<(UnixStream, Response)>;
#[derive(Default)]
pub(super) struct Session {
    selected: bool,
    native: bool,
    interactive: bool,
    next: Option<mpsc::Receiver<Batch>>,
    lifetime: Arc<()>,
    links: BTreeMap<String, Link>,
    pub pending: Vec<String>,
}

impl Session {
    pub fn selected(&self) -> bool {
        self.selected
    }
    pub fn busy(&self) -> bool {
        self.next.is_some()
    }
    pub fn interactive(&mut self) {
        self.interactive = true;
    }
    fn request(&mut self, names: Vec<String>, interactive: bool) {
        let (tx, rx) = mpsc::channel();
        self.next = Some(rx);
        let session = Arc::downgrade(&self.lifetime);
        thread::spawn(move || {
            let _ = tx.send((|| {
                let mut socket = connect()?;
                protocol::send(&mut socket, &Request::Session { names, interactive })?;
                // On an aborted session close the client socket promptly.
                // The helper observes POLLRDHUP and cancels pkcheck.
                let mut watch = libc::pollfd {
                    fd: socket.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                };
                let start = std::time::Instant::now();
                loop {
                    if session.upgrade().is_none() || start.elapsed() > Duration::from_secs(135) {
                        return Err(io::ErrorKind::Interrupted.into());
                    }
                    // SAFETY: valid single pollfd referencing the live socket.
                    if unsafe { libc::poll(&mut watch, 1, 200) } != 0 {
                        break;
                    }
                }
                let answer = protocol::receive(&mut socket)?;
                socket.set_read_timeout(Some(Duration::from_secs(30)))?;
                Ok((socket, answer))
            })());
        });
    }
    pub fn approve(&mut self, names: Vec<String>) {
        if !names.is_empty() && names == self.pending && !self.busy() {
            self.pending.clear();
            self.request(names, true);
        }
    }
    pub fn advance(&mut self, playing: bool, names: Vec<String>, events: &mut Vec<Event>) {
        if !playing {
            *self = Self::default();
            return;
        }
        if !self.selected {
            self.selected = true;
            self.native = !installed();
            if !self.native && !names.is_empty() && names.len() <= protocol::MAX_BATCH {
                self.request(names, self.interactive);
            }
        }
        let Some(rx) = &self.next else {
            return;
        };
        let answer = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(io::ErrorKind::BrokenPipe.into()),
            Ok(v) => v,
        };
        self.next = None;
        match answer {
            Ok((
                socket,
                Response::Session {
                    allowed,
                    pending,
                    denied,
                },
            )) => {
                let link = Link(Rc::new(RefCell::new(socket)));
                for unit in allowed {
                    self.links.insert(unit, link.clone());
                }
                if denied {
                    events.push(Event::new("error","Odmowa, anulowanie lub brak agenta polkit. Pominięto usługi bez zgody.",
                        "Denied, cancelled or no polkit agent. Skipped services without permission."));
                }
                if !pending.is_empty() {
                    let list = pending.join(", ");
                    events.push(Event::new(
                        "notice",
                        format!("Zezwól na tę sesję w panelu Optimizer · {list}"),
                        format!("Allow this session in the Optimizer window · {list}"),
                    ));
                }
                self.pending = pending;
            }
            _ => events.push(Event::new(
                "error",
                "Nie udało się połączyć z pomocnikiem usług. Sprawdź uprawnienia w Regułach.",
                "Could not contact the service helper. Check permissions in Rules.",
            )),
        }
    }
    pub fn route(&mut self, name: &str) -> Route {
        if self.native {
            return Route::Native;
        }
        if !unit_policy::eligible(name) {
            return Route::Denied;
        }
        if let Some(link) = self.links.remove(name) {
            return Route::Helper(link);
        }
        if self.busy() || self.pending.iter().any(|n| n == name) {
            Route::Wait
        } else {
            Route::Denied
        }
    }
}

pub(crate) fn configured(settings: &super::Settings) -> Vec<String> {
    let effective = settings.effective();
    let mut names = effective
        .service_rules
        .iter()
        .filter(|rule| {
            rule.scope == super::Scope::System
                && rule.action == super::ServiceAction::StopRestore
                && eligible(&rule.unit)
                && super::protection::service_reason(
                    &super::Unit::new(rule.scope, &rule.unit),
                    &effective,
                    &Default::default(),
                )
                .is_none()
        })
        .map(|r| r.unit.clone())
        .collect::<Vec<_>>();
    names.sort();
    names.dedup();
    names
}

#[cfg(test)]
mod tests {
    use super::super::{Scope, ServiceAction, ServiceRule, Settings};
    use super::*;
    #[test]
    fn bulk_snapshot_excludes_user_rules_notifications_exceptions_and_protected_units() {
        let mut settings = Settings::default();
        settings.exceptions.push("skip.service".into());
        for (name, scope, action) in [
            ("keep.service", Scope::System, ServiceAction::Keep),
            ("notify.service", Scope::System, ServiceAction::Notify),
            ("user.service", Scope::User, ServiceAction::StopRestore),
            ("skip.service", Scope::System, ServiceAction::StopRestore),
            ("dbus.service", Scope::System, ServiceAction::StopRestore),
            ("demo.service", Scope::System, ServiceAction::StopRestore),
        ] {
            settings.rules_mut().service_rules.push(ServiceRule {
                unit: name.into(),
                scope,
                action,
            });
        }
        assert_eq!(configured(&settings), vec!["demo.service"]);
    }
    #[test]
    fn mixed_session_approval_is_once_and_stale_answers_are_dropped() {
        let (socket, mut worker) = UnixStream::pair().unwrap();
        let (tx, rx) = mpsc::channel();
        let mut session = Session {
            selected: true,
            next: Some(rx),
            ..Session::default()
        };
        tx.send(Ok((
            socket,
            Response::Session {
                allowed: vec!["first.service".into()],
                pending: vec!["second.service".into()],
                denied: false,
            },
        )))
        .unwrap();
        let mut events = vec![];
        session.advance(true, vec![], &mut events);
        assert_eq!(events.len(), 1);
        assert!(matches!(session.route("first.service"), Route::Helper(_)));
        assert!(matches!(session.route("first.service"), Route::Denied));
        assert!(matches!(session.route("second.service"), Route::Wait));
        session.approve(vec!["unexpected.service".into()]);
        assert!(!session.busy());
        session.advance(false, vec![], &mut events);
        assert!(session.pending.is_empty());
        assert!(protocol::receive::<Request>(&mut worker).is_err());
    }
}
