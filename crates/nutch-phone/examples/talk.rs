//! Pairs with whatever phone asks and prints what it says, to try the link
//! without the island: `cargo run -p nutch-phone --example talk -- <folder>`.
//! Lines typed in: `pair <id>`, `clip <text>`, `ring <id>`, `file <path>`.

use std::io::BufRead;
use std::net::Ipv4Addr;
use std::path::PathBuf;

use nutch_phone::plugins::Request;
use nutch_phone::service::Options;
use nutch_phone::{Event, Host, Service};

struct Print;

impl Host for Print {
    fn on(&self, event: Event) {
        match event {
            Event::Icon { hash, png } => println!("icon {hash}: {} bytes", png.len()),
            event => println!("{event:?}"),
        }
    }

    fn broadcasts(&self) -> Vec<Ipv4Addr> {
        let given = std::env::var("BROADCAST").ok();
        given
            .and_then(|text| text.parse().ok())
            .into_iter()
            .collect()
    }
}

struct Log;

impl log::Log for Log {
    fn enabled(&self, about: &log::Metadata) -> bool {
        about.target().starts_with("nutch_phone")
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            println!("{}", record.args());
        }
    }

    fn flush(&self) {}
}

fn main() -> std::io::Result<()> {
    let _ = log::set_logger(&Log);
    log::set_max_level(log::LevelFilter::Debug);
    let folder = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "phone-talk".into()),
    );
    let options = Options {
        name: "Nutch talk".into(),
        downloads: folder.join("files"),
            files: true,
        folder,
    };
    let service = Service::start(options, Print)?;
    service.set_open(true);
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let (command, rest) = line.split_once(' ').unwrap_or((&line, ""));
        let phone = service.paired().first().map(|(id, _)| id.clone());
        let phone = phone.unwrap_or_default();
        let done = match command {
            "pair" => {
                service.pair(rest);
                true
            }
            "yes" => {
                service.answer(rest, true);
                true
            }
            "clip" => service.request(&phone, &Request::Clipboard(rest.into())),
            "ring" => service.request(&phone, &Request::Ring),
            "file" => service.send_files(&phone, &[rest.into()]),
            _ => false,
        };
        println!("{command}: {done}");
    }
    Ok(())
}
