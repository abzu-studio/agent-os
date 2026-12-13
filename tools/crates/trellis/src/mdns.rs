//! Shares on the local network, found by mDNS (DNS-SD): one query for every kind
//! Trellis can open, answers for a second and a half, then the socket closes. No
//! daemon (Avahi) needed; the firewall already lets mDNS answers in from the LAN.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

use rustix::net::{AddressFamily, SocketType, bind, socket, sockopt};

const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
/// Service type, URL scheme, default port, the path a share opens at.
const KINDS: [(&str, &str, u16, &str); 6] = [
    ("_smb._tcp.local", "smb", 445, "/"),
    ("_sftp-ssh._tcp.local", "sftp", 22, "/~"),
    ("_ssh._tcp.local", "sftp", 22, "/~"),
    ("_webdav._tcp.local", "dav", 80, "/"),
    ("_webdavs._tcp.local", "davs", 443, "/"),
    ("_ftp._tcp.local", "ftp", 21, "/"),
];

/// `(name, url)` of every share that answered, each once, by name.
pub fn find() -> Vec<(String, String)> {
    let Ok(s) = open() else {
        return Vec::new();
    };
    let mut buf = [0u8; 9000];
    let (mut ptr, mut srv, mut a) = (Vec::new(), HashMap::new(), HashMap::new());
    let start = Instant::now();
    let _ = send(&s, KINDS.iter().map(|k| (k.0.to_owned(), 12)));
    let mut asked = false;
    while let Some(left) = Duration::from_millis(1500).checked_sub(start.elapsed()) {
        // Some responders send the PTR alone: ask for what is missing once.
        if !asked && start.elapsed() > Duration::from_millis(500) {
            asked = true;
            let q = ptr.iter().filter(|(_, i)| !srv.contains_key(i));
            let mut q: Vec<(String, u16)> =
                q.map(|(_, i): &(String, String)| (i.clone(), 33)).collect();
            q.extend(
                srv.values()
                    .filter(|(_, t)| !a.contains_key(t))
                    .map(|(_, t): &(u16, String)| (t.clone(), 1)),
            );
            if !q.is_empty() {
                let _ = send(&s, q.into_iter());
            }
        }
        let _ = s.set_read_timeout(Some(left.max(Duration::from_millis(1))));
        let Ok(n) = s.recv(&mut buf) else { continue };
        parse(&buf[..n], &mut ptr, &mut srv, &mut a);
    }
    let mut out: Vec<(String, String)> = ptr
        .iter()
        .filter_map(|(svc, inst)| {
            let k = KINDS.iter().find(|k| k.0.eq_ignore_ascii_case(svc))?;
            let (port, target) = srv.get(inst)?;
            let ip = a.get(target)?;
            let port = if *port == k.2 {
                String::new()
            } else {
                format!(":{port}")
            };
            let name = inst.split('.').next().unwrap_or(inst).to_owned();
            Some((name, format!("{}://{ip}{port}{}", k.1, k.3)))
        })
        .collect();
    out.sort();
    out.dedup_by(|x, y| x.1 == y.1);
    out
}

fn open() -> std::io::Result<UdpSocket> {
    let fd = socket(AddressFamily::INET, SocketType::DGRAM, None)?;
    // Beside any other mDNS listener: multicast answers reach every socket on 5353.
    sockopt::set_socket_reuseaddr(&fd, true)?;
    sockopt::set_socket_reuseport(&fd, true)?;
    bind(&fd, &SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 5353))?;
    let s = UdpSocket::from(fd);
    s.join_multicast_v4(&GROUP, &Ipv4Addr::UNSPECIFIED)?;
    Ok(s)
}

/// One query packet: each `(name, type)` a question in class IN.
fn send(s: &UdpSocket, q: impl Iterator<Item = (String, u16)>) -> std::io::Result<usize> {
    let mut p = vec![0u8; 12];
    let mut n = 0u16;
    for (name, ty) in q {
        for l in name.split('.').filter(|l| !l.is_empty()) {
            p.push(l.len().min(63) as u8);
            p.extend_from_slice(&l.as_bytes()[..l.len().min(63)]);
        }
        p.push(0);
        p.extend_from_slice(&ty.to_be_bytes());
        p.extend_from_slice(&1u16.to_be_bytes());
        n += 1;
    }
    p[4..6].copy_from_slice(&n.to_be_bytes());
    s.send_to(&p, SocketAddrV4::new(GROUP, 5353))
}

