//! Script widgets (D16): a command whose output is the widget's JSON, either
//! run every interval while the widget is on screen, or left running and read
//! line by line.
//!
//! Each script has a thread of its own, since reading a program blocks. Every
//! process is started without a window in one job object, so that all of them,
//! and theirs, end when the config changes or the island exits, however it
//! exits.

use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use nutch_core::config::{Script, ScriptMode, file};
use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use nutch_core::script::{parse, split_command};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::core::PCWSTR;

/// A run that takes longer is ended.
const RUN_LIMIT: Duration = Duration::from_secs(30);
/// The most read of one run or one line.
const OUTPUT_LIMIT: u64 = 64 * 1024;
/// Waits before a stream that ended is started again, doubling up to the last.
const RESTART: (Duration, Duration) = (Duration::from_secs(1), Duration::from_secs(30));

enum Signal {
    /// Whether this interval script should be running.
    Wanted(bool),
    Stop,
}

/// A job object whose processes die with it.
struct Job(HANDLE);

// SAFETY: job handles may be used from any thread.
unsafe impl Send for Job {}
// SAFETY: as above; the calls made on it are thread safe.
unsafe impl Sync for Job {}

impl Job {
    fn new() -> windows::core::Result<Self> {
        // SAFETY: an unnamed job, whose handle is owned by the value; the
        // limit structure is passed with its size.
        unsafe {
            let job = Job(CreateJobObjectW(None, PCWSTR::null())?);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            )?;
            Ok(job)
        }
    }

    fn adopt(&self, child: &Child) {
        // SAFETY: both handles are open.
        let result =
            unsafe { AssignProcessToJobObject(self.0, HANDLE(child.as_raw_handle().cast())) };
        if let Err(err) = result {
            log::warn!("script outside the job: {err}");
        }
    }

    fn end_all(&self) {
        // SAFETY: our own job. Fails when it is empty on some builds, which is
        // fine.
        let _ = unsafe { TerminateJobObject(self.0, 1) };
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: closes the handle this value owns.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[derive(Clone)]
pub struct Commands(Vec<(String, Sender<Signal>)>);

impl Commands {
    /// Says which scripts are on screen.
    pub fn visible(&self, ids: &HashSet<String>) {
        for (id, signals) in &self.0 {
            // The receiver only goes away on shutdown.
            let _ = signals.send(Signal::Wanted(ids.contains(id)));
        }
    }
}

pub struct ScriptsProvider {
    scripts: Vec<(Script, Option<Receiver<Signal>>)>,
    commands: Commands,
    job: Option<Arc<Job>>,
}

impl ScriptsProvider {
    pub fn new(scripts: &[Script]) -> (Self, Commands) {
        let mut commands = Commands(Vec::new());
        // One without a command is only fed by the hook endpoint.
        let scripts = scripts
            .iter()
            .filter(|script| script.command.is_some())
            .map(|script| {
                let (tx, rx) = mpsc::channel();
                commands.0.push((script.id.clone(), tx));
                (script.clone(), Some(rx))
            })
            .collect();
        let provider = ScriptsProvider {
            scripts,
            commands: commands.clone(),
            job: None,
        };
        (provider, commands)
    }
}

impl Provider for ScriptsProvider {
    fn id(&self) -> &'static str {
        "scripts"
    }

    fn start(&mut self, tx: Sender<Msg>, _: &ProviderConfig) -> Result<()> {
        let job = Arc::new(Job::new()?);
        // Relative paths in a command are relative to the config file.
        let folder = file::path().and_then(|path| path.parent().map(PathBuf::from));
        for (script, receiver) in &mut self.scripts {
            let receiver = receiver.take().ok_or("already started")?;
            let runner = Runner {
                script: script.clone(),
                tx: tx.clone(),
                job: job.clone(),
                folder: folder.clone(),
            };
            thread::Builder::new()
                .name(format!("script {}", script.id))
                .spawn(move || match runner.script.mode {
                    ScriptMode::Interval => runner.every(&receiver),
                    ScriptMode::Stream => runner.stream(&receiver),
                })?;
        }
        self.job = Some(job);
        Ok(())
    }

    /// Visibility comes per script, through [`Commands`]; while paused nothing
    /// is on screen.
    fn set_demand(&mut self, demand: Demand) {
        if demand == Demand::None {
            self.commands.visible(&HashSet::new());
        }
    }

    fn stop(&mut self) {
        for (_, signals) in &self.commands.0 {
            let _ = signals.send(Signal::Stop);
        }
        if let Some(job) = self.job.take() {
            job.end_all();
        }
    }
}

