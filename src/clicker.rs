//! Click engine: Win32 input injection, precise timing, worker thread and global hotkeys.
//!
//! The engine is UI-agnostic. The GUI (and the hotkey thread) share one `Shared`
//! state; the worker thread does the actual clicking.

use std::mem::size_of;
use std::ptr::null_mut;
use std::sync::atomic::Ordering::{AcqRel, Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

pub const DEFAULT_CPS: f32 = 30.0;
pub const MIN_CPS: f32 = 1.0;
pub const MAX_CPS: f32 = 500.0;
pub const SPEED_STEP: f32 = 1.25;

const ID_TARGET: i32 = 1;
const ID_TOGGLE: i32 = 2;
const ID_STOP: i32 = 3;
const ID_EXIT: i32 = 4;
const ID_SLOWER: i32 = 5;
const ID_FASTER: i32 = 6;

mod win {
    use std::ffi::c_void;

    pub type HWND = *mut c_void;
    pub type BOOL = i32;
    pub type WPARAM = usize;
    pub type LPARAM = isize;

    pub const WM_HOTKEY: u32 = 0x0312;
    pub const MOD_NOREPEAT: u32 = 0x4000;

    pub const INPUT_MOUSE: u32 = 0;
    pub const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
    pub const MOUSEEVENTF_LEFTUP: u32 = 0x0004;

    pub const VK_F5: u32 = 0x74;
    pub const VK_F6: u32 = 0x75;
    pub const VK_F7: u32 = 0x76;
    pub const VK_F8: u32 = 0x77;
    pub const VK_F9: u32 = 0x78;
    pub const VK_F10: u32 = 0x79;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct POINT {
        pub x: i32,
        pub y: i32,
    }

    #[repr(C)]
    pub struct MSG {
        pub hwnd: HWND,
        pub message: u32,
        pub w_param: WPARAM,
        pub l_param: LPARAM,
        pub time: u32,
        pub pt: POINT,
        pub l_private: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct MOUSEINPUT {
        pub dx: i32,
        pub dy: i32,
        pub mouse_data: u32,
        pub dw_flags: u32,
        pub time: u32,
        pub dw_extra_info: usize,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct INPUT {
        pub kind: u32,
        pub mi: MOUSEINPUT,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        pub fn SendInput(count: u32, inputs: *const INPUT, size: i32) -> u32;
        pub fn SetCursorPos(x: i32, y: i32) -> BOOL;
        pub fn GetCursorPos(pt: *mut POINT) -> BOOL;
        pub fn RegisterHotKey(hwnd: HWND, id: i32, modifiers: u32, vk: u32) -> BOOL;
        pub fn GetMessageW(msg: *mut MSG, hwnd: HWND, min: u32, max: u32) -> i32;
    }

    #[link(name = "winmm")]
    unsafe extern "system" {
        pub fn timeBeginPeriod(period: u32) -> u32;
    }
}

/// State shared between the GUI thread, the clicker worker and the hotkey thread.
pub struct Shared {
    running: AtomicBool,
    cps_bits: AtomicU32,
    target_x: AtomicI32,
    target_y: AtomicI32,
    has_target: AtomicBool,
    pub clicks: AtomicU64,
    pub quit: AtomicBool,
}

impl Shared {
    pub fn new(cps: f32) -> Arc<Self> {
        Arc::new(Self {
            running: AtomicBool::new(false),
            cps_bits: AtomicU32::new(cps.clamp(MIN_CPS, MAX_CPS).to_bits()),
            target_x: AtomicI32::new(0),
            target_y: AtomicI32::new(0),
            has_target: AtomicBool::new(false),
            clicks: AtomicU64::new(0),
            quit: AtomicBool::new(false),
        })
    }

    pub fn cps(&self) -> f32 {
        f32::from_bits(self.cps_bits.load(Relaxed))
    }

    /// Clamp and store a new speed. Returns the value actually stored.
    pub fn set_cps(&self, cps: f32) -> f32 {
        let cps = cps.clamp(MIN_CPS, MAX_CPS);
        self.cps_bits.store(cps.to_bits(), Relaxed);
        cps
    }

    /// Multiply the current speed (used by the F9 / F10 hotkeys). Returns (old, new).
    pub fn scale_cps(&self, factor: f32) -> (f32, f32) {
        let old = self.cps();
        let new = self.set_cps(old * factor);
        (old, new)
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Acquire)
    }

    pub fn clicks(&self) -> u64 {
        self.clicks.load(Relaxed)
    }

    pub fn reset_clicks(&self) {
        self.clicks.store(0, Relaxed);
    }

    pub fn target(&self) -> Option<(i32, i32)> {
        if self.has_target.load(Acquire) {
            Some((self.target_x.load(Relaxed), self.target_y.load(Relaxed)))
        } else {
            None
        }
    }

    pub fn set_target(&self, x: i32, y: i32) {
        self.target_x.store(x, Relaxed);
        self.target_y.store(y, Relaxed);
        self.has_target.store(true, Release);
    }

    /// Capture the current cursor position as the fixed target.
    pub fn capture_target_from_cursor(&self) -> Option<(i32, i32)> {
        let (x, y) = capture_cursor()?;
        self.set_target(x, y);
        Some((x, y))
    }

    /// Start clicking at the fixed target. Requires a target; returns `false` if none is set.
    pub fn start(&self, worker: &thread::Thread) -> bool {
        if self.target().is_none() {
            return false;
        }
        if self.running.swap(true, AcqRel) {
            return true; // already running
        }
        self.clicks.store(0, Relaxed);
        worker.unpark();
        true
    }

    /// Stop clicking. Returns `true` if it was running.
    pub fn stop(&self) -> bool {
        self.running.swap(false, AcqRel)
    }
}

fn capture_cursor() -> Option<(i32, i32)> {
    let mut pt = win::POINT::default();
    if unsafe { win::GetCursorPos(&mut pt) } != 0 {
        Some((pt.x, pt.y))
    } else {
        None
    }
}

/// Move the cursor to the fixed target and inject a left click (down + up).
fn click_at(x: i32, y: i32) {
    unsafe {
        win::SetCursorPos(x, y);
        let base = win::MOUSEINPUT {
            dx: 0,
            dy: 0,
            mouse_data: 0,
            dw_flags: 0,
            time: 0,
            dw_extra_info: 0,
        };
        let down = win::INPUT {
            kind: win::INPUT_MOUSE,
            mi: win::MOUSEINPUT {
                dw_flags: win::MOUSEEVENTF_LEFTDOWN,
                ..base
            },
        };
        let up = win::INPUT {
            kind: win::INPUT_MOUSE,
            mi: win::MOUSEINPUT {
                dw_flags: win::MOUSEEVENTF_LEFTUP,
                ..base
            },
        };
        let inputs = [down, up];
        win::SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<win::INPUT>() as i32);
    }
}

/// Hybrid wait: 5 ms sleep chunks -> short sleep -> busy-spin for microsecond accuracy.
/// Returns `false` if we were asked to stop while waiting.
fn wait_until(deadline: Instant, running: &AtomicBool) -> bool {
    const SPIN_MARGIN: Duration = Duration::from_micros(2_000);
    const MAX_SLEEP: Duration = Duration::from_millis(5);

    loop {
        if !running.load(Acquire) {
            return false;
        }
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        let remaining = deadline - now;
        if remaining > SPIN_MARGIN {
            thread::sleep((remaining - SPIN_MARGIN).min(MAX_SLEEP));
        } else {
            while Instant::now() < deadline {
                if !running.load(Acquire) {
                    return false;
                }
                std::hint::spin_loop();
            }
            return true;
        }
    }
}

fn worker_loop(shared: Arc<Shared>) {
    let mut next = Instant::now();
    loop {
        if !shared.running.load(Acquire) {
            thread::park();
            next = Instant::now();
            continue;
        }
        if !wait_until(next, &shared.running) {
            continue;
        }

        let x = shared.target_x.load(Relaxed);
        let y = shared.target_y.load(Relaxed);
        click_at(x, y);
        shared.clicks.fetch_add(1, Relaxed);

        let interval = Duration::from_secs_f64(1.0 / shared.cps() as f64);
        next = Instant::now() + interval;
    }
}

/// Spawn the clicker worker thread. Returns its handle (used to wake it on start).
pub fn spawn_worker(shared: &Arc<Shared>) -> thread::Thread {
    let shared = Arc::clone(shared);
    thread::Builder::new()
        .name("clicker".into())
        .spawn(move || worker_loop(shared))
        .expect("failed to spawn clicker worker thread")
        .thread()
        .clone()
}

/// Ask Windows for 1 ms timer resolution so sleeps don't overshoot by 15 ms.
pub fn init_timer() {
    unsafe {
        win::timeBeginPeriod(1);
    }
}

/// Spawn the global hotkey listener thread.
///
/// Returns the thread handle and the names of any hotkeys that could not be
/// registered (e.g. because another application already owns them).
pub fn spawn_hotkeys<F>(
    shared: Arc<Shared>,
    worker: thread::Thread,
    wake: F,
) -> (thread::JoinHandle<()>, Vec<&'static str>)
where
    F: Fn() + Send + 'static,
{
    let (tx, rx) = mpsc::channel::<Vec<&'static str>>();
    let handle = thread::Builder::new()
        .name("hotkeys".into())
        .spawn(move || {
            let keys: [(i32, u32, &'static str); 6] = [
                (ID_TARGET, win::VK_F5, "F5"),
                (ID_TOGGLE, win::VK_F6, "F6"),
                (ID_STOP, win::VK_F7, "F7"),
                (ID_EXIT, win::VK_F8, "F8"),
                (ID_SLOWER, win::VK_F9, "F9"),
                (ID_FASTER, win::VK_F10, "F10"),
            ];
            let mut failed = Vec::new();
            for (id, vk, name) in keys {
                if unsafe { win::RegisterHotKey(null_mut(), id, win::MOD_NOREPEAT, vk) } == 0 {
                    failed.push(name);
                }
            }
            let _ = tx.send(failed);

            loop {
                let mut msg: win::MSG = unsafe { std::mem::zeroed() };
                let ret = unsafe { win::GetMessageW(&mut msg, null_mut(), 0, 0) };
                if ret <= 0 {
                    break;
                }
                if msg.message != win::WM_HOTKEY {
                    continue;
                }
                match msg.w_param as i32 {
                    ID_TARGET => {
                        let _ = shared.capture_target_from_cursor();
                    }
                    ID_TOGGLE => {
                        if shared.is_running() {
                            shared.stop();
                        } else {
                            if shared.target().is_none() {
                                let _ = shared.capture_target_from_cursor();
                            }
                            shared.start(&worker);
                        }
                    }
                    ID_STOP => {
                        shared.stop();
                    }
                    ID_EXIT => {
                        shared.quit.store(true, Release);
                    }
                    ID_SLOWER => {
                        shared.scale_cps(1.0 / SPEED_STEP);
                    }
                    ID_FASTER => {
                        shared.scale_cps(SPEED_STEP);
                    }
                    _ => {}
                }
                wake();
            }
        })
        .expect("failed to spawn hotkey thread");
    let failed = rx.recv().unwrap_or_default();
    (handle, failed)
}
