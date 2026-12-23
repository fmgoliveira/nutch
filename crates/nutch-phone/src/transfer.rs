//! Files and pictures, each over a connection of its own.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use nutch_core::shelf::safe_name;

use crate::net;
use crate::packet::Payload;
use crate::tls::Ours;

const CHUNK: usize = 64 * 1024;

/// Opens the payload the phone offers.
fn open(
    ours: &Ours,
    from: Ipv4Addr,
    payload: Payload,
    certificate: &[u8],
) -> io::Result<impl Read + use<>> {
    let to = SocketAddr::from((from, payload.port));
    let socket = TcpStream::connect_timeout(&to, net::STEP)?;
    socket.set_read_timeout(Some(Duration::from_secs(30)))?;
    socket.set_write_timeout(Some(net::STEP))?;
    net::configure(&socket)?;
    let mut tls = ours.connection(true, Some(certificate.to_vec()))?;
    while tls.is_handshaking() {
        tls.complete_io(&mut &socket)?;
    }
    Ok(Plain { tls, socket })
}

struct Plain {
    tls: rustls::Connection,
    socket: TcpStream,
}

impl Read for Plain {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        while self.tls.wants_write() {
            self.tls.write_tls(&mut self.socket)?;
        }
        loop {
            match self.tls.reader().read(into) {
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
                done => return done,
            }
            // An end here is told apart from a goodbye by the next read.
            self.tls.read_tls(&mut self.socket)?;
            self.tls.process_new_packets().map_err(io::Error::other)?;
        }
    }
}

impl Write for Plain {
    fn write(&mut self, from: &[u8]) -> io::Result<usize> {
        let taken = self.tls.writer().write(from)?;
        self.flush()?;
        Ok(taken)
    }

    fn flush(&mut self) -> io::Result<()> {
        while self.tls.wants_write() {
            self.tls.write_tls(&mut self.socket)?;
        }
        Ok(())
    }
}

/// Copies until the end, or until `size` when it is known: some versions
/// close the connection without saying goodbye.
fn copy(
    from: &mut impl Read,
    to: &mut impl Write,
    size: Option<u64>,
    most: u64,
    mut done: impl FnMut(u64),
) -> io::Result<u64> {
    let mut chunk = vec![0; CHUNK];
    let mut total = 0;
    loop {
        if size == Some(total) {
            return Ok(total);
        }
        let left = size.map_or(CHUNK as u64, |size| (size - total).min(CHUNK as u64));
        let count = match from.read(&mut chunk[..left as usize]) {
            Ok(count) => count,
            Err(err) if err.kind() == io::ErrorKind::UnexpectedEof && size.is_none() => 0,
            Err(err) => return Err(err),
        };
        if count == 0 {
            return match size {
                Some(_) => Err(io::ErrorKind::UnexpectedEof.into()),
                None => Ok(total),
            };
        }
        total += count as u64;
        if total > most {
            return Err(io::Error::other("larger than allowed"));
        }
        to.write_all(&chunk[..count])?;
        done(total);
    }
}

/// Fetches a small payload, such as an icon, into memory.
pub fn fetch(
    ours: &Ours,
    from: Ipv4Addr,
    payload: Payload,
    certificate: &[u8],
    most: u64,
) -> io::Result<Vec<u8>> {
    if payload.size.is_some_and(|size| size > most) {
        return Err(io::Error::other("larger than allowed"));
    }
    let mut from = open(ours, from, payload, certificate)?;
    let mut bytes = Vec::new();
    copy(&mut from, &mut bytes, payload.size, most, |_| {})?;
    Ok(bytes)
}

