//! What the tracker needs to tell "playing" from "stepped away": when the
//! last keyboard, mouse or controller input was, which program's window is
//! in front, and which games have a window of their own (and where). Only
//! times and programs' paths are read, never what was pressed, and nothing
//! touches the game itself.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

/// Last controller input, in Windows' milliseconds-since-boot (the same
/// clock as keyboard and mouse input, which doesn't jump when the time of
/// day is changed). 0: none yet.
static PAD_INPUT: AtomicU64 = AtomicU64::new(0);
/// A game is being timed or paused: controllers are watched closely only then.
static WATCHING: AtomicBool = AtomicBool::new(false);

pub fn watch(on: bool) {
    WATCHING.store(on, Ordering::Relaxed);
}

/// Holding View and Menu this long (Create and Options on a PlayStation pad,
/// Minus and Plus on a Switch pad) opens Hearth's console from the tray, so
/// Hearth can be started from the couch without a keyboard. Held, so a quick
/// press of both in a game doesn't count.
const WAKE_HOLD: Duration = Duration::from_millis(900);
static ON_WAKE: OnceLock<Box<dyn Fn(Option<&'static str>) + Send + Sync>> = OnceLock::new();

/// What to do when the wake buttons are held: None to open the console,
/// or why it isn't opened.
pub fn on_wake(f: impl Fn(Option<&'static str>) + Send + Sync + 'static) {
    let _ = ON_WAKE.set(Box::new(f));
}

/// Hearth's own window is in front and showing: the page's controller
/// handling has the buttons then (Menu alone already opens and closes the
/// console). A minimised window can stay "in front" with nothing showing,
/// and the page hears no controller then.
#[cfg(windows)]
fn hearth_in_front() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible};
    // SAFETY: the window handle is only passed back to Windows.
    unsafe {
        let hwnd = GetForegroundWindow();
        let mut pid = 0u32;
        !hwnd.is_null()
            && GetWindowThreadProcessId(hwnd, &mut pid) != 0
            && pid == std::process::id()
            && IsIconic(hwnd) == 0
            && IsWindowVisible(hwnd) != 0
    }
}

/// Last keyboard, mouse or controller input, in unix seconds.
#[cfg(windows)]
pub fn last_input(now: i64) -> i64 {
    use windows_sys::Win32::System::SystemInformation::GetTickCount64;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    // SAFETY: plain query.
    let tick = unsafe { GetTickCount64() };
    let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: plain out-parameter with its size set.
    let keys_ago = if unsafe { GetLastInputInfo(&mut info) } == 0 {
        0
    } else {
        // The low 32 bits of the same tick count, wrapping every 49 days.
        u64::from((tick as u32).wrapping_sub(info.dwTime))
    };
    let pad = PAD_INPUT.load(Ordering::Relaxed);
    let pad_ago = if pad == 0 { u64::MAX } else { tick.saturating_sub(pad) };
    now - (keys_ago.min(pad_ago) / 1000).min(i64::MAX as u64) as i64
}

#[cfg(not(windows))]
pub fn last_input(now: i64) -> i64 {
    now
}

/// The program of the window in front, then the programs that started it
/// (a game's window may belong to javaw.exe or an emulator that a launcher
/// in the game's folder started). Empty for Hearth's own windows.
/// `parents`: every process as (pid, parent pid), from the tracker's scan.
#[cfg(windows)]
pub fn front_exes(parents: &[(u32, u32)]) -> Vec<PathBuf> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    // SAFETY: the window handle is only passed back to Windows.
    let pid = unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return Vec::new();
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        pid
    };
    if pid == 0 || pid == std::process::id() {
        return Vec::new();
    }
    let mut chain = vec![pid];
    while chain.len() < 4 {
        match parents.iter().find(|(p, _)| *p == *chain.last().unwrap()) {
            Some((_, parent)) if *parent != 0 && !chain.contains(parent) => chain.push(*parent),
            _ => break,
        }
    }
    chain.into_iter().filter_map(exe_of).collect()
}

#[cfg(not(windows))]
pub fn front_exes(_parents: &[(u32, u32)]) -> Vec<PathBuf> {
    Vec::new()
}

/// The programs with windows, for away detection.
#[derive(Default)]
pub struct Windows {
    /// Programs with a window of their own, shown or minimised.
    pub windowed: Vec<PathBuf>,
    /// Programs with a window showing on another screen than the window in
    /// front: a game left on a second monitor while you're in Discord.
    pub elsewhere: Vec<PathBuf>,
}

