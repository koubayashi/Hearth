//! Sleep, lock and shut down from the console, with only a controller.

use crate::{tracking, CmdResult};
use tauri::AppHandle;

#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::{CloseHandle, GetLastError, ERROR_SUCCESS, HANDLE, LUID},
    Security::{AdjustTokenPrivileges, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY},
    System::{
        Power::SetSuspendState,
        Shutdown::{ExitWindowsEx, LockWorkStation, EWX_POWEROFF, SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_OTHER},
        Threading::{GetCurrentProcess, OpenProcessToken},
    },
};

/// Sleep and shut down need the shutdown privilege switched on in Hearth's
/// own token. Every account has it; no admin rights involved.
#[cfg(windows)]
fn allow_shutdown() -> CmdResult<()> {
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token) == 0 {
            return Err("Windows wouldn't let Hearth do that.".into());
        }
        let mut luid = LUID { LowPart: 0, HighPart: 0 };
        let mut ok = LookupPrivilegeValueW(std::ptr::null(), SE_SHUTDOWN_NAME, &mut luid) != 0;
        if ok {
            let tp = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [windows_sys::Win32::Security::LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }] };
            // Succeeds even when the privilege wasn't granted: the last error says.
            ok = AdjustTokenPrivileges(token, 0, &tp, 0, std::ptr::null_mut(), std::ptr::null_mut()) != 0 && GetLastError() == ERROR_SUCCESS;
        }
        CloseHandle(token);
        if ok {
            Ok(())
        } else {
            Err("Windows wouldn't let Hearth do that.".into())
        }
    }
}

/// `sleep`, `lock` or `shutdown`.
#[tauri::command]
pub fn power(app: AppHandle, action: String) -> CmdResult<()> {
    #[cfg(windows)]
    unsafe {
        match action.as_str() {
            "lock" => {
                if LockWorkStation() == 0 {
                    return Err("Couldn't lock the PC.".into());
                }
            }
            // A game left running sleeps with the PC; the tracker already
            // leaves the time asleep out, so its sitting carries on after.
            "sleep" => {
                allow_shutdown()?;
                if !SetSuspendState(false, false, false) {
                    return Err("Couldn't put the PC to sleep. It may not support sleep from an app.".into());
                }
            }
            "shutdown" => {
                allow_shutdown()?;
                // Saved before Windows starts closing programs, in case Hearth
                // goes before it hears about it.
                tracking::flush(&app);
                if ExitWindowsEx(EWX_POWEROFF, SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_FLAG_PLANNED) == 0 {
                    return Err("Couldn't shut down the PC.".into());
                }
            }
            _ => return Err(format!("Unknown power action: {action}")),
        }
    }
    #[cfg(not(windows))]
    let _ = (app, action);
    Ok(())
}
