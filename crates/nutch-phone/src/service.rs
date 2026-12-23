//! Finds the paired phone, keeps the link to it and passes on what is said.

use std::collections::HashMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant};

use nutch_core::phone::Kind;

use crate::identity::{self, IDENTITY, Identity};
use crate::link::{self, Link, Rest};
use crate::packet::{MAX_PAIRED, MAX_UNPAIRED, Packet, now_ms};
use crate::pair::{self, Outcome, State};
use crate::plugins::{self, Message, Request, SHARE};
use crate::store::{Paired, Store};
use crate::tls::{Ours, public_key};
use crate::{net, transfer};

/// Strangers may not hold many threads.
const MOST_GREETINGS: usize = 8;
const MOST_STRANGERS: usize = 8;
/// How many files or icons may be under way at once.
const MOST_FETCHES: usize = 6;
const MOST_ICON: u64 = 512 * 1024;
/// How long until a lost phone is looked for again, doubled every time.
const RETRY: Duration = Duration::from_secs(5);
const MOST_RETRY: Duration = Duration::from_secs(5 * 60);
/// Announcing again sooner than this changes nothing.
const AGAIN: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A phone nearby that is not paired, or `None` when it left.
    Nearby {
        id: String,
        name: Option<String>,
    },
    /// The phone wants to pair: ask the user, showing the code.
    PairAsked {
        id: String,
        name: String,
        code: String,
    },
    /// This computer asked: show the code while the phone's user decides.
    PairWaiting {
        id: String,
        name: String,
        code: String,
    },
    PairFailed {
        id: String,
        clocks: bool,
    },
    Paired {
        id: String,
    },
    Unpaired {
        id: String,
    },
    Connected {
        id: String,
        name: String,
        kind: Kind,
    },
    /// An iPhone came within reach that only tells its notifications, over
    /// Bluetooth ([`crate::ancs`]).
    Bluetooth {
        id: String,
        name: String,
    },
    Disconnected {
        id: String,
    },
    Said {
        id: String,
        message: Message,
    },
    /// The picture that goes with a hash in a notification, or nothing if it
    /// could not be had.
    Icon {
        hash: String,
        png: Vec<u8>,
    },
    /// A file on its way, in either direction. `total` is unknown to some.
    File {
        transfer: u64,
        name: String,
        done: u64,
        total: Option<u64>,
        sending: bool,
    },
    /// It arrived here, or, without a path, at the phone.
    FileDone {
        transfer: u64,
        name: String,
        path: Option<PathBuf>,
    },
    FileFailed {
        transfer: u64,
        name: String,
        sending: bool,
    },
}

/// What only the application knows.
pub trait Host: Send + Sync + 'static {
    /// Called on the service's threads; it must not block.
    fn on(&self, event: Event);
    /// The broadcast address of each network this computer is on: Windows
    /// sends to 255.255.255.255 on one of them only.
    fn broadcasts(&self) -> Vec<Ipv4Addr>;
}

pub struct Options {
    /// How the phone shows this computer.
    pub name: String,
    /// Where keys and pairings are kept.
    pub folder: PathBuf,
    /// Where files from the phone go.
    pub downloads: PathBuf,
    /// Whether files are taken at all.
    pub files: bool,
}

/// A link and how far pairing is.
struct Device {
    link: Arc<Link>,
    pairing: State,
    /// Tells one request from the next, for its time limit.
    request: u64,
}

struct Shared {
    host: Box<dyn Host>,
    name: String,
    downloads: PathBuf,
    files_wanted: bool,
    ours: Ours,
    id: String,
    /// The port phones call.
    port: u16,
    /// The port greetings go to; only tests use another.
    greetings: u16,
    store: Mutex<Store>,
    devices: Mutex<HashMap<String, Device>>,
    /// Whether phones that are not paired are let in, to pair.
    open: AtomicBool,
    stopped: AtomicBool,
    greeted: AtomicUsize,
    fetches: AtomicUsize,
    count: AtomicU64,
    seek: Sender<Seek>,
    files: Mutex<Option<Sender<Outgoing>>>,
}

