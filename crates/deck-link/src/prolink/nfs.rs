//! Read-only ONC RPC over UDP, as a Pioneer player's file server offers it: the portmapper, MOUNT v1 and NFS v2
//! (`docs/prodjlink-notes.md`; Deep Symmetry's crate-digger reads the media the same way). The players take path
//! names in UTF-16LE and only answer devices that announce themselves on the network.

use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use tokio::net::UdpSocket;

const PORTMAP: u32 = 100_000;
const MOUNT: u32 = 100_005;
const NFS: u32 = 100_003;
/// Bytes per READ (NFS v2 allows up to 8192).
const CHUNK: u32 = 8192;
const TRIES: usize = 5;
const WAIT: Duration = Duration::from_millis(800);
/// Files larger than this are not read (an export.pdb of a few thousand tracks is a few MB).
pub const MAX_FILE: u32 = 64 << 20;

pub type Handle = [u8; 32];

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Timeout,
    /// The call was refused (RPC reply or accept state).
    Rpc(u32),
    /// NFS or MOUNT status (2 no such file, 13 access denied).
    Status(u32),
    Short,
    TooLarge(u32),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Timeout => write!(f, "no answer"),
            Error::Rpc(c) => write!(f, "call refused ({c})"),
            Error::Status(2) => write!(f, "no such file"),
            Error::Status(13) => write!(f, "access denied"),
            Error::Status(c) => write!(f, "status {c}"),
            Error::Short => write!(f, "reply too short"),
            Error::TooLarge(n) => write!(f, "file too large ({n} bytes)"),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

fn put(b: &mut Vec<u8>, v: u32) {
    b.extend_from_slice(&v.to_be_bytes());
}

fn put_opaque(b: &mut Vec<u8>, d: &[u8]) {
    put(b, d.len() as u32);
    b.extend_from_slice(d);
    b.resize(b.len() + (4 - d.len() % 4) % 4, 0);
}

/// A path element as the players want it: UTF-16LE.
fn name16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect()
}

fn be32(b: &[u8], at: usize) -> Result<u32, Error> {
    b.get(at..at + 4)
        .map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]))
        .ok_or(Error::Short)
}

/// A call message (RFC 5531): AUTH_UNIX as uid/gid 0 without a machine name, no verifier.
pub(crate) fn call_message(xid: u32, prog: u32, vers: u32, proc_: u32, args: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(64 + args.len());
    for v in [xid, 0, 2, prog, vers, proc_] {
        put(&mut b, v);
    }
    let mut cred = Vec::new();
    for v in [0, 0, 0, 0, 0] {
        put(&mut cred, v); // stamp, machine name (empty), uid, gid, no other groups
    }
    put(&mut b, 1);
    put_opaque(&mut b, &cred);
    put(&mut b, 0);
    put(&mut b, 0);
    b.extend_from_slice(args);
    b
}

/// The results of a reply to `xid`, None if the message is for another call.
pub(crate) fn reply_body(m: &[u8], xid: u32) -> Option<Result<&[u8], Error>> {
    if be32(m, 0).ok()? != xid || be32(m, 4).ok()? != 1 {
        return None;
    }
    Some((|| {
        let stat = be32(m, 8)?;
        if stat != 0 {
            return Err(Error::Rpc(stat));
        }
        let verf_len = be32(m, 16)? as usize;
        let at = 20 + verf_len.div_ceil(4) * 4;
        let accept = be32(m, at)?;
        if accept != 0 {
            return Err(Error::Rpc(accept));
        }
        Ok(&m[at + 4..])
    })())
}

/// One player's file server. Calls go one after the other.
pub struct Client {
    sock: UdpSocket,
    ip: Ipv4Addr,
    xid: u32,
    mount_port: u16,
    nfs_port: u16,
}

impl Client {
    pub async fn connect(ip: Ipv4Addr) -> Result<Client, Error> {
        let sock = UdpSocket::bind("0.0.0.0:0").await?;
        let mut c = Client {
            sock,
            ip,
            xid: 0x5e9d_0000 ^ (std::process::id() << 4),
            mount_port: 0,
            nfs_port: 0,
        };
        c.mount_port = c.getport(MOUNT, 1).await?;
        c.nfs_port = c.getport(NFS, 2).await?;
        Ok(c)
    }

    async fn call(
        &mut self,
        port: u16,
        prog: u32,
        vers: u32,
        proc_: u32,
        args: &[u8],
    ) -> Result<Vec<u8>, Error> {
        self.xid = self.xid.wrapping_add(1);
        let xid = self.xid;
        let msg = call_message(xid, prog, vers, proc_, args);
        let to = SocketAddr::from((self.ip, port));
        let mut buf = vec![0u8; 65536];
        for _ in 0..TRIES {
            self.sock.send_to(&msg, to).await?;
            let deadline = tokio::time::Instant::now() + WAIT;
            loop {
                let n = match tokio::time::timeout_at(deadline, self.sock.recv_from(&mut buf)).await
                {
                    Err(_) => break,
                    Ok(r) => r?.0,
                };
                if let Some(r) = reply_body(&buf[..n], xid) {
                    return r.map(<[u8]>::to_vec);
                }
            }
        }
        Err(Error::Timeout)
    }

