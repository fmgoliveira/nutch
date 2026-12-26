//! The linked phone (D47): runs the link of `nutch-phone` and does on Windows
//! what comes of it. It is started once a phone is paired, or to pair one, and
//! not with the other providers: a change of settings must not cut the link.
//!
//! One thread takes everything in turn. It waits without a time limit.

use std::ffi::c_void;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use nutch_core::config;
use nutch_core::msg::Msg;
use nutch_core::phone::{Command, News, Phones};
use nutch_core::provider::Result;
use nutch_phone::ancs::PREFIX;
use nutch_phone::plugins::Request;
use nutch_phone::service::Options;
use nutch_phone::state::{LONGEST_CLIPBOARD, State, Step};
use nutch_phone::{Event, Host, Service, store};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::IpHelper::{
    CancelMibChangeNotify2, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
    GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses, IF_TYPE_SOFTWARE_LOOPBACK,
    IP_ADAPTER_ADDRESSES_LH, MIB_NOTIFICATION_TYPE, MIB_UNICASTIPADDRESS_ROW,
    NotifyUnicastIpAddressChange,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::{FOLDERID_Downloads, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

use crate::{image, iphone, phone_clipboard};

enum Job {
    Event(Event),
    Command(Command),
    /// Something was copied on this computer.
    Copied,
    /// An address came or went.
    Network,
    Stop,
}

/// Where the keys and pairings are.
fn folder() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("nutch"))
}

/// Whether there is a phone to run this for.
pub fn is_paired() -> bool {
    folder().is_some_and(|folder| store::has_phone(&folder))
}

/// Runs until dropped.
pub struct Link {
    jobs: Sender<Job>,
}

impl Link {
    /// `levels` are the battery levels to warn at, and `icon` the side of a
    /// notification's icon in pixels.
    pub fn start(
        settings: config::Phone,
        levels: Vec<u8>,
        icon: u32,
        tx: Sender<Msg>,
    ) -> Result<Self> {
        let folder = folder().ok_or("no folder for the phone's keys")?;
        let (jobs, waiting) = mpsc::channel();
        let sender = jobs.clone();
        thread::Builder::new().name("phone".into()).spawn(move || {
            // SAFETY: once on this thread, which only uses the multithreaded
            // apartment, for decoding icons.
            let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if let Err(err) = run(settings, levels, icon, folder, &tx, sender, &waiting) {
                log::warn!("phone: {err}");
                let _ = tx.send(Msg::PhoneNews(News::Broken));
            }
            if com.is_ok() {
                // SAFETY: undoes the call above.
                unsafe { CoUninitialize() };
            }
        })?;
        Ok(Self { jobs })
    }

    pub fn run(&self, command: Command) {
        // The receiver only goes away on shutdown.
        let _ = self.jobs.send(Job::Command(command));
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.jobs.send(Job::Stop);
    }
}

struct Passing(Sender<Job>);

impl Host for Passing {
    fn on(&self, event: Event) {
        let _ = self.0.send(Job::Event(event));
    }

    fn broadcasts(&self) -> Vec<Ipv4Addr> {
        broadcasts()
    }
}

/// The broadcast address of each network this computer is on.
fn broadcasts() -> Vec<Ipv4Addr> {
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size = 16 * 1024u32;
    let mut found = Vec::new();
    for _ in 0..3 {
        // Aligned for the structures in it.
        let mut buffer = vec![0u64; size.div_ceil(8) as usize];
        let first = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: the buffer is as long as said and outlives the list in it.
        unsafe {
            match GetAdaptersAddresses(AF_INET.0.into(), flags, None, Some(first), &mut size) {
                0 => {}
                // `ERROR_BUFFER_OVERFLOW`, with the size it needs.
                111 => continue,
                _ => return found,
            }
            let mut next = first.cast_const();
            while let Some(adapter) = next.as_ref() {
                next = adapter.Next;
                if adapter.OperStatus != IfOperStatusUp
                    || adapter.IfType == IF_TYPE_SOFTWARE_LOOPBACK
                {
                    continue;
                }
                let mut address = adapter.FirstUnicastAddress.cast_const();
                while let Some(one) = address.as_ref() {
                    address = one.Next;
                    let socket = one.Address.lpSockaddr.cast::<SOCKADDR_IN>();
                    // Only IPv4 was asked for.
                    let Some(socket) = socket.as_ref() else {
                        continue;
                    };
                    let ip = u32::from_be(socket.sin_addr.S_un.S_addr);
                    found.extend(broadcast(ip.into(), one.OnLinkPrefixLength));
                }
            }
        }
        return found;
    }
    found
}