enum Seek {
    /// Look now: the network changed, or the user is pairing.
    Now,
    /// The paired phone was lost.
    Lost,
    Stop,
}

struct Outgoing {
    to: String,
    file: PathBuf,
    /// Of how many files, and how large together.
    of: (usize, u64),
    transfer: u64,
}

/// Runs until it is dropped.
pub struct Service {
    shared: Arc<Shared>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn spawn(name: &str, run: impl FnOnce() + Send + 'static) -> bool {
    let spawned = thread::Builder::new()
        .name(name.to_owned())
        // Icons and packets live on the heap.
        .stack_size(256 * 1024)
        .spawn(run);
    spawned
        .inspect_err(|err| log::warn!("phone: no thread: {err}"))
        .is_ok()
}

impl Service {
    pub fn start(options: Options, host: impl Host) -> io::Result<Self> {
        Self::start_on(net::PORT, options, host)
    }

    /// With another port for greetings, so that tests stay among themselves.
    #[doc(hidden)]
    pub fn start_on(greetings: u16, options: Options, host: impl Host) -> io::Result<Self> {
        let store = Store::open(&options.folder)?;
        let calls = net::listen(net::PORT)?;
        let hears = net::greetings(greetings)?;
        let (seek, seeking) = mpsc::channel();
        let shared = Arc::new(Shared {
            host: Box::new(host),
            name: options.name,
            downloads: options.downloads,
            files_wanted: options.files,
            ours: Ours {
                certificate: store.kept.certificate.clone(),
                key: store.kept.key.clone(),
            },
            id: store.kept.id.clone(),
            port: calls.local_addr()?.port(),
            greetings,
            store: Mutex::new(store),
            devices: Mutex::default(),
            open: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            greeted: AtomicUsize::new(0),
            fetches: AtomicUsize::new(0),
            count: AtomicU64::new(0),
            seek,
            files: Mutex::default(),
        });
        let sends = hears.try_clone()?;
        let one = shared.clone();
        spawn("phone-calls", move || take_calls(&one, &calls));
        let one = shared.clone();
        spawn("phone-hears", move || hear(&one, &hears));
        let one = shared.clone();
        spawn("phone-seeks", move || seek_phones(&one, &sends, &seeking));
        shared.look();
        Ok(Self { shared })
    }

    /// Looks for phones again, such as after the network changed.
    pub fn look(&self) {
        self.shared.look();
    }

    /// Lets phones that are not paired in, while the user is pairing one.
    pub fn set_open(&self, open: bool) {
        self.shared.open.store(open, Ordering::Relaxed);
        if open {
            self.shared.look();
            return;
        }
        for device in lock(&self.shared.devices).values() {
            if device.pairing != State::Paired {
                device.link.close();
            }
        }
    }

    /// The paired phones, as (id, name).
    pub fn paired(&self) -> Vec<(String, String)> {
        let store = lock(&self.shared.store);
        let paired = store.kept.paired.iter();
        paired.map(|p| (p.id.clone(), p.name.clone())).collect()
    }

    /// Asks a nearby phone to pair.
    pub fn pair(&self, id: &str) {
        self.shared.ask(id);
    }

    /// Answers a phone that asked to pair.
    pub fn answer(&self, id: &str, yes: bool) {
        self.shared.answer(id, yes);
    }

    pub fn unpair(&self, id: &str) {
        self.shared.forget(id, true);
    }

    /// `false` when the phone is not there.
    pub fn request(&self, id: &str, request: &Request) -> bool {
        self.shared
            .linked(id)
            .is_some_and(|link| link.send(&request.packet()).is_ok())
    }