#[cfg(windows)]
pub fn windows() -> Windows {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows_sys::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONULL};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible};

    struct Seen {
        front_monitor: isize,
        windowed: Vec<u32>,
        elsewhere: Vec<u32>,
    }
    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> i32 {
        // SAFETY: `data` is the `Seen` passed to EnumWindows below, alive for the call.
        let seen = unsafe { &mut *(data as *mut Seen) };
        unsafe {
            if IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            // On another virtual desktop, or a suspended Store app: not shown.
            let mut cloaked = 0u32;
            if DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as u32, &mut cloaked as *mut u32 as *mut _, 4) == 0 && cloaked != 0 {
                return 1;
            }
            let minimised = IsIconic(hwnd) != 0;
            let mut r: RECT = std::mem::zeroed();
            if !minimised && (GetWindowRect(hwnd, &mut r) == 0 || r.right - r.left < 200 || r.bottom - r.top < 150) {
                return 1;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 {
                return 1;
            }
            if !seen.windowed.contains(&pid) {
                seen.windowed.push(pid);
            }
            if !minimised {
                let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) as isize;
                if monitor != 0 && monitor != seen.front_monitor && !seen.elsewhere.contains(&pid) {
                    seen.elsewhere.push(pid);
                }
            }
        }
        1
    }
    // SAFETY: the callback only touches `seen` while EnumWindows runs.
    unsafe {
        let front = GetForegroundWindow();
        let front_monitor = if front.is_null() { 0 } else { MonitorFromWindow(front, MONITOR_DEFAULTTONULL) as isize };
        let mut seen = Seen { front_monitor, windowed: Vec::new(), elsewhere: Vec::new() };
        EnumWindows(Some(each), &mut seen as *mut Seen as LPARAM);
        // Nothing in front (the desktop): no screen to be "another" one.
        if front_monitor == 0 {
            seen.elsewhere.clear();
        }
        Windows {
            windowed: seen.windowed.into_iter().filter_map(exe_of).collect(),
            elsewhere: seen.elsewhere.into_iter().filter_map(exe_of).collect(),
        }
    }
}

#[cfg(not(windows))]
pub fn windows() -> Windows {
    Windows::default()
}

#[cfg(windows)]
fn exe_of(pid: u32) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: the handle is checked before use and closed after.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(process);
        ok.then(|| PathBuf::from(std::ffi::OsString::from_wide(&buf[..len as usize])))
    }
}

/// XInput's four slots (Xbox pads, and Steam Input's stand-ins), then the
/// joystick API's sixteen, which also sees PlayStation and Switch pads, wheels
/// and anything else Windows lists as a game controller. A pad on both
/// counts twice, which is harmless: either press is input.
const XINPUT_SLOTS: usize = 4;
const SLOTS: usize = XINPUT_SLOTS + 16;

