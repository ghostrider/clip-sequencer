//! Socket helpers shared by the adapters.

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};

use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::UdpSocket;

/// A UDP socket on `port` (0: any) with broadcast on. `reuse`: share the port with other programs on this PC
/// (discovery ports that DJ software listens on too). `recv_buffer`: bytes, if set.
pub fn udp(port: u16, reuse: bool, recv_buffer: Option<usize>) -> std::io::Result<UdpSocket> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    if reuse {
        s.set_reuse_address(true)?;
    }
    s.set_broadcast(true)?;
    if let Some(n) = recv_buffer {
        let _ = s.set_recv_buffer_size(n); // keep the default if refused
    }
    s.set_nonblocking(true)?;
    s.bind(&SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port)).into())?;
    UdpSocket::from_std(s.into())
}

/// IPv4 interfaces (not loopback): address, netmask, subnet broadcast address.
pub fn interfaces() -> Vec<(Ipv4Addr, Ipv4Addr, Ipv4Addr)> {
    let Ok(list) = if_addrs::get_if_addrs() else {
        return Vec::new();
    };
    list.into_iter()
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(a) if !a.ip.is_loopback() => {
                let bcast = a.broadcast.unwrap_or_else(|| broadcast_of(a.ip, a.netmask));
                Some((a.ip, a.netmask, bcast))
            }
            _ => None,
        })
        .collect()
}

pub fn broadcast_of(ip: Ipv4Addr, mask: Ipv4Addr) -> Ipv4Addr {
    Ipv4Addr::from(u32::from(ip) | !u32::from(mask))
}

/// Broadcast address of the local interface on `peer`'s subnet (255.255.255.255 if none matches).
pub fn broadcast_for(peer: Ipv4Addr) -> Ipv4Addr {
    for (ip, mask, bcast) in interfaces() {
        let m = u32::from(mask);
        if u32::from(ip) & m == u32::from(peer) & m {
            return bcast;
        }
    }
    Ipv4Addr::BROADCAST
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broadcast_address() {
        assert_eq!(
            broadcast_of(
                Ipv4Addr::new(192, 168, 0, 14),
                Ipv4Addr::new(255, 255, 255, 0)
            ),
            Ipv4Addr::new(192, 168, 0, 255)
        );
        assert_eq!(
            broadcast_of(
                Ipv4Addr::new(172, 19, 80, 1),
                Ipv4Addr::new(255, 255, 240, 0)
            ),
            Ipv4Addr::new(172, 19, 95, 255)
        );
    }
}
