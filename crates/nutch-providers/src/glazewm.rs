//! GlazeWM workspaces over its IPC WebSocket (checked against GlazeWM 3.10.1).
//!
//! After any subscribed event the monitors are queried again, so the state is
//! always GlazeWM's own and no event has to be interpreted.

use std::io;
use std::net::{Shutdown, TcpStream};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use nutch_core::config::WindowManager;
use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use nutch_core::store::{Workspace, WorkspaceMonitor};
use serde::Deserialize;
use tungstenite::{Message, WebSocket};

const ADDRESS: &str = "127.0.0.1:6123";
const QUERY: &str = "query monitors";
// GlazeWM 3.10.1 has no `workspace_created`: a new workspace is activated.
const SUBSCRIBE: &str = "sub -e workspace_activated workspace_deactivated workspace_updated                          focus_changed";
const MAX_BACKOFF: Duration = Duration::from_secs(30);

/// Runs GlazeWM commands, such as `focus --next-workspace`.
#[derive(Clone)]
pub struct Commands(Sender<String>);

impl Commands {
    pub fn run(&self, command: impl Into<String>) {
        // The receiver only goes away on shutdown.
        let _ = self.0.send(command.into());
    }
}

/// Shared with the reading thread, to stop it.
#[derive(Default)]
struct Link {
    stopped: bool,
    stream: Option<TcpStream>,
}

pub struct GlazeWm {
    link: Arc<Mutex<Link>>,
    commands: Option<Receiver<String>>,
}

impl GlazeWm {
    pub fn new() -> (Self, Commands) {
        let (tx, rx) = mpsc::channel();
        let provider = Self {
            link: Arc::default(),
            commands: Some(rx),
        };
        (provider, Commands(tx))
    }
}