/// Watches controllers on a thread of its own, four times a second: for
/// input while a game is timed or paused, and otherwise only for the wake
/// buttons. An empty slot is asked again only every 3 seconds (asking an
/// empty slot is slow). A stick resting off-centre or drifting isn't input:
/// only presses and real movement count.
pub fn start() {
    #[cfg(windows)]
    std::thread::Builder::new()
        .name("controller-input".into())
        .spawn(|| {
            use std::time::Instant;
            let mut last: [Option<Pad>; SLOTS] = [None; SLOTS];
            let mut retry: [Option<Instant>; SLOTS] = [None; SLOTS];
            // When the wake buttons went down, and whether this hold has opened Hearth.
            let mut held_since: Option<Instant> = None;
            let mut woke = false;
            loop {
                let watching = WATCHING.load(Ordering::Relaxed);
                let mut wake = false;
                let mut xinput = false;
                for slot in 0..SLOTS {
                    if retry[slot].is_some_and(|t| t.elapsed() < Duration::from_secs(3)) {
                        continue;
                    }
                    let now = if slot < XINPUT_SLOTS { pad_state(slot as u32) } else { joy_state((slot - XINPUT_SLOTS) as u32) };
                    retry[slot] = if now.is_none() { Some(Instant::now()) } else { None };
                    xinput |= slot < XINPUT_SLOTS && now.is_some();
                    // An Xbox-style pad from another maker is in the joystick
                    // API too, where buttons 9 and 10 are its stick clicks:
                    // the joystick API's wake counts only with no XInput pad.
                    wake |= now.is_some_and(|p| p.wake) && (slot < XINPUT_SLOTS || !xinput);
                    if !watching {
                        // Forget how controllers looked: a button let go in the
                        // meantime isn't input once watching starts again.
                        last[slot] = None;
                        continue;
                    }
                    if let (Some(a), Some(b)) = (last[slot], now) {
                        if a.moved_from(&b) {
                            // SAFETY: plain query.
                            PAD_INPUT.store(unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }, Ordering::Relaxed);
                        }
                    }
                    // Sticks are compared with where they were when input was
                    // last noticed, so slow drift never adds up to "movement".
                    if now.is_none() || last[slot].is_none() || now.zip(last[slot]).is_some_and(|(b, a)| a.moved_from(&b)) {
                        last[slot] = now;
                    }
                }
                if !wake {
                    held_since = None;
                    woke = false;
                } else if !woke && held_since.get_or_insert_with(Instant::now).elapsed() >= WAKE_HOLD {
                    woke = true;
                    // Not while a game is being timed: the buttons are the game's then.
                    let skip = if watching {
                        Some("a game is being timed")
                    } else if hearth_in_front() {
                        Some("Hearth is already in front")
                    } else {
                        None
                    };
                    if let Some(f) = ON_WAKE.get() {
                        f(skip);
                    }
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        })
        .expect("start controller watcher");
}

#[derive(Clone, Copy)]
struct Pad {
    buttons: u32,
    /// The joystick API's D-pad, which isn't among its buttons.
    pov: u32,
    triggers: [bool; 2],
    /// Sticks, and the joystick API's triggers (they're axes there).
    sticks: [i32; 6],
    /// The wake buttons are both down (see `WAKE_HOLD`).
    wake: bool,
}

impl Pad {
    /// A button or trigger changed, or a stick moved by a quarter of its range.
    fn moved_from(&self, other: &Pad) -> bool {
        self.buttons != other.buttons
            || self.pov != other.pov
            || self.triggers != other.triggers
            || self.sticks.iter().zip(other.sticks).any(|(a, b)| (a - b).abs() > 8192)
    }
}

/// A controller's state, sticks inside the standard dead zone read as
/// centred; None if no controller is in that slot.
#[cfg(windows)]
fn pad_state(slot: u32) -> Option<Pad> {
    use windows_sys::Win32::UI::Input::XboxController::{XInputGetState, XINPUT_STATE};
    let mut state: XINPUT_STATE = unsafe { std::mem::zeroed() };
    // SAFETY: out-parameter of the documented size.
    if unsafe { XInputGetState(slot, &mut state) } != 0 {
        return None;
    }
    let g = state.Gamepad;
    let stick = |v: i16| -> i32 {
        let v = i32::from(v);
        if v.abs() < 7849 { 0 } else { v }
    };
    // XINPUT_GAMEPAD_BACK (View) and XINPUT_GAMEPAD_START (Menu).
    const WAKE: u16 = 0x0020 | 0x0010;
    Some(Pad {
        wake: g.wButtons & WAKE == WAKE,
        buttons: u32::from(g.wButtons),
        pov: 0,
        triggers: [g.bLeftTrigger > 30, g.bRightTrigger > 30],
        sticks: [stick(g.sThumbLX), stick(g.sThumbLY), stick(g.sThumbRX), stick(g.sThumbRY), 0, 0],
    })
}

/// A game controller through the joystick API (winmm), or None if that id
/// has none. Axes run 0..65535 and are recentred to match XInput's sticks.
/// A DualSense's motion sensor isn't among them, so a pad lying on the table
/// reads as still.
#[cfg(windows)]
fn joy_state(id: u32) -> Option<Pad> {
    use windows_sys::Win32::Media::Multimedia::{joyGetDevCapsW, joyGetPosEx, JOYCAPSW, JOYINFOEX};
    // X, Y, Z, R, U, V, the D-pad and the buttons (JOY_RETURNALL).
    const RETURN_ALL: u32 = 0xFF;
    let mut info = JOYINFOEX { dwSize: std::mem::size_of::<JOYINFOEX>() as u32, dwFlags: RETURN_ALL, ..unsafe { std::mem::zeroed() } };
    // SAFETY: out-parameter with its size set.
    if unsafe { joyGetPosEx(id, &mut info) } != 0 {
        return None;
    }
    let axis = |v: u32| -> i32 {
        let v = v.min(65535) as i32 - 32768;
        if v.abs() < 7849 { 0 } else { v }
    };
    // Buttons 9 and 10 are Create and Options on a PlayStation pad, Minus and
    // Plus on a Switch pad. An Xbox pad is here too, where they're the stick
    // clicks: it's left to XInput (Microsoft's vendor id, 0x045E).
    let mut caps: JOYCAPSW = unsafe { std::mem::zeroed() };
    // SAFETY: out-parameter of the size given.
    let xbox = unsafe { joyGetDevCapsW(id as usize, &mut caps, std::mem::size_of::<JOYCAPSW>() as u32) } == 0 && caps.wMid == 0x045E;
    const WAKE: u32 = (1 << 8) | (1 << 9);
    Some(Pad {
        wake: !xbox && info.dwButtons & WAKE == WAKE,
        buttons: info.dwButtons,
        pov: info.dwPOV,
        triggers: [false; 2],
        sticks: [axis(info.dwXpos), axis(info.dwYpos), axis(info.dwZpos), axis(info.dwRpos), axis(info.dwUpos), axis(info.dwVpos)],
    })
}

#[cfg(test)]
mod tests {
    use super::Pad;

    const REST: Pad = Pad { buttons: 0, pov: 0xFFFF, triggers: [false; 2], sticks: [0, 0, 0, 0, -32768, -32768], wake: false };

    #[test]
    fn a_press_the_d_pad_or_a_pulled_trigger_is_input() {
        assert!(REST.moved_from(&Pad { buttons: 1, ..REST }));
        assert!(REST.moved_from(&Pad { pov: 9000, ..REST }));
        assert!(REST.moved_from(&Pad { sticks: [0, 0, 0, 0, 20000, -32768], ..REST }));
    }

    #[test]
    fn a_pad_at_rest_or_drifting_is_not() {
        assert!(!REST.moved_from(&REST));
        assert!(!REST.moved_from(&Pad { sticks: [3000, 0, 0, 0, -32768, -30000], ..REST }));
    }
}
