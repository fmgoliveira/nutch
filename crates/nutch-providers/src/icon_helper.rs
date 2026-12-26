//! App icons through a helper process. The shell loads much of Explorer to
//! draw one icon and keeps about 3 MB of it, so Nutch starts itself again as a
//! helper that asks the shell, passes the pixels on and ends. A screenshot's
//! thumbnail is made the same way, so that the island never decodes it.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use nutch_core::provider::Result;
use nutch_core::store::Pixels;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

use crate::job::Job;
use crate::shell_icon;

/// The argument that makes Nutch the helper.
pub const HELPER_ARG: &str = "--icon-helper";

/// No icon asked for is larger, to a side.
const LARGEST: u32 = 256;

/// The helper: answers one picture per line read, until there are no more. A
/// line is `app`, `path` or `thumbnail`, the side and the name, with tabs
/// between them.
pub fn run_helper() {
    // SAFETY: once on this thread, held until the process ends.
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
        return;
    }
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines().map_while(|line| line.ok()) {
        let mut parts = line.splitn(3, '\t');
        let (kind, side, name) = (parts.next(), parts.next(), parts.next());
        let side = side.and_then(|side| side.parse().ok()).unwrap_or(1);
        let icon = match (kind, name) {
            (Some("app"), Some(id)) => shell_icon::of_app(id, side).ok(),
            (Some("path"), Some(path)) => shell_icon::of_path(path, side, true).ok(),
            (Some("thumbnail"), Some(path)) => shell_icon::of_path(path, side, false).ok(),
            _ => None,
        };
        if answer(&mut out, icon.as_ref()).is_err() {
            return;
        }
    }
}

/// Width and height, both zero for no icon, and the pixels.
fn answer(out: &mut impl Write, icon: Option<&Pixels>) -> std::io::Result<()> {
    let (width, height) = icon.map_or((0, 0), |icon| (icon.width, icon.height));
    out.write_all(&width.to_le_bytes())?;
    out.write_all(&height.to_le_bytes())?;
    if let Some(icon) = icon {
        out.write_all(&icon.data)?;
    }
    out.flush()
}

fn read_answer(from: &mut impl Read) -> Result<Pixels> {
    let mut number = || -> std::io::Result<u32> {
        let mut bytes = [0; 4];
        from.read_exact(&mut bytes)?;
        Ok(u32::from_le_bytes(bytes))
    };
    let (width, height) = (number()?, number()?);
    if width == 0 || height == 0 {
        return Err("the shell has no icon".into());
    }
    if width > LARGEST || height > LARGEST {
        return Err("the helper's answer is not an icon".into());
    }
    let mut data = vec![0; width as usize * height as usize * 4];
    from.read_exact(&mut data)?;
    Ok(Pixels {
        width,
        height,
        data,
    })
}

struct Helper {
    child: Child,
    ask: ChildStdin,
    answers: BufReader<ChildStdout>,
    /// Ends the helper even if the island does not get to.
    _job: Job,
}

impl Helper {
    fn start() -> Result<Self> {
        let job = Job::new()?;
        let mut child = Command::new(std::env::current_exe()?)
            .arg(HELPER_ARG)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()?;
        job.adopt(&child);
        let ask = child.stdin.take().ok_or("no input")?;
        let answers = BufReader::new(child.stdout.take().ok_or("no output")?);
        Ok(Helper {
            child,
            ask,
            answers,
            _job: job,
        })
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        // It may have exited already.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Asks for icons. The helper starts with the first one, and ends when this is
/// dropped, so it is kept only for one round of questions.
#[derive(Default)]
pub struct Shell(Option<Helper>);

impl Shell {
    /// As [`shell_icon::of_app`].
    pub fn of_app(&mut self, id: &str, side: u32) -> Result<Pixels> {
        if id.is_empty() {
            return Err("no app id".into());
        }
        self.ask("app", id, side)
    }

    /// As [`shell_icon::of_path`], always the icon.
    pub fn of_path(&mut self, path: &str, side: u32) -> Result<Pixels> {
        self.ask("path", path, side)
    }

    /// The picture in a file, fitted into `side` pixels, or its icon where it
    /// has none.
    pub fn thumbnail(&mut self, path: &str, side: u32) -> Result<Pixels> {
        self.ask("thumbnail", path, side)
    }

    fn ask(&mut self, kind: &str, name: &str, side: u32) -> Result<Pixels> {
        if name.contains(['\r', '\n']) {
            return Err("not a name".into());
        }
        let helper = match &mut self.0 {
            Some(helper) => helper,
            none => none.insert(Helper::start()?),
        };
        let asked = writeln!(helper.ask, "{kind}\t{side}\t{name}")
            .and_then(|()| helper.ask.flush())
            .map_err(Into::into)
            .and_then(|()| read_answer(&mut helper.answers));
        // One that ended is started again for the next icon.
        if !matches!(helper.child.try_wait(), Ok(None)) {
            self.0 = None;
        }
        asked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thumbnail_keeps_its_shape_on_the_way() {
        let wide = Pixels {
            width: LARGEST,
            height: 2,
            data: (0..=255).cycle().take(LARGEST as usize * 8).collect(),
        };
        let mut wire = Vec::new();
        answer(&mut wire, Some(&wide)).unwrap();
        assert_eq!(read_answer(&mut wire.as_slice()).unwrap(), wide);
    }

    #[test]
    fn an_answer_reads_as_it_was_written() {
        let icon = Pixels {
            width: 2,
            height: 1,
            data: vec![1, 2, 3, 4, 5, 6, 7, 8],
        };
        let mut wire = Vec::new();
        answer(&mut wire, Some(&icon)).unwrap();
        answer(&mut wire, None).unwrap();
        let mut from = wire.as_slice();
        assert_eq!(read_answer(&mut from).unwrap(), icon);
        assert!(read_answer(&mut from).is_err());
        // The helper ended.
        assert!(read_answer(&mut from).is_err());
        let huge = [u32::MAX.to_le_bytes(), 1u32.to_le_bytes()].concat();
        assert!(read_answer(&mut huge.as_slice()).is_err());
    }
}