impl Provider for GlazeWm {
    fn id(&self) -> &'static str {
        "glazewm"
    }

    fn start(&mut self, tx: Sender<Msg>, _: &ProviderConfig) -> Result<()> {
        let link = self.link.clone();
        thread::Builder::new()
            .name("glazewm".into())
            .spawn(move || listen(&link, &tx))?;
        if let Some(commands) = self.commands.take() {
            thread::Builder::new()
                .name("glazewm-commands".into())
                .spawn(move || send_commands(&commands))?;
        }
        Ok(())
    }

    /// Events are pushed whether or not the dots are on screen.
    fn set_demand(&mut self, _: Demand) {}

    fn stop(&mut self) {
        if let Ok(mut link) = self.link.lock() {
            link.stopped = true;
            if let Some(stream) = link.stream.take() {
                // Ends the blocked read.
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
    }
}

fn connect() -> Result<WebSocket<TcpStream>> {
    let stream = TcpStream::connect_timeout(&ADDRESS.parse()?, Duration::from_secs(2))?;
    stream.set_nodelay(true)?;
    let (socket, _) = tungstenite::client(format!("ws://{ADDRESS}"), stream)
        .map_err(|err| io::Error::other(err.to_string()))?;
    Ok(socket)
}

/// Keeps a subscribed connection, reconnecting with a backoff of 1 to 30 s.
fn listen(link: &Mutex<Link>, tx: &Sender<Msg>) {
    let stopped = || link.lock().map_or(true, |link| link.stopped);
    let mut backoff = Duration::from_secs(1);
    let mut online = None;
    while !stopped() {
        match session(link, tx, &mut online) {
            Ok(()) => return,
            Err(err) => log::debug!("glazewm: {err}"),
        }
        if online == Some(true) {
            // It was reachable until now, so try again soon. The store starts
            // without workspaces, so only losing GlazeWM is worth saying: with
            // `wm: auto` komorebi may be the one that answers.
            backoff = Duration::from_secs(1);
            if tx
                .send(Msg::Workspaces(WindowManager::Glazewm, None))
                .is_err()
            {
                return;
            }
        }
        online = Some(false);
        thread::sleep(backoff);
        backoff = (backoff * 2).min(MAX_BACKOFF);
    }
}

/// One connection. Returns `Ok` only when the receiver is gone or stopped.
fn session(link: &Mutex<Link>, tx: &Sender<Msg>, online: &mut Option<bool>) -> Result<()> {
    let mut socket = connect()?;
    {
        let mut link = link.lock().map_err(|_| "poisoned")?;
        if link.stopped {
            return Ok(());
        }
        link.stream = Some(socket.get_ref().try_clone()?);
    }
    socket.send(Message::text(SUBSCRIBE))?;
    socket.send(Message::text(QUERY))?;
    loop {
        let Message::Text(text) = socket.read()? else {
            continue;
        };
        match parse(text.as_str())? {
            Incoming::Monitors(monitors) => {
                *online = Some(true);
                if tx
                    .send(Msg::Workspaces(WindowManager::Glazewm, Some(monitors)))
                    .is_err()
                {
                    return Ok(());
                }
            }
            Incoming::Event => socket.send(Message::text(QUERY))?,
            Incoming::Other => {}
        }
    }
}

fn send_commands(commands: &Receiver<String>) {
    let mut socket: Option<WebSocket<TcpStream>> = None;
    while let Ok(command) = commands.recv() {
        let message = format!("command {command}");
        // One retry, on a fresh connection, if the old one is dead.
        for _ in 0..2 {
            if socket.is_none() {
                socket = connect()
                    .inspect_err(|err| log::debug!("glazewm: {err}"))
                    .ok();
            }
            let Some(open) = socket.as_mut() else { break };
            // Reading the reply keeps the connection's buffer empty.
            match open
                .send(Message::text(message.clone()))
                .and_then(|()| open.read())
            {
                Ok(reply) => {
                    log::debug!("glazewm {command}: {reply}");
                    break;
                }
                Err(_) => socket = None,
            }
        }
    }
}

enum Incoming {
    Monitors(Vec<WorkspaceMonitor>),
    /// A subscribed event: something changed.
    Event,
    Other,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Envelope {
    message_type: String,
    #[serde(default)]
    client_message: Option<String>,
    #[serde(default)]
    data: serde_json::Value,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Deserialize)]
struct Monitors {
    monitors: Vec<Monitor>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Monitor {
    device_name: String,
    #[serde(default)]
    children: Vec<Child>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Child {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    is_displayed: bool,
    #[serde(default)]
    has_focus: bool,
    /// A workspace's windows and containers, only counted.
    #[serde(default)]
    children: Vec<serde::de::IgnoredAny>,
}

fn parse(text: &str) -> Result<Incoming> {
    let envelope: Envelope = serde_json::from_str(text)?;
    if let Some(error) = envelope.error {
        log::warn!("glazewm: {error}");
    }
    if envelope.message_type == "event_subscription" {
        return Ok(Incoming::Event);
    }
    if envelope.client_message.as_deref() != Some(QUERY) {
        return Ok(Incoming::Other);
    }
    let data: Monitors = serde_json::from_value(envelope.data)?;
    let monitors = data
        .monitors
        .into_iter()
        .map(|monitor| WorkspaceMonitor {
            device: monitor.device_name,
            workspaces: monitor
                .children
                .into_iter()
                .filter(|child| child.kind == "workspace")
                .map(|child| Workspace {
                    name: child.name,
                    displayed: child.is_displayed,
                    focused: child.has_focus,
                    empty: child.children.is_empty(),
                    windows: Vec::new(),
                })
                .collect(),
        })
        .collect();
    Ok(Incoming::Monitors(monitors))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_monitors_reply() {
        let reply = r#"{"messageType":"client_response","clientMessage":"query monitors",
            "data":{"monitors":[{"type":"monitor","deviceName":"\\\\.\\DISPLAY1","x":0,
              "children":[{"type":"workspace","name":"1","isDisplayed":false,"hasFocus":false,"children":[]},
                          {"type":"workspace","name":"3","isDisplayed":true,"hasFocus":true,"children":[{"type":"window"}]}]}]},
            "error":null,"success":true}"#;
        let Incoming::Monitors(monitors) = parse(reply).unwrap() else {
            panic!("not monitors");
        };
        assert_eq!(monitors[0].device, r"\\.\DISPLAY1");
        let names: Vec<_> = monitors[0]
            .workspaces
            .iter()
            .map(|w| (w.name.as_str(), w.displayed, w.empty))
            .collect();
        assert_eq!(names, [("1", false, true), ("3", true, false)]);
    }

    #[test]
    fn events_and_other_replies_are_told_apart() {
        let event = r#"{"messageType":"event_subscription","data":{"eventType":"focus_changed"},"error":null}"#;
        assert!(matches!(parse(event), Ok(Incoming::Event)));
        let other = r#"{"messageType":"client_response","clientMessage":"sub -e focus_changed","data":{},"error":null}"#;
        assert!(matches!(parse(other), Ok(Incoming::Other)));
        assert!(parse("not json").is_err());
    }
}
