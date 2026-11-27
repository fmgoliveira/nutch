//! The file shelf (D26): what is parked on it. Pure.

use serde::{Deserialize, Serialize};

use crate::config::RemoveOnDragOut;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub id: u64,
    pub path: String,
    /// The shelf's own copy of a virtual file, deleted when it leaves.
    #[serde(default)]
    pub owned: bool,
}

impl Item {
    pub fn name(&self) -> &str {
        self.path
            .rsplit(['\\', '/'])
            .find(|part| !part.is_empty())
            .unwrap_or(&self.path)
    }
}

/// The oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shelf {
    items: Vec<Item>,
    #[serde(default)]
    next: u64,
}

impl Shelf {
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn get(&self, id: u64) -> Option<&Item> {
        self.items.iter().find(|item| item.id == id)
    }

    /// Parks `files`, as (path, owned). One already there moves to the end.
    /// Past `most` the oldest leave; those are returned, to clean up.
    pub fn add(&mut self, files: Vec<(String, bool)>, most: usize) -> Vec<Item> {
        for (path, owned) in files {
            let same = |item: &Item| item.path.to_lowercase() == path.to_lowercase();
            if let Some(at) = self.items.iter().position(same) {
                let item = self.items.remove(at);
                self.items.push(item);
                continue;
            }
            self.next += 1;
            self.items.push(Item {
                id: self.next,
                path,
                owned,
            });
        }
        let over = self.items.len().saturating_sub(most);
        self.items.drain(..over).collect()
    }

    pub fn remove(&mut self, id: u64) -> Option<Item> {
        let at = self.items.iter().position(|item| item.id == id)?;
        Some(self.items.remove(at))
    }

    pub fn clear(&mut self) -> Vec<Item> {
        std::mem::take(&mut self.items)
    }

    /// Drops those `exists` says are gone, and returns them.
    pub fn prune(&mut self, exists: impl Fn(&str) -> bool) -> Vec<Item> {
        let (kept, gone) = std::mem::take(&mut self.items)
            .into_iter()
            .partition(|item| exists(&item.path));
        self.items = kept;
        gone
    }

    /// What leaves after `ids` were dragged out. `moved` is whether the target
    /// moved them; `exists` catches a move Windows did not report.
    pub fn dragged_out(
        &mut self,
        ids: &[u64],
        rule: RemoveOnDragOut,
        moved: bool,
        exists: impl Fn(&str) -> bool,
    ) -> Vec<Item> {
        let leaves = |item: &Item| {
            ids.contains(&item.id)
                && match rule {
                    RemoveOnDragOut::Always => true,
                    RemoveOnDragOut::Never => false,
                    RemoveOnDragOut::Moved => moved || !exists(&item.path),
                }
        };
        let (gone, kept) = std::mem::take(&mut self.items)
            .into_iter()
            .partition(leaves);
        self.items = kept;
        gone
    }
}

/// A file name that stays in its folder: no path, nothing Windows refuses.
pub fn safe_name(name: &str) -> String {
    let last = name.rsplit(['\\', '/']).next().unwrap_or_default();
    let clean: String = last
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .take(150)
        .collect();
    let clean = clean.trim().trim_end_matches(['.', ' ']);
    // Devices answer to these whatever the extension.
    let stem = clean.split('.').next().unwrap_or_default().trim_end();
    let device = ["CON", "PRN", "AUX", "NUL"]
        .iter()
        .any(|name| stem.eq_ignore_ascii_case(name))
        || (stem.len() == 4
            && ["COM", "LPT"]
                .iter()
                .any(|p| stem.to_ascii_uppercase().starts_with(p))
            && stem.ends_with(|c: char| c.is_ascii_digit()));
    match clean {
        "" => "file".to_owned(),
        _ if device => format!("_{clean}"),
        _ => clean.to_owned(),
    }
}

/// `1 file`, `3 files`.
pub fn count(files: usize) -> String {
    match files {
        1 => "1 file".to_owned(),
        n => format!("{n} files"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(paths: &[&str]) -> Vec<(String, bool)> {
        paths.iter().map(|p| ((*p).to_owned(), false)).collect()
    }

    fn paths(shelf: &Shelf) -> Vec<&str> {
        shelf
            .items()
            .iter()
            .map(|item| item.path.as_str())
            .collect()
    }

    #[test]
    fn adds_without_doubling_and_drops_the_oldest_past_the_limit() {
        let mut shelf = Shelf::default();
        assert!(shelf.add(files(&[r"C:\a", r"C:\b"]), 3).is_empty());
        shelf.add(files(&[r"c:\A"]), 3);
        assert_eq!(paths(&shelf), [r"C:\b", r"C:\a"]);
        let left = shelf.add(files(&[r"C:\c", r"C:\d"]), 3);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].path, r"C:\b");
        assert_eq!(paths(&shelf), [r"C:\a", r"C:\c", r"C:\d"]);
    }

    #[test]
    fn removes_clears_and_prunes() {
        let mut shelf = Shelf::default();
        shelf.add(files(&["a", "b", "c"]), 10);
        let first = shelf.items()[0].id;
        assert_eq!(shelf.remove(first).unwrap().path, "a");
        assert_eq!(shelf.remove(first), None);
        assert_eq!(shelf.prune(|path| path == "c").len(), 1);
        assert_eq!(paths(&shelf), ["c"]);
        assert_eq!(shelf.clear().len(), 1);
        assert!(shelf.is_empty());
    }

    #[test]
    fn dragging_out_follows_the_rule() {
        for (rule, moved, there, left) in [
            (RemoveOnDragOut::Moved, false, true, 2),
            (RemoveOnDragOut::Moved, true, true, 1),
            (RemoveOnDragOut::Moved, false, false, 1),
            (RemoveOnDragOut::Always, false, true, 1),
            (RemoveOnDragOut::Never, true, false, 2),
        ] {
            let mut shelf = Shelf::default();
            shelf.add(files(&["a", "b"]), 10);
            let ids = [shelf.items()[0].id];
            shelf.dragged_out(&ids, rule, moved, |_| there);
            assert_eq!(shelf.len(), left, "{rule:?} {moved} {there}");
        }
    }

    #[test]
    fn a_saved_name_cannot_leave_its_folder() {
        assert_eq!(safe_name(r"..\..\x.png"), "x.png");
        assert_eq!(safe_name("a<b>:c?.txt"), "a_b__c_.txt");
        assert_eq!(safe_name(".."), "file");
        assert_eq!(safe_name("nul.txt"), "_nul.txt");
        assert_eq!(safe_name("COM1"), "_COM1");
        assert_eq!(safe_name("report. "), "report");
        assert_eq!(
            Item {
                id: 1,
                path: r"C:\x\y.pdf".into(),
                owned: false
            }
            .name(),
            "y.pdf"
        );
        assert_eq!([count(1), count(2)], ["1 file", "2 files"]);
    }
}
