//! One encrypted connection to a phone.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpStream};
use std::sync::{Mutex, PoisonError};

use rustls::Connection;

use crate::identity::Identity;
use crate::net;
use crate::packet::{self, Lines, Packet, read_greeting};
use crate::tls::Ours;

pub struct Link {
    socket: TcpStream,
    tls: Mutex<Connection>,
    pub peer: Identity,
    /// The certificate it proved to hold the key of (DER).
    pub certificate: Vec<u8>,
    pub address: Ipv4Addr,
}

/// What came with the greeting and has not been looked at.
pub struct Rest(Lines);

/// Which certificate a device has to show: `Ok(None)` takes any, and an error
/// turns it away.
pub type Expected<'a> = &'a dyn Fn(&Identity) -> io::Result<Option<Vec<u8>>>;

fn refused(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, why)
}

/// The phone called: it says who it is, in the clear, and then this side
/// starts the encryption.
pub fn accept(
    socket: TcpStream,
    ours: &Ours,
    greeting: &Packet,
    our_id: &str,
    expected: Expected,
) -> io::Result<(Link, Rest)> {
    socket.set_read_timeout(Some(net::STEP))?;
    let line = read_greeting(&socket)?;
    let packet = Packet::parse(&line)?;
    let peer = Identity::read(&packet).ok_or_else(|| refused("not an identity"))?;
    if packet.text("targetDeviceId").is_some_and(|id| id != our_id) {
        return Err(refused("meant for another device"));
    }
    greet(socket, ours, greeting, peer, true, expected)
}

/// The phone announced itself, or is known to live at this address.
/// `known` is who it said it was; when only knocking, who should be there.
pub fn call(
    socket: TcpStream,
    ours: &Ours,
    greeting: &Packet,
    known: Identity,
    expected: Expected,
) -> io::Result<(Link, Rest)> {
    let hello = greeting
        .clone()
        .with("targetDeviceId", known.id.as_str())
        .with("targetProtocolVersion", known.version);
    (&socket).write_all(&hello.line())?;
    greet(socket, ours, greeting, known, false, expected)
}

fn greet(
    socket: TcpStream,
    ours: &Ours,
    greeting: &Packet,
    peer: Identity,
    client: bool,
    expected: Expected,
) -> io::Result<(Link, Rest)> {
    let address = socket.peer_addr()?.ip();
    let address = net::is_near(address).ok_or_else(|| refused("not on this network"))?;
    socket.set_read_timeout(Some(net::STEP))?;
    socket.set_write_timeout(Some(net::STEP))?;
    net::configure(&socket)?;
    let mut tls = ours.connection(client, expected(&peer)?)?;
    while tls.is_handshaking() {
        tls.complete_io(&mut &socket)?;
    }
    let mut lines = Lines::default();
    // The end of the handshake can arrive together with the first line, which
    // is then decrypted already and will not come from the socket again.
    let early = tls.process_new_packets().map_err(io::Error::other)?;
    let mut plain = vec![0; early.plaintext_bytes_to_read()];
    tls.reader().read_exact(&mut plain)?;
    lines.push(&plain);
    let certificate = tls
        .peer_certificates()
        .and_then(|chain| chain.first())
        .ok_or_else(|| refused("no certificate"))?
        .to_vec();
    let mut link = Link {
        socket,
        tls: Mutex::new(tls),
        peer,
        certificate,
        address,
    };
    // From version 8 on, who it is gets said again where nobody can change it.
    if link.peer.version >= 8 {
        link.send(greeting)?;
        let line = loop {
            if let Some(line) = lines.next(packet::MAX_UNPAIRED) {
                break line;
            }
            link.read(&mut lines)?;
        };
        let said = Identity::read(&Packet::parse(&line)?).ok_or_else(|| refused("no identity"))?;
        if said.id != link.peer.id || said.version != link.peer.version {
            return Err(refused("the identity changed on the way"));
        }
        link.peer = said;
    }
    link.socket.set_read_timeout(None)?;
    Ok((link, Rest(lines)))
}

impl Link {
    /// Waits for bytes and adds what they decrypt to. The lock is not held
    /// while waiting, so the other threads can send.
    fn read(&self, lines: &mut Lines) -> io::Result<()> {
        let mut raw = [0; 8 * 1024];
        let count = (&self.socket).read(&mut raw)?;
        if count == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let mut raw = &raw[..count];
        let mut tls = self.tls.lock().unwrap_or_else(PoisonError::into_inner);
        while !raw.is_empty() {
            tls.read_tls(&mut raw)?;
            let state = tls.process_new_packets().map_err(io::Error::other)?;
            let mut plain = vec![0; state.plaintext_bytes_to_read()];
            tls.reader().read_exact(&mut plain)?;
            lines.push(&plain);
            if state.peer_has_closed() {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
        }
        while tls.wants_write() {
            tls.write_tls(&mut &self.socket)?;
        }
        Ok(())
    }

    /// Hands every packet on until the connection ends. `most` is the longest
    /// line taken, asked again for each.
    pub fn listen(&self, rest: Rest, most: impl Fn() -> usize, on: impl Fn(Packet)) -> io::Error {
        let mut lines = rest.0;
        loop {
            while let Some(line) = lines.next(most()) {
                match Packet::parse(&line) {
                    Ok(packet) => on(packet),
                    // Never the line itself, which can be private.
                    Err(err) => log::debug!("phone: a packet that is not one: {err}"),
                }
            }
            if let Err(err) = self.read(&mut lines) {
                return err;
            }
        }
    }

    pub fn send(&self, packet: &Packet) -> io::Result<()> {
        let sent = self.write(&packet.line());
        if sent.is_err() {
            // Half a line may be out, so nothing after it would make sense.
            self.close();
        }
        sent
    }

    fn write(&self, mut line: &[u8]) -> io::Result<()> {
        let mut tls = self.tls.lock().unwrap_or_else(PoisonError::into_inner);
        while !line.is_empty() {
            let taken = tls.writer().write(line)?;
            line = &line[taken..];
            while tls.wants_write() {
                tls.write_tls(&mut &self.socket)?;
            }
        }
        Ok(())
    }

    /// Ends the wait of the thread that listens.
    pub fn close(&self) {
        let _ = self.socket.shutdown(Shutdown::Both);
    }
}
