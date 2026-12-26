//! The shelf's files on disk: its saved list, the copies it keeps of virtual
//! files, dragging out of it and the thumbnails.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::thread;

use nutch_core::msg::Msg;
use nutch_core::shelf::{Item, Shelf, safe_name};
use nutch_providers::shell_icon;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::Marshal::CoMarshalInterThreadInterfaceInStream;
use windows::Win32::System::Com::StructuredStorage::CoGetInterfaceAndReleaseStream;
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    IDataObject, IStream,
};
use windows::Win32::System::Ole::{DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, SHCreateShellItemArrayFromIDLists, SHDoDragDrop, SHParseDisplayName,
};
use windows::core::{HSTRING, Interface};

use crate::drop_target::{Contents, Virtual};

fn base() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("nutch"))
}

/// Where the shelf's own copies live, one folder each.
fn copies() -> Option<PathBuf> {
    base().map(|base| base.join("shelf"))
}

fn list_file() -> Option<PathBuf> {
    base().map(|base| base.join("shelf.json"))
}

pub fn exists(path: &str) -> bool {
    // A drive that is away is not a file that was deleted.
    !matches!(Path::new(path).try_exists(), Ok(false))
}

/// The saved shelf, without what has gone since.
pub fn load() -> Shelf {
    let mut shelf: Shelf = list_file()
        .and_then(|file| std::fs::read_to_string(file).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    delete(&shelf.prune(exists));
    shelf
}

pub fn save(shelf: &Shelf) {
    let Some(path) = list_file() else { return };
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| serde_json::to_string(shelf).map_err(std::io::Error::other))
        .and_then(|text| nutch_core::config::file::write_atomic(&path, &text));
    if let Err(err) = written {
        log::warn!("shelf: cannot save the list: {err}");
    }
}

/// Deletes the copies among `items`, which have left the shelf. Only ever a
/// file the shelf wrote, in its own folder.
pub fn delete(items: &[Item]) {
    let Some(root) = copies() else { return };
    for item in items.iter().filter(|item| item.owned) {
        let path = Path::new(&item.path);
        let folder = path.parent().filter(|f| f.parent() == Some(root.as_path()));
        let Some(folder) = folder else { continue };
        if let Err(err) = std::fs::remove_file(path)
            && err.kind() != std::io::ErrorKind::NotFound
        {
            log::warn!("shelf: cannot delete a copy: {err}");
        }
        // Only when empty.
        let _ = std::fs::remove_dir(folder);
    }
}

/// The bytes the copies on the shelf take.
fn saved_bytes(shelf: &Shelf) -> u64 {
    shelf
        .items()
        .iter()
        .filter(|item| item.owned)
        .filter_map(|item| std::fs::metadata(&item.path).ok())
        .map(|found| found.len())
        .sum()
}

/// Writes no more than `room` bytes.
struct Limited<'a> {
    file: std::fs::File,
    room: &'a mut u64,
}