/// A name at `at`, following compression pointers; and where the name ends.
fn name(m: &[u8], mut at: usize) -> Option<(String, usize)> {
    let (mut out, mut end, mut jumps) = (Vec::<String>::new(), None, 0);
    loop {
        let len = *m.get(at)? as usize;
        match len {
            0 => return Some((out.join("."), end.unwrap_or(at + 1))),
            l if l & 0xc0 == 0xc0 => {
                end.get_or_insert(at + 2);
                jumps += 1;
                if jumps > 16 {
                    return None;
                }
                at = ((l & 0x3f) << 8) | *m.get(at + 1)? as usize;
            }
            l => {
                out.push(String::from_utf8_lossy(m.get(at + 1..at + 1 + l)?).into_owned());
                at += 1 + l;
            }
        }
    }
}

type Srv = HashMap<String, (u16, String)>;

fn parse(
    m: &[u8],
    ptr: &mut Vec<(String, String)>,
    srv: &mut Srv,
    a: &mut HashMap<String, Ipv4Addr>,
) {
    let be = |i: usize| m.get(i..i + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
    let (Some(flags), Some(qd)) = (be(2), be(4)) else {
        return;
    };
    if flags & 0x8000 == 0 {
        return; // a query, not an answer
    }
    let records: usize = [6, 8, 10]
        .iter()
        .filter_map(|&i| be(i))
        .map(usize::from)
        .sum();
    let mut at = 12;
    for _ in 0..qd {
        let Some((_, e)) = name(m, at) else { return };
        at = e + 4;
    }
    for _ in 0..records {
        let Some((owner, e)) = name(m, at) else {
            return;
        };
        let (Some(ty), Some(len)) = (be(e), be(e + 8)) else {
            return;
        };
        let (rd, next) = (e + 10, e + 10 + len as usize);
        match ty {
            12 => {
                if let Some((inst, _)) = name(m, rd) {
                    let k = (owner.to_lowercase(), inst);
                    if !ptr.contains(&k) {
                        ptr.push(k);
                    }
                }
            }
            33 => {
                if let (Some(port), Some((t, _))) = (be(rd + 4), name(m, rd + 6)) {
                    srv.insert(owner, (port, t.to_lowercase()));
                }
            }
            1 if len == 4 => {
                if let Some(b) = m.get(rd..rd + 4) {
                    a.insert(owner.to_lowercase(), Ipv4Addr::new(b[0], b[1], b[2], b[3]));
                }
            }
            _ => {}
        }
        at = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nm(m: &mut Vec<u8>, n: &str) {
        for l in n.split('.') {
            m.push(l.len() as u8);
            m.extend_from_slice(l.as_bytes());
        }
        m.push(0);
    }

    #[test]
    fn answer() {
        // A PTR (its target compressed against the question), SRV and A record.
        let mut m = vec![0, 0, 0x84, 0, 0, 1, 0, 3, 0, 0, 0, 0];
        nm(&mut m, "_smb._tcp.local");
        m.extend_from_slice(&[0, 12, 0, 1]);
        m.extend_from_slice(&[0xc0, 12, 0, 12, 0, 1, 0, 0, 0, 120, 0, 6]);
        m.extend_from_slice(&[3, b'N', b'A', b'S', 0xc0, 12]);
        nm(&mut m, "NAS._smb._tcp.local");
        m.extend_from_slice(&[0, 33, 0x80, 1, 0, 0, 0, 120, 0, 17, 0, 0, 0, 0, 1, 189]);
        nm(&mut m, "nas.local");
        nm(&mut m, "nas.local");
        m.extend_from_slice(&[0, 1, 0x80, 1, 0, 0, 0, 120, 0, 4, 192, 168, 1, 9]);
        let (mut p, mut s, mut a) = (Vec::new(), HashMap::new(), HashMap::new());
        parse(&m, &mut p, &mut s, &mut a);
        assert_eq!(
            p,
            [("_smb._tcp.local".into(), "NAS._smb._tcp.local".into())]
        );
        assert_eq!(s["NAS._smb._tcp.local"], (445, "nas.local".into()));
        assert_eq!(a["nas.local"], Ipv4Addr::new(192, 168, 1, 9));
    }
}