struct Runner {
    script: Script,
    tx: Sender<Msg>,
    job: Arc<Job>,
    folder: Option<PathBuf>,
}

impl Runner {
    fn spawn(&self) -> std::io::Result<Child> {
        let line = self.script.command.as_deref().unwrap_or_default();
        let (program, rest) =
            split_command(line).ok_or_else(|| std::io::Error::other("the command is empty"))?;
        let mut command = Command::new(program);
        if !rest.is_empty() {
            command.raw_arg(rest);
        }
        if let Some(folder) = &self.folder {
            command.current_dir(folder);
        }
        let child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()?;
        self.job.adopt(&child);
        Ok(child)
    }

    /// Sends what `text` says. `false` once nobody listens.
    fn send(&self, text: &str) -> bool {
        match parse(text) {
            Ok(output) => self
                .tx
                .send(Msg::Script(Some(self.script.id.clone()), output))
                .is_ok(),
            Err(err) => {
                log::warn!("script {}: {err}", self.script.id);
                true
            }
        }
    }

    /// One run. `false` once nobody listens.
    fn run_once(&self) -> bool {
        let mut child = match self.spawn() {
            Ok(child) => child,
            Err(err) => {
                log::warn!("script {}: {err}", self.script.id);
                return true;
            }
        };
        let Some(stdout) = child.stdout.take() else {
            return true;
        };
        let (done, read) = mpsc::channel();
        // Read aside, so that a program that hangs can be ended.
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = stdout.take(OUTPUT_LIMIT).read_to_end(&mut bytes);
            let _ = done.send(bytes);
        });
        let output = read.recv_timeout(RUN_LIMIT);
        // It may have exited already.
        let _ = child.kill();
        let _ = child.wait();
        match output {
            Ok(bytes) => self.send(&String::from_utf8_lossy(&bytes)),
            Err(_) => {
                log::warn!("script {}: ended after {RUN_LIMIT:?}", self.script.id);
                true
            }
        }
    }

    /// Runs every interval while wanted.
    fn every(&self, signals: &Receiver<Signal>) {
        let interval = Duration::from_millis(self.script.interval.as_millis().max(1000));
        let mut wanted = false;
        let mut ran: Option<Instant> = None;
        loop {
            let signal = if wanted {
                // Coming back on screen does not run it before its time.
                let wait = ran.map_or(Duration::ZERO, |at| interval.saturating_sub(at.elapsed()));
                match signals.recv_timeout(wait) {
                    Ok(signal) => signal,
                    Err(RecvTimeoutError::Timeout) => {
                        ran = Some(Instant::now());
                        if !self.run_once() {
                            return;
                        }
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            } else {
                match signals.recv() {
                    Ok(signal) => signal,
                    Err(_) => return,
                }
            };
            match signal {
                Signal::Wanted(now) => wanted = now,
                Signal::Stop => return,
            }
        }
    }

    /// Keeps the program running and reads its lines.
    fn stream(&self, signals: &Receiver<Signal>) {
        let mut wait = RESTART.0;
        loop {
            let started = Instant::now();
            match self.spawn() {
                Ok(mut child) => {
                    if let Some(stdout) = child.stdout.take()
                        && !self.lines(BufReader::new(stdout))
                    {
                        return;
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                }
                Err(err) => log::warn!("script {}: {err}", self.script.id),
            }
            // One that ran for a while starts over quickly.
            if started.elapsed() > RESTART.1 {
                wait = RESTART.0;
            }
            let until = Instant::now() + wait;
            loop {
                let left = until.saturating_duration_since(Instant::now());
                match signals.recv_timeout(left) {
                    Ok(Signal::Wanted(_)) => {}
                    Err(RecvTimeoutError::Timeout) => break,
                    Ok(Signal::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            wait = (wait * 2).min(RESTART.1);
        }
    }

    /// Until the stream ends. `false` once nobody listens.
    fn lines(&self, mut stdout: impl BufRead) -> bool {
        let mut line = Vec::new();
        loop {
            line.clear();
            match (&mut stdout)
                .take(OUTPUT_LIMIT)
                .read_until(b'\n', &mut line)
            {
                Ok(0) | Err(_) => return true,
                Ok(_) => {}
            }
            let text = String::from_utf8_lossy(&line);
            if !text.trim().is_empty() && !self.send(&text) {
                return false;
            }
        }
    }
}
