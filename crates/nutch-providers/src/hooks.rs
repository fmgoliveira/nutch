//! The local hook endpoint (D16): `POST /activity` and `POST /widget/<id>` on
//! `127.0.0.1` only, with the script widgets' JSON. A thread asleep in
//! `accept` until a program calls.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use nutch_core::script::{Target, parse, request};

/// How long a caller may take over a read or a write.
const PATIENCE: Duration = Duration::from_secs(2);
/// More than any caller's request line and headers.
const HEAD_LIMIT: u64 = 8 * 1024;

#[derive(Default)]
pub struct HookProvider {
    running: Option<(JoinHandle<()>, Arc<AtomicBool>, SocketAddr)>,
}

impl Provider for HookProvider {
    fn id(&self) -> &'static str {
        "hooks"
    }

    fn start(&mut self, tx: Sender<Msg>, cfg: &ProviderConfig) -> Result<()> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, cfg.hooks.port))?;
        let address = listener.local_addr()?;
        let ids: Vec<String> = cfg.scripts.iter().map(|script| script.id.clone()).collect();
        let stopping = Arc::new(AtomicBool::new(false));
        let stop = stopping.clone();
        let thread = thread::Builder::new().name("hooks".into()).spawn(move || {
            for connection in listener.incoming() {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let served = connection.and_then(|stream| serve(stream, address, &ids, &tx));
                if let Err(err) = served {
                    log::debug!("hooks: {err}");
                }
            }
        })?;
        log::info!("hooks: listening on {address}");
        self.running = Some((thread, stopping, address));
        Ok(())
    }

    fn set_demand(&mut self, _: Demand) {}

    /// Waits for the port to be free, so that a new config can take it.
    fn stop(&mut self) {
        if let Some((thread, stopping, address)) = self.running.take() {
            stopping.store(true, Ordering::Relaxed);
            // Wakes the accept.
            if TcpStream::connect_timeout(&address, PATIENCE).is_ok() {
                // Only a panic makes this fail.
                let _ = thread.join();
            }
        }
    }
}

fn serve(
    stream: TcpStream,
    address: SocketAddr,
    ids: &[String],
    tx: &Sender<Msg>,
) -> std::io::Result<()> {
    if !stream.peer_addr()?.ip().is_loopback() {
        return Ok(());
    }
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let mut reader = BufReader::new(&stream);
    let mut head = String::new();
    let mut limited = (&mut reader).take(HEAD_LIMIT);
    loop {
        let before = head.len();
        if limited.read_line(&mut head)? == 0 || &head[before..] == "\r\n" {
            break;
        }
    }
    let status = match request(&head, address.port()) {
        Ok(wanted) => {
            let mut body = vec![0; wanted.length];
            reader.read_exact(&mut body)?;
            handle(wanted.target, &String::from_utf8_lossy(&body), ids, tx)
        }
        Err(status) => status,
    };
    let reason = match status {
        204 => "No Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        411 => "Length Required",
        413 => "Content Too Large",
        _ => "Error",
    };
    (&stream).write_all(
        format!("HTTP/1.1 {status} {reason}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    )
}

fn handle(target: Target, body: &str, ids: &[String], tx: &Sender<Msg>) -> u16 {
    let id = match target {
        Target::Activity => None,
        Target::Widget(id) if ids.contains(&id) => Some(id),
        Target::Widget(_) => return 404,
    };
    match parse(body) {
        Ok(output) if id.is_none() && output.activity.is_none() => 400,
        Ok(output) => {
            // Fails only on shutdown.
            let _ = tx.send(Msg::Script(id, output));
            204
        }
        Err(err) => {
            log::warn!("hooks: {err}");
            400
        }
    }
}
