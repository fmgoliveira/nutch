//! Two of these services on one machine, talking for real.

use std::fs;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use nutch_phone::plugins::{Message, Request};
use nutch_phone::service::Options;
use nutch_phone::{Event, Host, Service};

struct Ears(Sender<Event>);

impl Host for Ears {
    fn on(&self, event: Event) {
        let _ = self.0.send(event);
    }

    fn broadcasts(&self) -> Vec<Ipv4Addr> {
        vec![Ipv4Addr::new(127, 255, 255, 255)]
    }
}

struct One {
    service: Service,
    events: Receiver<Event>,
    folder: PathBuf,
}

impl One {
    fn start(port: u16, folder: &Path, name: &str) -> Self {
        let (tx, events) = mpsc::channel();
        let options = Options {
            name: name.into(),
            folder: folder.join(name),
            downloads: folder.join(name).join("files"),
            files: true,
        };
        Self {
            service: Service::start_on(port, options, Ears(tx)).unwrap(),
            events,
            folder: folder.join(name),
        }
    }

    /// Waits for the first event that `pick` takes.
    fn wait<T>(&self, what: &str, pick: impl Fn(&Event) -> Option<T>) -> T {
        let until = Instant::now() + Duration::from_secs(10);
        let mut seen = Vec::new();
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            let Ok(event) = self.events.recv_timeout(left) else {
                break;
            };
            if let Some(found) = pick(&event) {
                return found;
            }
            seen.push(event);
        }
        panic!("no {what} in {seen:#?}");
    }

    fn said(&self) -> Message {
        self.wait("message", |event| match event {
            Event::Said { message, .. } => Some(message.clone()),
            _ => None,
        })
    }
}

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("nutch-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn nearby(event: &Event) -> Option<String> {
    match event {
        Event::Nearby { id, name: Some(_) } => Some(id.clone()),
        _ => None,
    }
}

fn connected(event: &Event) -> Option<String> {
    match event {
        Event::Connected { id, .. } => Some(id.clone()),
        _ => None,
    }
}

#[test]
fn pairs_talks_sends_files_and_finds_itself_again() {
    let folder = folder("pairs");
    let port = 41716;
    let pc = One::start(port, &folder, "PC");
    let phone = One::start(port, &folder, "Phone");
    // Neither lets strangers in yet.
    assert!(pc.events.recv_timeout(Duration::from_millis(500)).is_err());

    // The phone waits for the computer, so that only one of them calls.
    phone.service.set_open(true);
    std::thread::sleep(Duration::from_millis(200));
    pc.service.set_open(true);
    let phone_id = pc.wait("phone nearby", nearby);
    let pc_id = phone.wait("computer nearby", nearby);
    assert!(
        !pc.service.request(&phone_id, &Request::Ring),
        "not paired yet"
    );

    pc.service.pair(&phone_id);
    let shown = pc.wait("own code", |event| match event {
        Event::PairWaiting { code, .. } => Some(code.clone()),
        _ => None,
    });
    let asked = phone.wait("question", |event| match event {
        Event::PairAsked { code, .. } => Some(code.clone()),
        _ => None,
    });
    assert_eq!(shown, asked);
    phone.service.answer(&pc_id, true);
    pc.wait("connection", connected);
    phone.wait("connection", connected);
    assert_eq!(
        pc.service.paired(),
        [(phone_id.clone(), "Phone".to_owned())]
    );
    pc.service.set_open(false);
    phone.service.set_open(false);

    // Longer than one TLS record and than the send buffer.
    let long = "á".repeat(300_000);
    let sent = Request::Clipboard(long.clone());
    assert!(phone.service.request(&pc_id, &sent));
    assert_eq!(pc.said(), Message::Clipboard(long, None));

    let bytes: Vec<u8> = (0..3_000_000_u32).map(|n| (n % 251) as u8).collect();
    let file = folder.join("photo.jpg");
    let empty = folder.join("empty.txt");
    fs::write(&file, &bytes).unwrap();
    fs::write(&empty, b"").unwrap();
    let files = [file, empty, folder.join("missing")];
    assert!(pc.service.send_files(&phone_id, &files));
    let done = |one: &One| {
        one.wait("file", |event| match event {
            Event::FileDone { path, .. } => Some(path.clone()),
            Event::FileFailed { name, .. } => panic!("{name} failed"),
            _ => None,
        })
    };
    let (first, second) = (done(&phone).unwrap(), done(&phone).unwrap());
    assert!(first.starts_with(phone.folder.join("files")));
    let mut sizes = [first, second].map(|path| fs::read(path).unwrap());
    sizes.sort_by_key(Vec::len);
    assert!(sizes[0].is_empty() && sizes[1] == bytes);
    assert_eq!((done(&pc), done(&pc)), (None, None));

    // The phone restarts and comes back without being asked anything.
    drop(phone);
    pc.wait("goodbye", |event| {
        matches!(event, Event::Disconnected { .. }).then_some(())
    });
    let phone = One::start(port, &folder, "Phone");
    assert_eq!(pc.wait("return", connected), phone_id);
    phone.wait("return", connected);

    phone.service.unpair(&pc_id);
    pc.wait("unpairing", |event| {
        matches!(event, Event::Unpaired { .. }).then_some(())
    });
    assert!(pc.service.paired().is_empty());
    assert!(!pc.service.request(&phone_id, &Request::Ring));
    drop((pc, phone));
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_phone_with_another_key_is_turned_away() {
    let folder = folder("imposter");
    let port = 41717;
    let pc = One::start(port, &folder, "PC");
    let phone = One::start(port, &folder, "Phone");
    // The phone waits for the computer, so that only one of them calls.
    phone.service.set_open(true);
    std::thread::sleep(Duration::from_millis(200));
    pc.service.set_open(true);
    let phone_id = pc.wait("phone nearby", nearby);
    let pc_id = phone.wait("computer nearby", nearby);
    phone.service.pair(&pc_id);
    pc.wait("question", |event| {
        matches!(event, Event::PairAsked { .. }).then_some(())
    });
    pc.service.answer(&phone_id, true);
    pc.wait("connection", connected);
    phone.wait("connection", connected);
    drop(phone);
    pc.wait("goodbye", |event| {
        matches!(event, Event::Disconnected { .. }).then_some(())
    });

    // The same id with a key of its own.
    let kept = folder.join("Phone").join("phone.json");
    let mut stolen: serde_json::Value = serde_json::from_slice(&fs::read(&kept).unwrap()).unwrap();
    drop(One::start(port, &folder, "Imposter"));
    let other = fs::read(folder.join("Imposter").join("phone.json")).unwrap();
    let other: serde_json::Value = serde_json::from_slice(&other).unwrap();
    stolen["certificate"] = other["certificate"].clone();
    stolen["key"] = other["key"].clone();
    fs::write(&kept, stolen.to_string()).unwrap();
    let phone = One::start(port, &folder, "Phone");
    phone.service.look();
    let until = Instant::now() + Duration::from_secs(3);
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        if let Ok(event) = pc.events.recv_timeout(left) {
            assert!(!matches!(event, Event::Connected { .. }), "let in");
        }
    }
    drop((pc, phone));
    fs::remove_dir_all(&folder).unwrap();
}
