//! Sockets: ports, addresses and keeping connections honest.

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::time::Duration;

use socket2::{Domain, Protocol, SockRef, Socket, TcpKeepalive, Type};

/// Where everyone listens for greetings, and the first port to take calls on.
pub const PORT: u16 = 1716;
pub const LAST_PORT: u16 = 1764;
/// Files are handed over from here up.
pub const FIRST_FILE_PORT: u16 = 1739;
/// How long the other side may take for one step.
pub const STEP: Duration = Duration::from_secs(10);

/// The first free port from `first` up.
pub fn listen(first: u16) -> io::Result<TcpListener> {
    let mut last = io::Error::from(io::ErrorKind::AddrInUse);
    for port in first..=LAST_PORT {
        match TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)) {
            Ok(listener) => return Ok(listener),
            Err(err) => last = err,
        }
    }
    Err(last)
}

/// Shares the port, so that KDE Connect itself can run beside Nutch.
pub fn greetings(port: u16) -> io::Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    socket.set_broadcast(true)?;
    socket.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)).into())?;
    Ok(socket.into())
}

/// Lets the system find out that the phone is gone, about 40 s after its last
/// sign of life, without this app doing anything.
pub fn configure(stream: &TcpStream) -> io::Result<()> {
    stream.set_nodelay(true)?;
    let keepalive = TcpKeepalive::new()
        .with_time(Duration::from_secs(20))
        .with_interval(Duration::from_secs(5))
        .with_retries(4);
    SockRef::from(stream).set_tcp_keepalive(&keepalive)
}

/// Only devices on a network of one's own (or a VPN such as Tailscale) are
/// answered, whatever the firewall lets in.
pub fn is_near(address: IpAddr) -> Option<Ipv4Addr> {
    let address = match address {
        IpAddr::V4(address) => address,
        IpAddr::V6(address) => address.to_ipv4_mapped()?,
    };
    let [a, b, ..] = address.octets();
    let shared = a == 100 && (64..128).contains(&b);
    (address.is_private() || address.is_link_local() || address.is_loopback() || shared)
        .then_some(address)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_only_its_own_networks() {
        let near = |text: &str| is_near(text.parse().unwrap()).is_some();
        assert!(near("192.168.1.20") && near("10.0.0.2") && near("172.16.4.4"));
        assert!(near("100.101.102.103") && near("::ffff:192.168.1.20"));
        assert!(!near("8.8.8.8") && !near("100.1.1.1") && !near("2001:db8::1"));
    }
}
