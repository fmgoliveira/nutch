//! Files dropped on an island (D26): the OLE drop target of each hit window.
//! The callbacks arrive on the UI thread through the message loop.

use std::cell::Cell;

use windows::Win32::Foundation::{HGLOBAL, HWND, POINTL};
use windows::Win32::System::Com::{
    DVASPECT_CONTENT, FORMATETC, IDataObject, IStream, STGMEDIUM, TYMED_HGLOBAL, TYMED_ISTREAM,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE, IDropTarget,
    IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::{
    CFSTR_FILECONTENTS, CFSTR_FILEDESCRIPTORW, DragQueryFileW, FD_ATTRIBUTES, FD_FILESIZE,
    FILEDESCRIPTORW, HDROP,
};
use windows::core::{PCWSTR, Ref, Result, implement};

use crate::app;

/// `FILE_ATTRIBUTE_DIRECTORY`.
const DIRECTORY: u32 = 0x10;
/// More virtual files than one drop brings.
const MOST: usize = 256;

/// One virtual file: its name, and where its bytes are.
pub struct Virtual {
    pub name: String,
    /// As the source says, if it does.
    pub size: Option<u64>,
    pub contents: Contents,
}

pub enum Contents {
    Bytes(Vec<u8>),
    Stream(IStream),
}

/// Where a drag is on the screen, and the keys held with it.
#[derive(Clone, Copy)]
pub struct Drag {
    pub x: i32,
    pub y: i32,
    pub ctrl: bool,
    pub shift: bool,
}

impl Drag {
    fn new(point: &POINTL, keys: MODIFIERKEYS_FLAGS) -> Self {
        Self {
            x: point.x,
            y: point.y,
            ctrl: keys.contains(MK_CONTROL),
            shift: keys.contains(MK_SHIFT),
        }
    }
}

/// What was dropped.
pub enum Dropped {
    /// Real files, to be referred to.
    Paths(Vec<String>),
    /// Files that exist only in the source, to be copied.
    Virtual(Vec<Virtual>),
}

fn format(id: u16, index: i32, medium: i32) -> FORMATETC {
    FORMATETC {
        cfFormat: id,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: index,
        tymed: medium as u32,
    }
}

fn registered(name: PCWSTR) -> u16 {
    // SAFETY: a static string.
    unsafe { RegisterClipboardFormatW(name) as u16 }
}

/// Runs `f` on one format of the data, releasing it afterwards.
fn with<R>(
    data: &IDataObject,
    wanted: FORMATETC,
    f: impl FnOnce(&STGMEDIUM) -> Option<R>,
) -> Option<R> {
    // SAFETY: a valid format; the medium is released once, after use.
    unsafe {
        let mut medium = data.GetData(&wanted).ok()?;
        let result = f(&medium);
        ReleaseStgMedium(&mut medium);
        result
    }
}

/// The bytes of a global memory block.
fn bytes(memory: HGLOBAL) -> Option<Vec<u8>> {
    // SAFETY: read while locked, within the size the block has.
    unsafe {
        let size = GlobalSize(memory);
        let start = GlobalLock(memory).cast::<u8>();
        if start.is_null() {
            return None;
        }
        let copy = std::slice::from_raw_parts(start, size).to_vec();
        let _ = GlobalUnlock(memory);
        Some(copy)
    }
}

/// The paths of a `CF_HDROP`.
fn paths(data: &IDataObject) -> Vec<String> {
    let wanted = format(CF_HDROP.0, -1, TYMED_HGLOBAL.0);
    with(data, wanted, |medium| {
        // SAFETY: the medium holds an HDROP, which is a global block; each
        // name is read into a buffer of the length asked for.
        unsafe {
            let drop = HDROP(medium.u.hGlobal.0);
            let count = DragQueryFileW(drop, u32::MAX, None);
            Some(
                (0..count)
                    .map(|index| {
                        let length = DragQueryFileW(drop, index, None) as usize;
                        let mut name = vec![0u16; length + 1];
                        DragQueryFileW(drop, index, Some(&mut name));
                        String::from_utf16_lossy(&name[..length])
                    })
                    .filter(|path| !path.is_empty())
                    .collect(),
            )
        }
    })
    .unwrap_or_default()
}

/// The virtual files described, folders left out: (index, name, size).
fn descriptors(data: &IDataObject) -> Vec<(i32, String, Option<u64>)> {
    let id = registered(CFSTR_FILEDESCRIPTORW);
    let block = with(data, format(id, -1, TYMED_HGLOBAL.0), |medium| {
        // SAFETY: asked for as global memory.
        bytes(unsafe { medium.u.hGlobal })
    });
    let Some(block) = block else {
        return Vec::new();
    };
    let Some(count) = block.get(..4) else {
        return Vec::new();
    };
    let count = u32::from_ne_bytes([count[0], count[1], count[2], count[3]]) as usize;
    let each = size_of::<FILEDESCRIPTORW>();
    (0..count.min(MOST))
        .filter_map(|index| {
            let entry = block.get(4 + index * each..4 + (index + 1) * each)?;
            // SAFETY: the slice is as long as the structure, which is plain
            // data and read without assuming an alignment.
            let entry: FILEDESCRIPTORW = unsafe { std::ptr::read_unaligned(entry.as_ptr().cast()) };
            let (flags, attributes) = (entry.dwFlags, entry.dwFileAttributes);
            if flags & FD_ATTRIBUTES.0 as u32 != 0 && attributes & DIRECTORY != 0 {
                return None;
            }
            let name = entry.cFileName;
            let length = name.iter().position(|&c| c == 0).unwrap_or(name.len());
            let (high, low) = (entry.nFileSizeHigh, entry.nFileSizeLow);
            let size =
                (flags & FD_FILESIZE.0 as u32 != 0).then(|| u64::from(high) << 32 | u64::from(low));
            let name = String::from_utf16_lossy(&name[..length]);
            Some((index as i32, name, size))
        })
        .collect()
}

/// How many files a drag brings; 0 for anything else.
fn count(data: &IDataObject) -> usize {
    match paths(data).len() {
        0 => {
            let contents = registered(CFSTR_FILECONTENTS);
            let medium = TYMED_ISTREAM.0 | TYMED_HGLOBAL.0;
            // SAFETY: a valid format.
            let offered = unsafe { data.QueryGetData(&format(contents, 0, medium)) }.is_ok();
            if offered { descriptors(data).len() } else { 0 }
        }
        files => files,
    }
}

/// Reads what was dropped. Virtual files' streams are only taken here; they
/// are read on another thread.
fn read(data: &IDataObject) -> Option<Dropped> {
    let found = paths(data);
    if !found.is_empty() {
        return Some(Dropped::Paths(found));
    }
    let contents = registered(CFSTR_FILECONTENTS);
    let files: Vec<Virtual> = descriptors(data)
        .into_iter()
        .filter_map(|(index, name, size)| {
            let wanted = format(contents, index, TYMED_ISTREAM.0 | TYMED_HGLOBAL.0);
            let contents = with(data, wanted, |medium| {
                // SAFETY: the medium says which member it holds; a stream is
                // cloned, which keeps it past the release of the medium.
                unsafe {
                    if medium.tymed == TYMED_ISTREAM.0 as u32 {
                        medium.u.pstm.as_ref().cloned().map(Contents::Stream)
                    } else {
                        let mut block = bytes(medium.u.hGlobal)?;
                        // A block may be rounded up past the file's end.
                        if let Some(size) = size {
                            block.truncate(usize::try_from(size).unwrap_or(usize::MAX));
                        }
                        Some(Contents::Bytes(block))
                    }
                }
            })?;
            Some(Virtual {
                name,
                size,
                contents,
            })
        })
        .collect();
    (!files.is_empty()).then_some(Dropped::Virtual(files))
}

#[implement(IDropTarget)]
struct Target {
    island: usize,
    /// The files of the drag that is over, 0 for one that is not taken.
    files: Cell<usize>,
}

/// What the cursor shows. The files are referred to or copied, never moved.
fn allowed(offered: DROPEFFECT) -> DROPEFFECT {
    if offered.0 & DROPEFFECT_COPY.0 != 0 {
        DROPEFFECT_COPY
    } else if offered.0 & DROPEFFECT_LINK.0 != 0 {
        DROPEFFECT_LINK
    } else {
        DROPEFFECT_NONE
    }
}

/// Writes the effect back.
fn answer(effect: *mut DROPEFFECT, files: usize) {
    // SAFETY: OLE passes a valid in-out pointer.
    if let Some(effect) = unsafe { effect.as_mut() } {
        *effect = match files {
            0 => DROPEFFECT_NONE,
            _ => allowed(*effect),
        };
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let files = data.as_ref().map_or(0, count);
        let taken = app::file_drag_enter(self.island, files, Drag::new(point, keys));
        self.files.set(if taken { files } else { 0 });
        answer(effect, self.files.get());
        Ok(())
    }

    fn DragOver(
        &self,
        keys: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        if self.files.get() > 0 {
            app::file_drag_over(self.island, Drag::new(point, keys));
        }
        answer(effect, self.files.get());
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if self.files.replace(0) > 0 {
            app::file_drag_leave(self.island);
        }
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let files = self.files.replace(0);
        answer(effect, files);
        if files > 0 {
            match data.as_ref().and_then(read) {
                Some(dropped) => app::file_drop(self.island, dropped, Drag::new(point, keys)),
                None => app::file_drag_leave(self.island),
            }
        }
        Ok(())
    }
}

/// The registration of one window, revoked on drop.
pub struct Registration(HWND);

/// Takes drops on `window` for the island of this index. The thread must have
/// initialized OLE.
pub fn register(window: HWND, island: usize) -> Result<Registration> {
    let target: IDropTarget = Target {
        island,
        files: Cell::new(0),
    }
    .into();
    // SAFETY: our own window; OLE holds the target until revoked.
    unsafe { RegisterDragDrop(window, &target)? };
    Ok(Registration(window))
}

impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: revokes what `register` did, on the same thread, while the
        // window still lives.
        let _ = unsafe { RevokeDragDrop(self.0) };
    }
}