/// `None` where there is nobody else on the network.
fn broadcast(address: Ipv4Addr, prefix: u8) -> Option<Ipv4Addr> {
    let hosts = u32::MAX.checked_shr(prefix.into()).filter(|h| *h > 1)?;
    Some(Ipv4Addr::from(u32::from(address) | hosts))
}

unsafe extern "system" fn address_changed(
    context: *const c_void,
    _: *const MIB_UNICASTIPADDRESS_ROW,
    _: MIB_NOTIFICATION_TYPE,
) {
    // SAFETY: the sender boxed by `Addresses`, alive until cancelled.
    let jobs = unsafe { &*context.cast::<Sender<Job>>() };
    let _ = jobs.send(Job::Network);
}

/// Hears of addresses that come and go.
struct Addresses {
    handle: HANDLE,
    _context: Box<Sender<Job>>,
}

impl Addresses {
    fn watch(jobs: Sender<Job>) -> Result<Self> {
        let context = Box::new(jobs);
        let mut handle = HANDLE::default();
        // SAFETY: the context outlives the registration, which is cancelled
        // on drop.
        let status = unsafe {
            NotifyUnicastIpAddressChange(
                AF_INET,
                Some(address_changed),
                Some((&raw const *context).cast()),
                false,
                &mut handle,
            )
        };
        status.ok()?;
        Ok(Self {
            handle,
            _context: context,
        })
    }
}

impl Drop for Addresses {
    fn drop(&mut self) {
        // SAFETY: registered by this value; waits for a call under way.
        let _ = unsafe { CancelMibChangeNotify2(self.handle) };
    }
}

fn downloads(settings: &config::Phone) -> Result<PathBuf> {
    if !settings.downloads.trim().is_empty() {
        return Ok(PathBuf::from(settings.downloads.trim()));
    }
    // SAFETY: the string is freed once, after it was copied.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None)?;
        let text = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        Ok(PathBuf::from(text?))
    }
}

fn own_name(settings: &config::Phone) -> String {
    let given = settings.name.trim();
    if given.is_empty() {
        std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Nutch".to_owned())
    } else {
        given.to_owned()
    }
}

struct Worker {
    service: Service,
    state: State,
    jobs: Sender<Job>,
    clipboard: bool,
    /// An iPhone's notifications, if they are wanted.
    iphone: Option<iphone::Watch>,
    watch: Option<phone_clipboard::Watch>,
    /// What went over last, in either direction, so it does not go back.
    copied: Option<String>,
    icon: u32,
}

fn run(
    settings: config::Phone,
    levels: Vec<u8>,
    icon: u32,
    folder: PathBuf,
    tx: &Sender<Msg>,
    jobs: Sender<Job>,
    waiting: &Receiver<Job>,
) -> Result<()> {
    let options = Options {
        name: own_name(&settings),
        folder,
        downloads: downloads(&settings)?,
        files: settings.files,
    };
    let service = Service::start(options, Passing(jobs.clone()))?;
    let _addresses = Addresses::watch(jobs.clone())
        .inspect_err(|err| log::warn!("phone: changes of network go unnoticed: {err}"));
    let iphone = (settings.iphone && settings.notifications).then(|| {
        let jobs = jobs.clone();
        iphone::Watch::start(move |event| {
            let _ = jobs.send(Job::Event(event));
        })
    });
    let iphone = iphone
        .transpose()
        .inspect_err(|err| log::warn!("iphone: {err}"))
        .unwrap_or_default();
    let mut worker = Worker {
        state: State::new(settings.clone(), levels, service.paired()),
        service,
        jobs,
        clipboard: settings.clipboard,
        iphone,
        watch: None,
        copied: None,
        icon,
    };
    let mut shown: Option<Phones> = None;
    loop {
        // A burst, such as every notification on connecting, is shown once.
        if shown.as_ref() != Some(&worker.state.phones) {
            let phones = worker.state.phones.clone();
            if tx.send(Msg::Phone(Arc::new(phones.clone()))).is_err() {
                return Ok(());
            }
            shown = Some(phones);
        }
        let mut job = waiting.recv()?;
        let mut news = Vec::new();
        loop {
            if matches!(job, Job::Stop) {
                return Ok(());
            }
            worker.take(job, &mut news);
            match waiting.try_recv() {
                Ok(next) => job = next,
                Err(_) => break,
            }
        }
        if !news.is_empty() {
            // What it is about has to be there first.
            let phones = worker.state.phones.clone();
            let _ = tx.send(Msg::Phone(Arc::new(phones.clone())));
            shown = Some(phones);
            for one in news {
                let _ = tx.send(Msg::PhoneNews(one));
            }
        }
        worker.watch_clipboard();
    }
}

