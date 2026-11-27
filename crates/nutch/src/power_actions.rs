//! The power buttons of the Controls view.

use nutch_core::controls::Power;
use windows::Win32::Foundation::{CloseHandle, HANDLE, LUID};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
    SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
};
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::{
    EWX_POWEROFF, EWX_REBOOT, EWX_SHUTDOWN, ExitWindowsEx, LockWorkStation,
    SHTDN_REASON_FLAG_PLANNED,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{PCWSTR, Result};

pub fn run(action: Power) {
    log::info!("power button: {action:?}");
    let result = match action {
        // SAFETY: no preconditions.
        Power::Lock => unsafe { LockWorkStation() },
        Power::Sleep => allow().map(|()| sleep()),
        Power::Restart => allow().and_then(|()| exit(false)),
        Power::Shutdown => allow().and_then(|()| exit(true)),
    };
    if let Err(err) = result {
        log::warn!("{action:?} failed: {err}");
    }
}

/// Suspending waits until the machine wakes, so it gets a thread of its own.
fn sleep() {
    std::thread::spawn(|| {
        // SAFETY: no pointers; not hibernation, not forced, wake events kept.
        if !unsafe { SetSuspendState(false, false, false) } {
            log::warn!("sleep failed: {}", windows::core::Error::from_thread());
        }
    });
}

fn exit(power_off: bool) -> Result<()> {
    let flags = if power_off {
        EWX_SHUTDOWN | EWX_POWEROFF
    } else {
        EWX_REBOOT
    };
    // SAFETY: no pointers. Applications are asked, not forced.
    unsafe { ExitWindowsEx(flags, SHTDN_REASON_FLAG_PLANNED) }
}

/// Turns on the privilege that suspending and shutting down need, which every
/// user holds but has off.
fn allow() -> Result<()> {
    let mut token = HANDLE::default();
    // SAFETY: valid out pointers; the token is closed before returning.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &mut token)?;
        let mut luid = LUID::default();
        let result =
            LookupPrivilegeValueW(PCWSTR::null(), SE_SHUTDOWN_NAME, &mut luid).and_then(|()| {
                let privileges = TOKEN_PRIVILEGES {
                    PrivilegeCount: 1,
                    Privileges: [LUID_AND_ATTRIBUTES {
                        Luid: luid,
                        Attributes: SE_PRIVILEGE_ENABLED,
                    }],
                };
                AdjustTokenPrivileges(token, false, Some(&privileges), 0, None, None)
            });
        let _ = CloseHandle(token);
        result
    }
}