impl Limited<'_> {
    fn put(&mut self, bytes: &[u8]) -> Result<(), Failure> {
        *self.room = self
            .room
            .checked_sub(bytes.len() as u64)
            .ok_or(Failure::Full)?;
        self.file.write_all(bytes).map_err(|_| Failure::Failed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The copies would take more than `max_saved_mb`.
    Full,
    Failed,
}

/// A stream marshaled for the writing thread.
enum Source {
    Bytes(Vec<u8>),
    Stream(usize),
}

fn write(source: Source, to: &Path, room: &mut u64) -> Result<(), Failure> {
    let file = std::fs::File::create_new(to).map_err(|_| Failure::Failed)?;
    let mut out = Limited { file, room };
    match source {
        Source::Bytes(bytes) => out.put(&bytes),
        Source::Stream(raw) => {
            // SAFETY: the pointer came from marshaling a stream for this
            // thread, and is unmarshaled, which releases it, once.
            let stream: IStream = unsafe {
                let marshaled = IStream::from_raw(raw as *mut _);
                let stream = CoGetInterfaceAndReleaseStream(&marshaled);
                // The call released it.
                std::mem::forget(marshaled);
                stream.map_err(|_| Failure::Failed)?
            };
            let mut buffer = vec![0u8; 64 * 1024];
            loop {
                let mut read = 0u32;
                // SAFETY: a buffer with its length and a valid count.
                let result = unsafe {
                    stream.Read(
                        buffer.as_mut_ptr().cast(),
                        buffer.len() as u32,
                        Some(&mut read),
                    )
                };
                if result.is_err() {
                    return Err(Failure::Failed);
                }
                if read == 0 {
                    return Ok(());
                }
                out.put(&buffer[..read as usize])?;
            }
        }
    }
}

/// Copies virtual files on a thread of its own, and says through `tx` what was
/// written, or why nothing was.
pub fn save_virtual(files: Vec<Virtual>, shelf: &Shelf, max_mb: u64, tx: Sender<Msg>) {
    let used = saved_bytes(shelf);
    let mut room = max_mb.saturating_mul(1024 * 1024).saturating_sub(used);
    let announced: u64 = files.iter().filter_map(|file| file.size).sum();
    let refuse = |why: Failure| {
        // Fails only on shutdown.
        let _ = tx.send(Msg::ShelfSaved(Err(why == Failure::Full)));
    };
    if announced > room {
        return refuse(Failure::Full);
    }
    let mut sources = Vec::with_capacity(files.len());
    for file in files {
        let source = match file.contents {
            Contents::Bytes(bytes) => Source::Bytes(bytes),
            // SAFETY: a live stream; the marshaled one is released by the
            // thread that unmarshals it.
            Contents::Stream(stream) => unsafe {
                match CoMarshalInterThreadInterfaceInStream(&IStream::IID, &stream) {
                    Ok(marshaled) => Source::Stream(marshaled.into_raw() as usize),
                    Err(err) => {
                        log::warn!("shelf: {err}");
                        return refuse(Failure::Failed);
                    }
                }
            },
        };
        sources.push((safe_name(&file.name), source));
    }
    let Some(root) = copies() else {
        return refuse(Failure::Failed);
    };
    let done = tx.clone();
    let spawned = thread::Builder::new()
        .name("shelf copy".into())
        .spawn(move || {
            // SAFETY: once on this thread, undone before it ends.
            let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_millis());
            let mut written: Vec<Item> = Vec::new();
            let mut result = Ok(());
            for (index, (name, source)) in sources.into_iter().enumerate() {
                let folder = root.join(format!("{stamp}-{index}"));
                let path = folder.join(name);
                result = std::fs::create_dir_all(&folder)
                    .map_err(|_| Failure::Failed)
                    .and_then(|()| write(source, &path, &mut room));
                // Noted before looking at the result, so that a part is
                // cleaned up too.
                written.push(Item {
                    id: 0,
                    path: path.to_string_lossy().into_owned(),
                    owned: true,
                });
                if result.is_err() {
                    break;
                }
            }
            let message = match result {
                Ok(()) => Ok(written.into_iter().map(|item| item.path).collect()),
                Err(why) => {
                    log::warn!("shelf: a copy failed: {why:?}");
                    delete(&written);
                    Err(why == Failure::Full)
                }
            };
            let _ = done.send(Msg::ShelfSaved(message));
            if initialized {
                // SAFETY: balances the call above.
                unsafe { CoUninitialize() };
            }
        });
    if let Err(err) = spawned {
        log::warn!("shelf: {err}");
        refuse(Failure::Failed);
    }
}

/// Drags `paths` out of `window`, which holds the pressed button. Returns what
/// the target did, which is nothing for a drag that was given up; `copy_only`
/// lets it take a copy only. Runs a message loop of its own, so the application
/// must not be borrowed.
pub fn drag_out(
    window: HWND,
    paths: &[String],
    copy_only: bool,
) -> windows::core::Result<DROPEFFECT> {
    let mut lists: Vec<*mut ITEMIDLIST> = Vec::with_capacity(paths.len());
    let result = (|| {
        for path in paths {
            let mut list = std::ptr::null_mut();
            // SAFETY: a valid name and out pointer; every list is freed below.
            unsafe { SHParseDisplayName(&HSTRING::from(path), None, &mut list, 0, None)? };
            lists.push(list);
        }
        let borrowed: Vec<*const ITEMIDLIST> = lists.iter().map(|list| list.cast_const()).collect();
        // SAFETY: the lists live until after the drag.
        unsafe {
            let items = SHCreateShellItemArrayFromIDLists(&borrowed)?;
            let data: IDataObject = items.BindToHandler(None, &BHID_DataObject)?;
            let allowed = if copy_only {
                DROPEFFECT_COPY
            } else {
                DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK
            };
            SHDoDragDrop(Some(window), &data, None, allowed)
        }
    })();
    for list in lists {
        // SAFETY: allocated by the shell, freed once.
        unsafe { CoTaskMemFree(Some(list.cast())) };
    }
    result
}

/// Decodes the thumbnails of `items` on a thread of its own.
pub fn thumbnails(items: Vec<Item>, side: u32, tx: Sender<Msg>) {
    let spawned = thread::Builder::new()
        .name("thumbnails".into())
        .spawn(move || {
            // Thumbnail handlers want a single-threaded apartment.
            // SAFETY: once on this thread, undone before it ends.
            let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
            for item in items {
                match shell_icon::of_path(&item.path, side, false) {
                    Ok(pixels) => {
                        let thumb = Msg::ShelfThumbnail(item.id, std::sync::Arc::new(pixels));
                        if tx.send(thumb).is_err() {
                            break;
                        }
                    }
                    Err(err) => log::debug!("shelf: no thumbnail: {err}"),
                }
            }
            if initialized {
                // SAFETY: balances the call above.
                unsafe { CoUninitialize() };
            }
        });
    if let Err(err) = spawned {
        log::warn!("shelf: {err}");
    }
}
