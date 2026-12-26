//! Which file in the screenshot folder is news, and when to stop waiting for
//! it to be written (D53).

use std::path::{Path, PathBuf};
use std::time::Duration;

/// The waits before each look at a new file, about a second together.
const WAITS_MS: [u64; 4] = [100, 150, 300, 450];

fn is_picture(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["png", "jpg", "jpeg"]
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// The newest screenshot that still has to be shown.
#[derive(Default)]
pub struct Pending {
    path: Option<PathBuf>,
    looks: usize,
    /// The old name of the rename under way.
    old_name: Option<PathBuf>,
}

impl Pending {
    /// A file came into the folder. A picture takes the place of any before it.
    pub fn arrived(&mut self, path: PathBuf) {
        if is_picture(&path) {
            self.path = Some(path);
            self.looks = 0;
        }
    }

    /// A file in the folder is about to be renamed from `old`.
    pub fn renaming(&mut self, old: PathBuf) {
        self.old_name = Some(old);
    }

    /// The other half of a rename. A picture that only got another name is not
    /// news, unless it was still waited for. A file that becomes a picture is.
    pub fn renamed(&mut self, new: PathBuf) {
        let old = self.old_name.take();
        let waited_for = old.is_some() && old == self.path;
        if waited_for || !old.is_some_and(|old| is_picture(&old)) {
            self.arrived(new);
        }
    }

    /// The file to look at and how long to wait first; `None` with nothing to do.
    pub fn next(&self) -> Option<(&Path, Duration)> {
        let path = self.path.as_deref()?;
        let wait = WAITS_MS.get(self.looks)?;
        Some((path, Duration::from_millis(*wait)))
    }

    /// The file was looked at. Returns it if it could be read; one that never
    /// can is given up after the last wait.
    pub fn looked(&mut self, readable: bool) -> Option<PathBuf> {
        self.looks += 1;
        if readable {
            return self.path.take();
        }
        if self.looks >= WAITS_MS.len() {
            self.path = None;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waiting(pending: &Pending) -> Option<&str> {
        pending.next().and_then(|(path, _)| path.to_str())
    }

    #[test]
    fn only_pictures_are_news() {
        let mut pending = Pending::default();
        for name in ["a.txt", "a.png.tmp", "png", "a.gif"] {
            pending.arrived(name.into());
            assert_eq!(waiting(&pending), None, "{name}");
        }
        for name in ["a.png", "b.JPG", "c.Jpeg"] {
            pending.arrived(name.into());
            assert_eq!(waiting(&pending), Some(name));
        }
    }

    #[test]
    fn the_newest_wins_and_starts_its_waits_again() {
        let mut pending = Pending::default();
        pending.arrived("a.png".into());
        assert_eq!(pending.looked(false), None);
        pending.arrived("b.png".into());
        pending.arrived("notes.txt".into());
        assert_eq!(pending.next().unwrap().1, Duration::from_millis(100));
        assert_eq!(pending.looked(true), Some("b.png".into()));
        assert_eq!(waiting(&pending), None);
    }

    #[test]
    fn a_file_that_stays_shut_is_given_up_after_a_second() {
        let mut pending = Pending::default();
        pending.arrived("a.png".into());
        let mut waited = Duration::ZERO;
        while let Some((_, wait)) = pending.next() {
            waited += wait;
            assert_eq!(pending.looked(false), None);
        }
        assert_eq!(waited, Duration::from_secs(1));
    }

    #[test]
    fn a_rename_is_news_only_into_a_picture() {
        let mut pending = Pending::default();
        pending.renaming("old.png".into());
        pending.renamed("new.png".into());
        assert_eq!(waiting(&pending), None);
        pending.renaming("shot.tmp".into());
        pending.renamed("shot.png".into());
        assert_eq!(waiting(&pending), Some("shot.png"));
        // Renamed while it was waited for: the new name is the one to show.
        pending.renaming("shot.png".into());
        pending.renamed("named.png".into());
        assert_eq!(waiting(&pending), Some("named.png"));
        // No old name: it came from elsewhere.
        pending.renamed("moved.png".into());
        assert_eq!(waiting(&pending), Some("moved.png"));
    }
}