    async fn getport(&mut self, prog: u32, vers: u32) -> Result<u16, Error> {
        let mut a = Vec::new();
        for v in [prog, vers, 17, 0] {
            put(&mut a, v);
        }
        let r = self.call(111, PORTMAP, 2, 3, &a).await?;
        match be32(&r, 0)? {
            0 => Err(Error::Status(0)),
            p => Ok(p as u16),
        }
    }

    /// The root of an export: `/C/` USB, `/B/` SD.
    pub async fn mount(&mut self, export: &str) -> Result<Handle, Error> {
        let mut a = Vec::new();
        put_opaque(&mut a, &name16(export));
        let r = self.call(self.mount_port, MOUNT, 1, 1, &a).await?;
        status_handle(&r)
    }

    pub async fn lookup(&mut self, dir: &Handle, name: &str) -> Result<Handle, Error> {
        let mut a = dir.to_vec();
        put_opaque(&mut a, &name16(name));
        let r = self.call(self.nfs_port, NFS, 2, 4, &a).await?;
        status_handle(&r)
    }

    /// A file below `root` by its path (`/PIONEER/rekordbox/export.pdb`).
    pub async fn open(&mut self, root: &Handle, path: &str) -> Result<Handle, Error> {
        let mut fh = *root;
        for part in path.split('/').filter(|p| !p.is_empty()) {
            fh = self.lookup(&fh, part).await?;
        }
        Ok(fh)
    }

    /// The whole file.
    pub async fn read_all(&mut self, fh: &Handle) -> Result<Vec<u8>, Error> {
        let r = self.call(self.nfs_port, NFS, 2, 1, fh).await?;
        check(&r)?;
        let size = be32(&r, 4 + 20)?; // fattr: type, mode, nlink, uid, gid, size
        if size > MAX_FILE {
            return Err(Error::TooLarge(size));
        }
        let mut out = Vec::with_capacity(size as usize);
        while (out.len() as u32) < size {
            let mut a = fh.to_vec();
            for v in [out.len() as u32, CHUNK, 0] {
                put(&mut a, v);
            }
            let r = self.call(self.nfs_port, NFS, 2, 6, &a).await?;
            check(&r)?;
            let n = be32(&r, 4 + 68)? as usize; // status, fattr (68 bytes), data
            let data = r.get(4 + 72..4 + 72 + n).ok_or(Error::Short)?;
            if n == 0 {
                break;
            }
            out.extend_from_slice(data);
        }
        Ok(out)
    }
}

fn check(r: &[u8]) -> Result<(), Error> {
    match be32(r, 0)? {
        0 => Ok(()),
        s => Err(Error::Status(s)),
    }
}

fn status_handle(r: &[u8]) -> Result<Handle, Error> {
    check(r)?;
    r.get(4..36)
        .and_then(|h| h.try_into().ok())
        .ok_or(Error::Short)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn call_layout() {
        let m = call_message(7, MOUNT, 1, 1, &[0xaa; 4]);
        assert_eq!(be32(&m, 0).unwrap(), 7);
        assert_eq!(be32(&m, 4).unwrap(), 0, "CALL");
        assert_eq!(be32(&m, 8).unwrap(), 2, "RPC version");
        assert_eq!(be32(&m, 12).unwrap(), MOUNT);
        assert_eq!(be32(&m, 24).unwrap(), 1, "AUTH_UNIX");
        assert_eq!(be32(&m, 28).unwrap(), 20, "credential length");
        assert_eq!(&m[m.len() - 4..], &[0xaa; 4]);
        assert_eq!(m.len(), 24 + 8 + 20 + 8 + 4);
    }

    #[test]
    fn replies() {
        let mut ok = Vec::new();
        for v in [9, 1, 0, 0, 0, 0, 42] {
            put(&mut ok, v);
        }
        assert_eq!(reply_body(&ok, 9).unwrap().unwrap(), &42u32.to_be_bytes());
        assert!(reply_body(&ok, 8).is_none(), "another call's reply");
        let mut denied = ok.clone();
        denied[8..12].copy_from_slice(&1u32.to_be_bytes());
        assert!(matches!(reply_body(&denied, 9), Some(Err(Error::Rpc(1)))));
    }

    #[test]
    fn names_are_utf16le() {
        assert_eq!(name16("/C/"), vec![b'/', 0, b'C', 0, b'/', 0]);
        let mut a = Vec::new();
        put_opaque(&mut a, &name16("ab"));
        assert_eq!(a, vec![0, 0, 0, 4, b'a', 0, b'b', 0]);
    }
}
