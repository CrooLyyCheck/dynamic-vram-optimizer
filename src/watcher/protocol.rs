//! Length-limited messages. One socket is one batch and carries no caller-supplied UID.
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;

const LIMIT: usize = 96 * 1024;
#[allow(dead_code)]
pub const SOCKET: &str = "/run/dvo-service.sock";
pub const MAX_BATCH: usize = 64;
pub const MAX_GRANTS: usize = 256;

#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub enum Request {
    List,
    Grant(Vec<String>),
    Revoke(Vec<String>),
    RevokeAll,
    Session {
        names: Vec<String>,
        interactive: bool,
    },
    Stop(String),
    Restore(String),
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub enum Response {
    Grants(Vec<String>),
    Session {
        allowed: Vec<String>,
        pending: Vec<String>,
        denied: bool,
    },
    Stopped {
        active: u64,
        inactive: u64,
    },
    Restored,
    Changed,
    Busy,
    Denied,
    Invalid,
    Failed,
}

pub fn send(socket: &mut UnixStream, msg: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(msg)?;
    if bytes.len() > LIMIT {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    socket.write_all(&(bytes.len() as u32).to_be_bytes())?;
    socket.write_all(&bytes)
}

pub fn receive<T: DeserializeOwned>(socket: &mut UnixStream) -> io::Result<T> {
    let mut size = [0; 4];
    socket.read_exact(&mut size)?;
    let size = u32::from_be_bytes(size) as usize;
    if size > LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; size];
    socket.read_exact(&mut bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}

pub fn peer(socket: &UnixStream) -> io::Result<libc::ucred> {
    use std::os::fd::AsRawFd;
    let mut creds = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of_val(&creds) as libc::socklen_t;
    // SAFETY: socket is valid and the output buffer matches SO_PEERCRED.
    if unsafe {
        libc::getsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut creds as *mut libc::ucred).cast(),
            &mut len,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    if len as usize != std::mem::size_of_val(&creds) || creds.pid <= 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(creds)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn credentials_are_from_kernel_and_oversize_is_rejected() {
        let (mut client, mut server) = UnixStream::pair().unwrap();
        let identity = peer(&server).unwrap();
        assert_eq!(identity.pid as u32, std::process::id());
        assert_eq!(identity.uid, unsafe { libc::geteuid() });
        client.write_all(&u32::MAX.to_be_bytes()).unwrap();
        assert!(receive::<Request>(&mut server).is_err());
    }
}