impl Worker {
    fn take(&mut self, job: Job, news: &mut Vec<News>) {
        let steps = match job {
            Job::Event(Event::Icon { hash, png }) => {
                if !self.state.wants_icon(&hash) {
                    return;
                }
                let pixels = (!png.is_empty())
                    .then(|| image::decode(&png, self.icon))
                    .and_then(|decoded| {
                        decoded
                            .inspect_err(|err| log::debug!("phone: an icon: {err}"))
                            .ok()
                    });
                self.state.icon(&hash, pixels)
            }
            Job::Event(event) => self.state.event(event),
            Job::Command(command) => self.state.command(command),
            Job::Copied => {
                self.send_clipboard(false);
                return;
            }
            Job::Network => {
                self.service.look();
                return;
            }
            Job::Stop => return,
        };
        for step in steps {
            match step {
                Step::Ask(id, request) if id.starts_with(PREFIX) => {
                    if let Some(iphone) = &self.iphone {
                        iphone.ask(&id, request);
                    }
                }
                Step::Ask(id, request) => {
                    self.service.request(&id, &request);
                }
                Step::News(one) => news.push(one),
                Step::Copy(text) => {
                    self.copied = Some(text.clone());
                    if let Err(err) = phone_clipboard::write(&text, false) {
                        log::warn!("phone: cannot fill the clipboard: {err}");
                    }
                }
                Step::SendClipboard => self.send_clipboard(true),
                Step::Look => self.service.look(),
                Step::Open(open) => self.service.set_open(open),
                Step::Pair(id) => self.service.pair(&id),
                Step::Answer(id, yes) => self.service.answer(&id, yes),
                Step::Unpair(id) => self.service.unpair(&id),
                Step::Files(id, files) => {
                    self.service.send_files(&id, &files);
                }
            }
        }
    }

    /// `asked` sends it even if it went over before.
    fn send_clipboard(&mut self, asked: bool) {
        let Some(id) = self.state.phones.connected().map(|phone| phone.id.clone()) else {
            return;
        };
        let Some(text) = phone_clipboard::read(LONGEST_CLIPBOARD) else {
            return;
        };
        if asked || self.copied.as_ref() != Some(&text) {
            self.service.request(&id, &Request::Clipboard(text.clone()));
            self.copied = Some(text);
        }
    }

    /// The clipboard is watched only while there is a phone to tell.
    fn watch_clipboard(&mut self) {
        let wanted = self.clipboard && self.state.phones.connected().is_some();
        if wanted == self.watch.is_some() {
            return;
        }
        if !wanted {
            self.watch = None;
            return;
        }
        let jobs = self.jobs.clone();
        let watch = phone_clipboard::Watch::start(move || {
            let _ = jobs.send(Job::Copied);
        });
        self.watch = watch
            .inspect_err(|err| log::warn!("phone: cannot watch the clipboard: {err}"))
            .ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_broadcast_address() {
        let at = |a, b, c, d| Ipv4Addr::new(a, b, c, d);
        let home = broadcast(at(192, 168, 1, 20), 24);
        assert_eq!(home, Some(at(192, 168, 1, 255)));
        let wide = broadcast(at(10, 0, 3, 7), 22);
        assert_eq!(wide, Some(at(10, 0, 3, 255)));
        // A VPN with one address has nobody to call.
        assert_eq!(broadcast(at(100, 64, 0, 1), 32), None);
        assert_eq!(broadcast(at(10, 0, 0, 1), 31), None);
    }
}