    /// Queues files for the phone. Folders and what cannot be read are left
    /// out; `false` when nothing is on its way.
    pub fn send_files(&self, id: &str, files: &[PathBuf]) -> bool {
        self.shared.linked(id).is_some() && Shared::queue(&self.shared, id, files)
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let shared = &self.shared;
        shared.stopped.store(true, Ordering::Relaxed);
        let _ = shared.seek.send(Seek::Stop);
        lock(&shared.files).take();
        for device in lock(&shared.devices).values() {
            device.link.close();
        }
        // Wakes the two threads that wait, which then see that it is over.
        let here = Ipv4Addr::LOCALHOST;
        if let Ok(socket) = UdpSocket::bind((here, 0)) {
            let _ = socket.send_to(b"\n", (here, shared.greetings));
        }
        let call = SocketAddr::from((here, shared.port));
        let _ = TcpStream::connect_timeout(&call, Duration::from_millis(200));
    }
}

fn take_calls(shared: &Arc<Shared>, listener: &TcpListener) {
    loop {
        let call = listener.accept();
        if shared.is_stopped() {
            return;
        }
        match call {
            Ok((socket, from)) if net::is_near(from.ip()).is_some() => {
                shared.greet(move |shared| {
                    link::accept(
                        socket,
                        &shared.ours,
                        &shared.identity(),
                        &shared.id,
                        &|peer| shared.expected(peer),
                    )
                });
            }
            Ok(_) => {}
            Err(err) => {
                log::debug!("phone: a call failed: {err}");
                // Out of sockets, say; trying at once would spin.
                thread::sleep(Duration::from_secs(1));
            }
        }
    }
}

fn hear(shared: &Arc<Shared>, socket: &UdpSocket) {
    let mut bytes = vec![0; 16 * 1024];
    loop {
        let heard = socket.recv_from(&mut bytes);
        if shared.is_stopped() {
            return;
        }
        let (count, from) = match heard {
            Ok(heard) => heard,
            Err(err) => {
                // Windows reports here that something sent earlier bounced.
                log::debug!("phone: hearing: {err}");
                thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        let Some(address) = net::is_near(from.ip()) else {
            continue;
        };
        let Ok(packet) = Packet::parse(bytes[..count].trim_ascii()) else {
            continue;
        };
        let port = packet
            .number("tcpPort")
            .and_then(|port| u16::try_from(port).ok())
            .filter(|port| (net::PORT..=net::LAST_PORT).contains(port));
        let (Some(peer), Some(port)) = (Identity::read(&packet), port) else {
            continue;
        };
        // Already here, or not wanted.
        if peer.id == shared.id || shared.is_linked(&peer.id) || shared.expected(&peer).is_err() {
            continue;
        }
        shared.greet(move |shared| shared.knock(address, port, peer));
    }
}

/// Announces this computer when asked to, and while a paired phone is lost,
/// at growing intervals. Waits without a time limit otherwise.
fn seek_phones(shared: &Arc<Shared>, socket: &UdpSocket, asked: &Receiver<Seek>) {
    let mut wait: Option<Duration> = None;
    let mut last: Option<(Instant, bool)> = None;
    loop {
        let next = match wait {
            Some(time) => match asked.recv_timeout(time) {
                Ok(seek) => Ok(seek),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    wait = Some((time * 2).min(MOST_RETRY));
                    Err(())
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            },
            None => match asked.recv() {
                Ok(seek) => Ok(seek),
                Err(_) => return,
            },
        };
        match next {
            Ok(Seek::Stop) => return,
            // It may come straight back on its own.
            Ok(Seek::Lost) => {
                wait = Some(RETRY);
                continue;
            }
            Ok(Seek::Now) => wait = Some(RETRY),
            Err(()) => {}
        }
        let missing: Vec<Paired> = {
            let store = lock(&shared.store);
            let paired = store.kept.paired.iter();
            paired
                .filter(|paired| !shared.is_linked(&paired.id))
                .cloned()
                .collect()
        };
        if missing.is_empty() {
            wait = None;
            if !shared.open.load(Ordering::Relaxed) {
                continue;
            }
        }
        // Phones that hear this twice call twice, and with two links on their
        // way each side may keep the one that the other closes.
        let open = shared.open.load(Ordering::Relaxed);
        if last.is_some_and(|(at, was)| at.elapsed() < AGAIN && was == open) {
            continue;
        }
        last = Some((Instant::now(), open));
        // Knocking where it was last needs no hole in this side's firewall.
        let mut found = 0;
        for paired in &missing {
            let Some(address) = paired.address else {
                continue;
            };
            let peer = Identity {
                id: paired.id.clone(),
                name: paired.name.clone(),
                kind: Kind::Phone,
                version: paired.version,
                incoming: Vec::new(),
            };
            match shared.knock(address, net::PORT, peer) {
                Ok(link) => {
                    found += 1;
                    shared.greet(move |_| Ok(link));
                }
                Err(err) => log::debug!("phone: knocking: {err}"),
            }
        }
        // Answered twice, there would be two links, each closing the other.
        if found < missing.len() || shared.open.load(Ordering::Relaxed) {
            announce(shared, socket);
        }
    }
}

fn announce(shared: &Shared, socket: &UdpSocket) {
    let line = shared.identity().with("tcpPort", shared.port).line();
    let mut to = shared.host.broadcasts();
    if to.is_empty() {
        to.push(Ipv4Addr::BROADCAST);
    }
    for address in to {
        if let Err(err) = socket.send_to(&line, (address, shared.greetings)) {
            log::debug!("phone: announcing: {err}");
        }
    }
}

impl Shared {
    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    fn look(&self) {
        let _ = self.seek.send(Seek::Now);
    }

    fn identity(&self) -> Packet {
        identity::packet(&self.id, &self.name, plugins::INCOMING, plugins::OUTGOING)
    }

    fn is_linked(&self, id: &str) -> bool {
        lock(&self.devices).contains_key(id)
    }

    /// The link to a paired phone.
    fn linked(&self, id: &str) -> Option<Arc<Link>> {
        let devices = lock(&self.devices);
        let device = devices.get(id)?;
        (device.pairing == State::Paired).then(|| device.link.clone())
    }

    /// The certificate this device has to show.
    fn expected(&self, peer: &Identity) -> io::Result<Option<Vec<u8>>> {
        let refuse = |why| Err(io::Error::new(io::ErrorKind::PermissionDenied, why));
        match lock(&self.store).kept.find(&peer.id) {
            Some(paired) if peer.version < paired.version => refuse("an older version than before"),
            Some(paired) => Ok(Some(paired.certificate.clone())),
            None if self.open.load(Ordering::Relaxed) => Ok(None),
            None => refuse("not paired"),
        }
    }

    fn knock(&self, address: Ipv4Addr, port: u16, peer: Identity) -> io::Result<(Link, Rest)> {
        let to = SocketAddr::from((address, port));
        let socket = TcpStream::connect_timeout(&to, Duration::from_secs(3))?;
        link::call(socket, &self.ours, &self.identity(), peer, &|peer| {
            self.expected(peer)
        })
    }

    /// Runs a greeting on a thread of its own, which then stays with the link.
    fn greet(
        self: &Arc<Self>,
        greet: impl FnOnce(&Self) -> io::Result<(Link, Rest)> + Send + 'static,
    ) {
        if self.greeted.fetch_add(1, Ordering::Relaxed) >= MOST_GREETINGS {
            self.greeted.fetch_sub(1, Ordering::Relaxed);
            return;
        }
        let shared = self.clone();
        let spawned = spawn("phone-link", move || {
            let greeted = greet(&shared);
            shared.greeted.fetch_sub(1, Ordering::Relaxed);
            match greeted {
                Ok((link, rest)) => shared.stay(Arc::new(link), rest),
                Err(err) => log::debug!("phone: greeting: {err}"),
            }
        });
        if !spawned {
            self.greeted.fetch_sub(1, Ordering::Relaxed);
        }
    }

    /// Lives as long as the link.
    fn stay(self: &Arc<Self>, link: Arc<Link>, rest: Rest) {
        let id = link.peer.id.clone();
        let name = link.peer.name.clone();
        let trusted = {
            let mut store = lock(&self.store);
            match store.kept.find_mut(&id) {
                Some(paired) => {
                    // It could have been paired anew since the greeting.
                    if paired.certificate != link.certificate {
                        return;
                    }
                    let known = Paired {
                        name: name.clone(),
                        version: link.peer.version,
                        address: Some(link.address),
                        ..paired.clone()
                    };
                    if *paired != known {
                        *paired = known;
                        save(&store);
                    }
                    true
                }
                None => false,
            }
        };
        {
            let mut devices = lock(&self.devices);
            if self.is_stopped() {
                return;
            }
            let strangers = devices.values().filter(|d| d.pairing != State::Paired);
            if !trusted && strangers.count() >= MOST_STRANGERS {
                return;
            }
            // Pairing goes on over a new link to the very same phone.
            let same = devices
                .get(&id)
                .filter(|old| old.link.certificate == link.certificate);
            let (pairing, request) = match same {
                _ if trusted => (State::Paired, 0),
                Some(old) if old.pairing != State::Paired => (old.pairing, old.request),
                _ => (State::Unpaired, 0),
            };
            let device = Device {
                link: link.clone(),
                pairing,
                request,
            };
            // The phone calls again when it changed networks; the old link is
            // dead even if this side has not noticed.
            if let Some(old) = devices.insert(id.clone(), device) {
                old.link.close();
            }
        }
        log::info!("phone: linked (version {})", link.peer.version);
        if trusted {
            self.connected(&link);
        } else {
            self.tell(Event::Nearby {
                id: id.clone(),
                name: Some(name),
            });
        }
        let most = || match self.linked(&id) {
            Some(_) => MAX_PAIRED,
            None => MAX_UNPAIRED,
        };
        let why = link.listen(rest, most, |packet| self.received(&link, &packet));
        let left = {
            let mut devices = lock(&self.devices);
            let ours = devices
                .get(&id)
                .is_some_and(|device| Arc::ptr_eq(&device.link, &link));
            if ours { devices.remove(&id) } else { None }
        };
        let Some(device) = left else {
            return;
        };
        log::info!("phone: link ended: {why}");
        if device.pairing == State::Paired {
            self.tell(Event::Disconnected { id });
            let _ = self.seek.send(Seek::Lost);
        } else {
            if device.pairing != State::Unpaired {
                self.tell(Event::PairFailed {
                    id: id.clone(),
                    clocks: false,
                });
            }
            self.tell(Event::Nearby { id, name: None });
        }
    }

    fn tell(&self, event: Event) {
        if !self.is_stopped() {
            self.host.on(event);
        }
    }

    fn connected(&self, link: &Link) {
        self.tell(Event::Connected {
            id: link.peer.id.clone(),
            name: link.peer.name.clone(),
            kind: link.peer.kind,
        });
    }

    fn received(self: &Arc<Self>, link: &Arc<Link>, packet: &Packet) {
        let id = &link.peer.id;
        if packet.kind == pair::PAIR {
            self.pairing(link, packet);
            return;
        }
        // Nothing else counts until the user said yes.
        if packet.kind == IDENTITY || self.linked(id).is_none() {
            return;
        }
        if packet.kind == SHARE && packet.payload.is_some() {
            self.take_file(link, packet);
            return;
        }
        let message = plugins::read(packet);
        if let Some(message) = message {
            let hash = match &message {
                Message::Notification(notification) => notification.icon.clone(),
                _ => None,
            };
            self.tell(Event::Said {
                id: id.clone(),
                message,
            });
            let Some(hash) = hash else { return };
            let none = Event::Icon {
                hash: hash.clone(),
                png: Vec::new(),
            };
            let fetching = packet.payload.is_some_and(|payload| {
                self.fetch(link, move |shared, link| {
                    let (ours, from) = (&shared.ours, link.address);
                    let png = transfer::fetch(ours, from, payload, &link.certificate, MOST_ICON);
                    let png = png.inspect_err(|err| log::debug!("phone: an icon: {err}"));
                    shared.tell(Event::Icon {
                        hash,
                        png: png.unwrap_or_default(),
                    });
                })
            });
            if !fetching {
                self.tell(none);
            }
        }
    }

    /// Runs `fetch` beside the link, unless too much is under way.
    fn fetch(
        self: &Arc<Self>,
        link: &Arc<Link>,
        fetch: impl FnOnce(&Self, &Link) + Send + 'static,
    ) -> bool {
        if self.fetches.fetch_add(1, Ordering::Relaxed) >= MOST_FETCHES {
            self.fetches.fetch_sub(1, Ordering::Relaxed);
            return false;
        }
        let (shared, link) = (self.clone(), link.clone());
        let spawned = spawn("phone-fetch", move || {
            fetch(&shared, &link);
            shared.fetches.fetch_sub(1, Ordering::Relaxed);
        });
        if !spawned {
            self.fetches.fetch_sub(1, Ordering::Relaxed);
        }
        spawned
    }

    fn next(&self) -> u64 {
        self.count.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn take_file(self: &Arc<Self>, link: &Arc<Link>, packet: &Packet) {
        let Some(payload) = packet.payload.filter(|_| self.files_wanted) else {
            return;
        };
        let name = packet.text("filename").unwrap_or("file").to_owned();
        let transfer = self.next();
        let failed = Event::FileFailed {
            transfer,
            name: name.clone(),
            sending: false,
        };
        let taken = self.fetch(link, move |shared, link| {
            let told = |done| Event::File {
                transfer,
                name: name.clone(),
                done,
                total: payload.size,
                sending: false,
            };
            shared.tell(told(0));
            let mut steps = Steps::new(payload.size);
            let received = transfer::receive(
                &shared.ours,
                link.address,
                payload,
                &link.certificate,
                &shared.downloads,
                &name,
                |done| {
                    if steps.is_due(done) {
                        shared.tell(told(done));
                    }
                },
            );
            shared.tell(match received {
                Ok(path) => Event::FileDone {
                    transfer,
                    name: name.clone(),
                    path: Some(path),
                },
                Err(err) => {
                    log::warn!("phone: receiving a file: {err}");
                    Event::FileFailed {
                        transfer,
                        name: name.clone(),
                        sending: false,
                    }
                }
            });
        });
        if !taken {
            self.tell(failed);
        }
    }

    fn queue(self: &Arc<Self>, id: &str, files: &[PathBuf]) -> bool {
        let files: Vec<(PathBuf, u64)> = files
            .iter()
            .filter_map(|file| {
                let about = file.metadata().ok().filter(|about| about.is_file())?;
                Some((file.clone(), about.len()))
            })
            .collect();
        let of = (files.len(), files.iter().map(|(_, size)| size).sum());
        let mut queue = lock(&self.files);
        for (file, _) in files {
            let mut out = Outgoing {
                to: id.to_owned(),
                file,
                of,
                transfer: self.next(),
            };
            // The thread that sends goes away after a while without work.
            if let Some(sender) = &*queue {
                match sender.send(out) {
                    Ok(()) => continue,
                    Err(mpsc::SendError(back)) => out = back,
                }
            }
            let (sender, waiting) = mpsc::channel();
            let _ = sender.send(out);
            let weak = Arc::downgrade(self);
            if !spawn("phone-sends", move || send_files(&weak, &waiting)) {
                return false;
            }
            *queue = Some(sender);
        }
        of.0 > 0
    }

    fn give_file(&self, out: &Outgoing) -> io::Result<()> {
        let link = self.linked(&out.to).ok_or(io::ErrorKind::NotConnected)?;
        let mut file = std::fs::File::open(&out.file)?;
        let size = file.metadata()?.len();
        let listener = net::listen(net::FIRST_FILE_PORT)?;
        let name = file_name(&out.file);
        let mut packet = Packet::new(SHARE)
            .with("filename", name.as_str())
            .with("numberOfFiles", out.of.0)
            .with("totalPayloadSize", out.of.1);
        packet.payload = Some(crate::packet::Payload {
            size: Some(size),
            port: listener.local_addr()?.port(),
        });
        link.send(&packet)?;
        let mut steps = Steps::new(Some(size));
        let certificate = &link.certificate;
        let to = link.address;
        transfer::send(
            &self.ours,
            &listener,
            to,
            certificate,
            &mut file,
            size,
            |done| {
                if steps.is_due(done) {
                    self.tell(Event::File {
                        transfer: out.transfer,
                        name: name.clone(),
                        done,
                        total: Some(size),
                        sending: true,
                    });
                }
            },
        )
    }

    fn keys(&self, link: &Link, at: Option<i64>) -> String {
        let ours = public_key(&self.ours.certificate).unwrap_or_default();
        // The handshake went through, so there is a key in it.
        let theirs = public_key(&link.certificate).unwrap_or_default();
        pair::code(&ours, &theirs, at)
    }

    fn pairing(self: &Arc<Self>, link: &Arc<Link>, packet: &Packet) {
        let id = link.peer.id.clone();
        let outcome = {
            let mut devices = lock(&self.devices);
            let Some(device) = devices.get_mut(&id) else {
                return;
            };
            let version = link.peer.version;
            let (state, outcome) = pair::received(device.pairing, packet, version, now_ms() / 1000);
            let was = std::mem::replace(&mut device.pairing, state);
            if outcome != Outcome::Nothing {
                device.request = self.next();
            }
            (was, state, outcome, device.request)
        };
        let (was, state, outcome, request) = outcome;
        // Asking again takes away the trust there was.
        if was == State::Paired && state != State::Paired {
            self.forget_kept(&id);
            self.tell(Event::Unpaired { id: id.clone() });
        }
        match outcome {
            Outcome::Nothing | Outcome::Unpaired => {}
            Outcome::Ask => {
                let State::AskedByPhone(at) = state else {
                    return;
                };
                self.tell(Event::PairAsked {
                    id: id.clone(),
                    name: link.peer.name.clone(),
                    code: self.keys(link, at),
                });
                self.expire(id, request, pair::ASK_FOR);
            }
            Outcome::Paired => self.trust(link),
            Outcome::Refused | Outcome::Clocks => self.tell(Event::PairFailed {
                id,
                clocks: outcome == Outcome::Clocks,
            }),
        }
    }

    fn ask(self: &Arc<Self>, id: &str) {
        let now = now_ms() / 1000;
        let asked = {
            let mut devices = lock(&self.devices);
            match devices.get_mut(id) {
                Some(device) if device.pairing == State::Unpaired => {
                    device.pairing = State::Asked(now);
                    device.request = self.next();
                    Some((device.link.clone(), device.request))
                }
                Some(device) if matches!(device.pairing, State::AskedByPhone(_)) => None,
                _ => return,
            }
        };
        // Both asked at once, so both agree.
        let Some((link, request)) = asked else {
            self.answer(id, true);
            return;
        };
        let at = (link.peer.version >= 8).then_some(now);
        self.tell(Event::PairWaiting {
            id: id.to_owned(),
            name: link.peer.name.clone(),
            code: self.keys(&link, at),
        });
        if link.send(&pair::request(now)).is_ok() {
            self.expire(id.to_owned(), request, pair::ANSWER_WITHIN);
        }
    }

    fn answer(&self, id: &str, yes: bool) {
        let link = {
            let mut devices = lock(&self.devices);
            let Some(device) = devices.get_mut(id) else {
                return;
            };
            if matches!(device.pairing, State::Paired | State::Unpaired) {
                return;
            }
            // A request of one's own can only be taken back.
            let yes = yes && matches!(device.pairing, State::AskedByPhone(_));
            device.pairing = if yes { State::Paired } else { State::Unpaired };
            device.request = self.next();
            device.link.clone()
        };
        let agreed = lock(&self.devices)
            .get(id)
            .is_some_and(|device| device.pairing == State::Paired);
        if link.send(&pair::answer(agreed)).is_err() {
            return;
        }
        if agreed {
            self.trust(&link);
        } else {
            self.tell(Event::PairFailed {
                id: id.to_owned(),
                clocks: false,
            });
        }
    }

    /// From here on only this very certificate gets in.
    fn trust(&self, link: &Link) {
        let id = link.peer.id.clone();
        {
            let mut store = lock(&self.store);
            store.kept.paired.retain(|paired| paired.id != id);
            store.kept.paired.push(Paired {
                id: id.clone(),
                name: link.peer.name.clone(),
                certificate: link.certificate.clone(),
                version: link.peer.version,
                address: Some(link.address),
            });
            save(&store);
        }
        self.tell(Event::Paired { id });
        self.connected(link);
    }

    fn forget_kept(&self, id: &str) -> bool {
        let mut store = lock(&self.store);
        let before = store.kept.paired.len();
        store.kept.paired.retain(|paired| paired.id != id);
        let known = store.kept.paired.len() != before;
        if known {
            save(&store);
        }
        known
    }

    fn forget(&self, id: &str, tell_phone: bool) {
        let link = {
            let mut devices = lock(&self.devices);
            devices.get_mut(id).map(|device| {
                device.pairing = State::Unpaired;
                device.link.clone()
            })
        };
        let known = self.forget_kept(id);
        if let Some(link) = link {
            if tell_phone {
                let _ = link.send(&pair::answer(false));
            }
            if !self.open.load(Ordering::Relaxed) {
                link.close();
            }
        }
        if known {
            self.tell(Event::Unpaired { id: id.to_owned() });
        }
    }

    /// Gives up on a request nobody answered.
    fn expire(self: &Arc<Self>, id: String, request: u64, after: Duration) {
        let weak = Arc::downgrade(self);
        spawn("phone-pairs", move || {
            thread::sleep(after);
            let Some(shared) = weak.upgrade() else {
                return;
            };
            let expired = {
                let mut devices = lock(&shared.devices);
                match devices.get_mut(&id) {
                    Some(device)
                        if device.request == request
                            && matches!(
                                device.pairing,
                                State::Asked(_) | State::AskedByPhone(_)
                            ) =>
                    {
                        device.pairing = State::Unpaired;
                        true
                    }
                    _ => false,
                }
            };
            if expired {
                shared.tell(Event::PairFailed { id, clocks: false });
            }
        });
    }
}

fn save(store: &Store) {
    if let Err(err) = store.save() {
        log::warn!("phone: the pairing was not saved: {err}");
    }
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .map_or_else(|| "file".into(), |name| name.to_string_lossy().into_owned())
}

/// One file after the other, until there was nothing for a while.
fn send_files(shared: &Weak<Shared>, waiting: &Receiver<Outgoing>) {
    while let Ok(out) = waiting.recv_timeout(Duration::from_secs(10)) {
        let Some(shared) = shared.upgrade() else {
            return;
        };
        let name = file_name(&out.file);
        let transfer = out.transfer;
        shared.tell(match shared.give_file(&out) {
            Ok(()) => Event::FileDone {
                transfer,
                name: file_name(&out.file),
                path: None,
            },
            Err(err) => {
                log::warn!("phone: sending a file: {err}");
                Event::FileFailed {
                    transfer,
                    name,
                    sending: true,
                }
            }
        });
    }
}

/// Says when progress is worth telling: every hundredth, or every 4 MB when
/// the size is not known.
struct Steps {
    step: u64,
    next: u64,
}

impl Steps {
    fn new(size: Option<u64>) -> Self {
        let step = size.map_or(4 << 20, |size| (size / 100).max(256 * 1024));
        Self { step, next: step }
    }

    fn is_due(&mut self, done: u64) -> bool {
        let due = done >= self.next;
        if due {
            self.next = done + self.step;
        }
        due
    }
}
