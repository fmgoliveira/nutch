//! Windows' own dialog to pick files, on a thread of its own so that the
//! island goes on.

use std::sync::mpsc::Sender;
use std::thread;

use nutch_core::msg::Msg;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FileOpenDialog, IFileOpenDialog,
    SIGDN_FILESYSPATH,
};
use windows::core::{Result, w};

/// Asks for files to send to the phone. Nothing comes back when the dialog is
/// cancelled.
pub fn ask(tx: Sender<Msg>) {
    let spawned = thread::Builder::new()
        .name("pick files".into())
        .spawn(move || {
            // SAFETY: once on this thread, undone before it ends.
            let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
            match pick() {
                Ok(paths) => {
                    let _ = tx.send(Msg::PhoneFiles(paths));
                }
                // Cancelled, most of the time.
                Err(err) => log::debug!("no files picked: {err}"),
            }
            if initialized {
                // SAFETY: balances the call above.
                unsafe { CoUninitialize() };
            }
        });
    if let Err(err) = spawned {
        log::warn!("cannot ask for files: {err}");
    }
}

fn pick() -> Result<Vec<String>> {
    // SAFETY: COM is ready on this thread, and each path is freed once after
    // it was copied.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let options = dialog.GetOptions()?;
        dialog
            .SetOptions(options | FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM)?;
        dialog.SetTitle(w!("Send to phone"))?;
        dialog.SetOkButtonLabel(w!("Send"))?;
        dialog.Show(None)?;
        let picked = dialog.GetResults()?;
        let mut paths = Vec::new();
        for index in 0..picked.GetCount()? {
            let name = picked.GetItemAt(index)?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let text = name.to_string();
            CoTaskMemFree(Some(name.0.cast()));
            paths.extend(text);
        }
        Ok(paths)
    }
}