/// Fetches a file into `folder`, under a name that is free there. `done` is
/// told how far it is.
pub fn receive(
    ours: &Ours,
    from: Ipv4Addr,
    payload: Payload,
    certificate: &[u8],
    folder: &Path,
    name: &str,
    done: impl FnMut(u64),
) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let (path, mut file) = create(folder, &safe_name(name))?;
    let result = open(ours, from, payload, certificate).and_then(|mut from| {
        let count = copy(&mut from, &mut file, payload.size, u64::MAX, done)?;
        // Hanging up first could cut the phone off before it is done.
        let _ = from.read(&mut [0]);
        Ok(count)
    });
    drop(file);
    match result {
        Ok(_) => Ok(path),
        Err(err) => {
            // Half a file helps nobody.
            let _ = fs::remove_file(&path);
            Err(err)
        }
    }
}

/// `photo.jpg`, or `photo (2).jpg` when that is taken.
fn create(folder: &Path, name: &str) -> io::Result<(PathBuf, File)> {
    let (stem, end) = match name.rfind('.').filter(|at| *at > 0) {
        Some(at) => name.split_at(at),
        None => (name, ""),
    };
    for count in 1..1000 {
        let path = folder.join(match count {
            1 => name.to_owned(),
            n => format!("{stem} ({n}){end}"),
        });
        match File::create_new(&path) {
            Ok(file) => return Ok((path, file)),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// Hands `file` to the phone when it comes for it at `listener`.
pub fn send(
    ours: &Ours,
    listener: &TcpListener,
    to: Ipv4Addr,
    certificate: &[u8],
    file: &mut impl Read,
    size: u64,
    done: impl FnMut(u64),
) -> io::Result<()> {
    let mut socket = wait_for(listener, to)?;
    socket.set_read_timeout(Some(net::STEP))?;
    socket.set_write_timeout(Some(Duration::from_secs(30)))?;
    net::configure(&socket)?;
    let mut tls = ours.connection(false, Some(certificate.to_vec()))?;
    while tls.is_handshaking() {
        tls.complete_io(&mut socket)?;
    }
    let mut out = Plain { tls, socket };
    copy(file, &mut out, Some(size), u64::MAX, done)?;
    // It is all there; the phone may already have left.
    out.tls.send_close_notify();
    let _ = out.flush();
    let mut socket = out.socket;
    // Closing at once could cut off what is still under way.
    let _ = socket.shutdown(std::net::Shutdown::Write);
    let _ = socket.read(&mut [0; 64]);
    Ok(())
}

/// The standard library cannot give up on waiting for a caller, so this looks
/// now and then, for a few seconds and only while a file is being offered.
fn wait_for(listener: &TcpListener, who: Ipv4Addr) -> io::Result<TcpStream> {
    listener.set_nonblocking(true)?;
    let until = Instant::now() + net::STEP;
    while Instant::now() < until {
        match listener.accept() {
            Ok((socket, from)) if net::is_near(from.ip()) == Some(who) => {
                socket.set_nonblocking(false)?;
                return Ok(socket);
            }
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(err) => return Err(err),
        }
    }
    Err(io::ErrorKind::TimedOut.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_exactly_what_was_announced() {
        let mut out = Vec::new();
        let count = copy(&mut &b"hello world"[..], &mut out, Some(5), 100, |_| {}).unwrap();
        assert_eq!((count, out.as_slice()), (5, &b"hello"[..]));
        assert!(copy(&mut &b"hell"[..], &mut Vec::new(), Some(5), 100, |_| {}).is_err());
        assert!(copy(&mut &b"hello"[..], &mut Vec::new(), None, 4, |_| {}).is_err());
        assert_eq!(
            copy(&mut &b""[..], &mut Vec::new(), Some(0), 4, |_| {}).unwrap(),
            0
        );
    }

    #[test]
    fn never_writes_over_a_file() {
        let folder = std::env::temp_dir().join(format!("nutch-phone-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let names: Vec<_> = (0..3)
            .map(|_| create(&folder, "a.tar.gz").unwrap().0)
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["a.tar.gz", "a.tar (2).gz", "a.tar (3).gz"]);
        fs::remove_dir_all(&folder).unwrap();
    }
}
