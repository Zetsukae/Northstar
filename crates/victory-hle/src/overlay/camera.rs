//! The title's camera, and the menu's free camera.
//!
//! The title gives its main view a camera matrix through one function
//! (title+0x4fa32f0, `(camera block, matrix)`), which makes the view
//! matrix and the rest from it. An execute breakpoint on that function
//! (debug register 1 of every thread, [`hook`]) lets the free camera put
//! its own matrix in the title's place for the main view, before anything
//! is made from it. Found 2026-11-29: a scan for camera-like matrices
//! (`VICTORY_CAM_SCAN`), then hardware watchpoints (`VICTORY_WATCH`) from
//! the view's matrices back to the function that writes them.
//!
//! Diagnostics: `VICTORY_CAM_SCAN=<seconds>` searches the writable image
//! for camera-like matrices; `VICTORY_WATCH=<seconds>:<offset>` names the
//! code that writes a dword of the image; `VICTORY_CAM_LIFT=<seconds>:<m>`
//! raises the title's camera; `VICTORY_CAM_FREE=<seconds>` turns the free
//! camera on and flies it up and around.

#[cfg(all(windows, feature = "diagnostics"))]
pub(crate) fn diagnostics() {
    let env_after = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    if let Some(after) = env_after("VICTORY_CAM_SCAN") {
        let _ = std::thread::Builder::new().name("northstar-cam-scan".into()).spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(after));
            scan();
        });
    }
    if let Some((after, offset)) = std::env::var("VICTORY_WATCH").ok().and_then(|v| {
        let (a, o) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, usize::from_str_radix(o.trim_start_matches("0x"), 16).ok()?))
    }) {
        let _ = std::thread::Builder::new().name("northstar-watch".into()).spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(after));
            let (base, size) = super::clock::image();
            super::clock::writer::watch(base + offset, base, size);
        });
    }
    if let Some((after, lift)) = std::env::var("VICTORY_CAM_LIFT").ok().and_then(|v| {
        let (a, m) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, m.parse::<f32>().ok()?))
    }) {
        let _ = std::thread::Builder::new().name("northstar-cam-lift".into()).spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(after));
            *free::LIFT.lock().unwrap_or_else(|e| e.into_inner()) = lift;
            let installed = hook::install();
            std::thread::sleep(std::time::Duration::from_secs(2));
            tracing::warn!(installed, hits = hook::hits(), ours = hook::ours(), "cam lift: on");
        });
    }
    if let Some(after) = env_after("VICTORY_CAM_CENSUS") {
        let _ = std::thread::Builder::new().name("northstar-cam-census".into()).spawn(move || {
            use std::sync::atomic::Ordering::Relaxed;
            std::thread::sleep(std::time::Duration::from_secs(after));
            CENSUS.store(true, Relaxed);
            hook::install();
            std::thread::sleep(std::time::Duration::from_secs(2));
            CENSUS.store(false, Relaxed);
            let (base, size) = super::clock::image();
            for b in &BLOCKS {
                let at = b[0].load(Relaxed);
                if at == 0 {
                    continue;
                }
                let (xy, zc) = (b[2].load(Relaxed), b[3].load(Relaxed));
                let f = |v: u64| f32::from_bits(v as u32);
                let name = (at as usize).checked_sub(base).filter(|&o| o < size).map_or(format!("{at:#x}"), |o| format!("title+{o:#x}"));
                tracing::warn!(
                    "cam census: {name} calls {} place {:.2} {:.2} {:.2} back.z {:.3}",
                    b[1].load(Relaxed), f(xy), f(xy >> 32), f(zc), f(zc >> 32)
                );
            }
        });
    }
    if let Some(after) = env_after("VICTORY_CAM_FREE") {
        let _ = std::thread::Builder::new().name("northstar-cam-free".into()).spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(after));
            let on = free::set(true);
            for _ in 0..40 {
                std::thread::sleep(std::time::Duration::from_millis(50));
                free::step(0.0, 0.0, 1.0, 0.03, -0.01);
            }
            let (base, _) = super::clock::image();
            let block = super::clock::scan::bytes(base + MAIN_BLOCK + 0xc0, 64);
            let b = floats(&block, 0, 16);
            tracing::warn!(
                on, hits = hook::hits(), ours = hook::ours(), copies = free::copies(),
                block = format_args!("right {:.2} {:.2} {:.2} back {:.2} {:.2} {:.2} place {:.2} {:.2} {:.2}", b[0], b[1], b[2], b[8], b[9], b[10], b[12], b[13], b[14]),
                "cam free: flown up 40 m, turned"
            );
        });
    }
}

/// : the camera blocks the setter is called for.
#[cfg(all(windows, feature = "diagnostics"))]
static CENSUS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(all(windows, feature = "diagnostics"))]
static BLOCKS: [[std::sync::atomic::AtomicU64; 5]; 64] =
    [const { [const { std::sync::atomic::AtomicU64::new(0) }; 5] }; 64];

/// Counts block `rcx` and keeps its last place and back row's height.
#[cfg(all(windows, feature = "diagnostics"))]
fn census_add(rcx: u64, m: &[f32; 16]) {
    use std::sync::atomic::Ordering::Relaxed;
    for b in &BLOCKS {
        let at = b[0].load(Relaxed);
        if at == rcx || (at == 0 && b[0].compare_exchange(0, rcx, Relaxed, Relaxed).is_ok()) {
            b[1].fetch_add(1, Relaxed);
            b[2].store(u64::from(m[12].to_bits()) | u64::from(m[13].to_bits()) << 32, Relaxed);
            b[3].store(u64::from(m[14].to_bits()) | u64::from(m[10].to_bits()) << 32, Relaxed);
            return;
        }
    }
}

/// The function that gives a camera block its matrix: `48 81 ec d8 00 00
/// 00` (sub rsp, 0xd8) at its start in this build.
const SETTER: usize = 0x4fa32f0;
const SETTER_START: [u8; 7] = [0x48, 0x81, 0xec, 0xd8, 0x00, 0x00, 0x00];
/// The main view's camera block (what the setter is given as `rcx`):
/// the one block of the title's image given the drawn camera once a frame
/// (`VICTORY_CAM_CENSUS`, 2026-11-29; the jobs of a frame then make
/// copies of it on their stacks). (title+0x84ddf40, a viewport that lags
/// the drawn one by some metres, changed nothing on screen.)
const MAIN_BLOCK: usize = 0xa151af0;
/// A second block given a camera once a frame, some metres from the first
/// (the third-person camera behind the player, where the first is the
/// point it follows?): both are taken over.
const SECOND_BLOCK: usize = 0x84ddf40;

/// The execute breakpoint on [`SETTER`] and its handler.
#[cfg(windows)]
mod hook {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    use windows_sys::Win32::Foundation::{CloseHandle, EXCEPTION_SINGLE_STEP};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, CONTEXT, EXCEPTION_POINTERS, GetThreadContext, ReadProcessMemory,
        SetThreadContext,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, OpenThread, ResumeThread, SuspendThread,
        THREAD_GET_CONTEXT, THREAD_SET_CONTEXT, THREAD_SUSPEND_RESUME,
    };

    static AT: AtomicU64 = AtomicU64::new(0);
    static MAIN: AtomicU64 = AtomicU64::new(0);
    static SECOND: AtomicU64 = AtomicU64::new(0);
    static HITS: AtomicU64 = AtomicU64::new(0);
    static OURS: AtomicU64 = AtomicU64::new(0);

    #[allow(dead_code)]
    pub(super) fn hits() -> u64 {
        HITS.load(Relaxed)
    }

    /// Calls for the main view's camera.
    #[allow(dead_code)]
    pub(super) fn ours() -> u64 {
        OURS.load(Relaxed)
    }

    #[repr(C, align(16))]
    struct Aligned(CONTEXT);

    unsafe extern "system" fn caught(info: *mut EXCEPTION_POINTERS) -> i32 {
        // SAFETY: the system's own record of the exception; the matrix
        // changed is the one the title is about to give its main view.
        unsafe {
            let record = &*(*info).ExceptionRecord;
            let context = &mut *(*info).ContextRecord;
            if record.ExceptionCode != EXCEPTION_SINGLE_STEP || context.Dr6 & 2 == 0 || context.Rip != AT.load(Relaxed) {
                return 0;
            }
            context.Dr6 = 0;
            // Resume flag: the instruction runs once without breaking again.
            context.EFlags |= 1 << 16;
            HITS.fetch_add(1, Relaxed);
            #[cfg(feature = "diagnostics")]
            if super::CENSUS.load(Relaxed) && context.Rdx != 0 {
                super::census_add(context.Rcx, &*(context.Rdx as *const [f32; 16]));
            }
            if context.Rdx != 0 {
                let m = &mut *(context.Rdx as *mut [f32; 16]);
                if context.Rcx == MAIN.load(Relaxed) || context.Rcx == SECOND.load(Relaxed) {
                    OURS.fetch_add(1, Relaxed);
                    super::free::remember(usize::from(context.Rcx == SECOND.load(Relaxed)), m);
                    super::free::apply(m);
                } else if super::free::is_the_cameras(m) {
                    // A job's copy of the main view (the frame's jobs make
                    // their own viewports from the same matrix).
                    super::free::apply(m);
                    super::free::COPIES.fetch_add(1, Relaxed);
                }
            }
            -1
        }
    }

    /// Arms (`at` 0: disarms) debug register 1 of every other thread.
    fn arm(at: u64) {
        const CONTEXT_DEBUG_REGISTERS: u32 = 0x0010_0010;
        // SAFETY: threads of our own process, each suspended while its
        // debug registers change.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            let mut entry: THREADENTRY32 = std::mem::zeroed();
            entry.dwSize = size_of::<THREADENTRY32>() as u32;
            let (me, pid) = (GetCurrentThreadId(), GetCurrentProcessId());
            let mut more = Thread32First(snap, &mut entry) != 0;
            while more {
                if entry.th32OwnerProcessID == pid && entry.th32ThreadID != me {
                    let thread =
                        OpenThread(THREAD_GET_CONTEXT | THREAD_SET_CONTEXT | THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID);
                    if !thread.is_null() {
                        if SuspendThread(thread) != u32::MAX {
                            let mut c: Aligned = std::mem::zeroed();
                            c.0.ContextFlags = CONTEXT_DEBUG_REGISTERS;
                            if GetThreadContext(thread, &mut c.0) != 0 {
                                c.0.Dr1 = at;
                                // L1, execute (RW1 = LEN1 = 0).
                                c.0.Dr7 = (c.0.Dr7 & !(0b11 << 2 | 0xF << 20)) | if at == 0 { 0 } else { 1 << 2 };
                                SetThreadContext(thread, &c.0);
                            }
                            ResumeThread(thread);
                        }
                        CloseHandle(thread);
                    }
                }
                more = Thread32Next(snap, &mut entry) != 0;
            }
            CloseHandle(snap);
        }
    }

    /// Whether the title's code at the setter is what this build has.
    fn setter_is_there(base: usize) -> bool {
        let mut b = [0u8; 7];
        let mut done = 0usize;
        // SAFETY: a read of our own process that fails rather than faults.
        unsafe { ReadProcessMemory(GetCurrentProcess(), (base + super::SETTER) as _, b.as_mut_ptr().cast(), 7, &mut done) };
        done == 7 && b == super::SETTER_START
    }

    /// Arms the breakpoint on every thread there is now (again: threads
    /// made since are armed too). Whether this build of the title has it.
    pub(super) fn install() -> bool {
        let (base, size) = crate::overlay::clock::image();
        if base == 0 || super::MAIN_BLOCK >= size || !setter_is_there(base) {
            return false;
        }
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            // SAFETY: a handler of ours, kept for the run.
            unsafe { AddVectoredExceptionHandler(1, Some(caught)) };
        });
        MAIN.store((base + super::MAIN_BLOCK) as u64, Relaxed);
        SECOND.store((base + super::SECOND_BLOCK) as u64, Relaxed);
        AT.store((base + super::SETTER) as u64, Relaxed);
        arm(AT.load(Relaxed));
        true
    }
}

#[cfg(not(windows))]
mod hook {
    pub(super) fn install() -> bool {
        false
    }
}

/// The free camera: while on, its own matrix replaces the title's for the
/// main view; [`step`](free::step) moves it.
pub mod free {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

    static ON: AtomicBool = AtomicBool::new(false);
    /// Place, yaw and pitch (radians), and whether taken from the title yet.
    static STATE: Mutex<([f32; 3], f32, f32, bool)> = Mutex::new(([0.0; 3], 0.0, 0.0, false));
    /// The test lift (`VICTORY_CAM_LIFT`): metres added to the title's own
    /// camera.
    pub(crate) static LIFT: Mutex<f32> = Mutex::new(0.0);

    pub fn on() -> bool {
        ON.load(Relaxed)
    }

    /// Turns the free camera on (from where the title's camera is) or off.
    /// Whether it could be: the breakpoint needs this build of the title.
    pub fn set(on: bool) -> bool {
        if on && !super::hook::install() {
            return false;
        }
        if on {
            STATE.lock().unwrap_or_else(|e| e.into_inner()).3 = false;
        }
        ON.store(on, Relaxed);
        true
    }

    /// Moves the free camera: `forward`, `right`, `up` in metres (forward
    /// along where it looks, pitch included), `yaw` and `pitch` in radians.
    pub fn step(forward: f32, right: f32, up: f32, yaw: f32, pitch: f32) {
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if !s.3 {
            return;
        }
        s.1 += yaw;
        s.2 = (s.2 + pitch).clamp(-1.5, 1.5);
        let (f, r, _) = basis(s.1, s.2);
        for i in 0..3 {
            s.0[i] += f[i] * forward + r[i] * right;
        }
        s.0[2] += up;
    }

    /// Forward, right and up of a camera turned `yaw` about the vertical
    /// and `pitch` up from level.
    fn basis(yaw: f32, pitch: f32) -> ([f32; 3], [f32; 3], [f32; 3]) {
        let (sy, cy) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let forward = [-sy * cp, cy * cp, sp];
        let right = [cy, sy, 0.0];
        // up = right x forward
        let up = [
            right[1] * forward[2] - right[2] * forward[1],
            right[2] * forward[0] - right[0] * forward[2],
            right[0] * forward[1] - right[1] * forward[0],
        ];
        (forward, right, up)
    }

    pub(super) static COPIES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    #[allow(dead_code)]
    pub(super) fn copies() -> u64 {
        COPIES.load(Relaxed)
    }

    /// The title's own camera matrix of the main view, as last given.
    static GAME: Mutex<[Option<[f32; 16]>; 2]> = Mutex::new([None, None]);

    pub(super) fn remember(which: usize, m: &[f32; 16]) {
        GAME.lock().unwrap_or_else(|e| e.into_inner())[which] = Some(*m);
    }

    /// Whether `m` is the title's main camera (as last given, or a frame
    /// on: within metres of it, turned the same way).
    pub(super) fn is_the_cameras(m: &[f32; 16]) -> bool {
        if !ON.load(Relaxed) && *LIFT.lock().unwrap_or_else(|e| e.into_inner()) == 0.0 {
            return false;
        }
        let games = *GAME.lock().unwrap_or_else(|e| e.into_inner());
        games.iter().flatten().any(|g| {
            let d = (0..3).map(|i| (m[12 + i] - g[12 + i]).powi(2)).sum::<f32>();
            let turn = m[8] * g[8] + m[9] * g[9] + m[10] * g[10];
            let up = m[4] * g[4] + m[5] * g[5] + m[6] * g[6];
            d < 9.0 && turn > 0.995 && up > 0.995
        })
    }

    /// The title's camera matrix `m` for its main view, about to be given:
    /// rows right, up, back (it looks along minus the third), place.
    /// Replaced while on.
    pub(super) fn apply(m: &mut [f32; 16]) {
        let lift = *LIFT.lock().unwrap_or_else(|e| e.into_inner());
        if lift != 0.0 {
            m[14] += lift;
        }
        if !ON.load(Relaxed) {
            return;
        }
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if !s.3 {
            // Start where the title's camera is, looking where it looks.
            let forward = [-m[8], -m[9], -m[10]];
            s.0 = [m[12], m[13], m[14]];
            s.1 = (-forward[0]).atan2(forward[1]);
            s.2 = forward[2].clamp(-1.0, 1.0).asin();
            s.3 = true;
        }
        let (forward, right, up) = basis(s.1, s.2);
        m[0..3].copy_from_slice(&right);
        m[4..7].copy_from_slice(&up);
        m[8..11].copy_from_slice(&[-forward[0], -forward[1], -forward[2]]);
        m[12..15].copy_from_slice(&s.0);
    }
}

#[cfg(all(windows, feature = "diagnostics"))]
fn floats(b: &[u8], at: usize, n: usize) -> Vec<f32> {
    (0..n).map(|i| f32::from_le_bytes(b[at + 4 * i..at + 4 * i + 4].try_into().unwrap_or([0; 4]))).collect()
}

/// Whether 16 floats are a camera-like matrix: three unit rows at right
/// angles, then a place away from the origin and within the map.
#[cfg(all(windows, feature = "diagnostics"))]
fn looks_like_frame(m: &[f32]) -> bool {
    if m.iter().any(|v| !v.is_finite()) {
        return false;
    }
    let row = |r: usize| [m[4 * r], m[4 * r + 1], m[4 * r + 2]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (a, b, c, p) = (row(0), row(1), row(2), row(3));
    for r in [a, b, c] {
        if (dot(r, r) - 1.0).abs() > 0.01 {
            return false;
        }
    }
    if dot(a, b).abs() > 0.01 || dot(a, c).abs() > 0.01 || dot(b, c).abs() > 0.01 {
        return false;
    }
    // Not the identity's rows (a basis lined up with the axes is a set
    // object's, rarely the camera's).
    let axis = |r: [f32; 3]| r.iter().filter(|v| v.abs() > 0.999).count() == 1;
    if axis(a) && axis(b) && axis(c) {
        return false;
    }
    p[0].abs() > 1.0 && p[0].abs() < 20_000.0 && p[1].abs() < 20_000.0 && p[2].abs() < 5_000.0
}

#[cfg(all(windows, feature = "diagnostics"))]
fn scan() {
    use super::clock::scan::{bytes, sections};
    let (base, _) = super::clock::image();
    let parts = sections(base);
    let take = || -> Vec<Vec<u8>> { parts.iter().map(|&(at, len)| bytes(base + at, len)).collect() };
    let first = take();
    std::thread::sleep(std::time::Duration::from_secs(3));
    let second = take();
    let mut found = 0usize;
    let mut moving = 0usize;
    for ((&(at, _), a), b) in parts.iter().zip(&first).zip(&second) {
        let mut o = 0;
        while o + 64 <= a.len() {
            let m0 = floats(a, o, 16);
            if looks_like_frame(&m0) {
                let m1 = floats(b, o, 16);
                let moved = m0 != m1;
                found += 1;
                if moved {
                    moving += 1;
                }
                if moved || found <= 40 {
                    tracing::warn!(
                        offset = format_args!("{:#x}", at + o),
                        moved,
                        place = format_args!("{:.2} {:.2} {:.2} -> {:.2} {:.2} {:.2}", m0[12], m0[13], m0[14], m1[12], m1[13], m1[14]),
                        rows = format_args!(
                            "[{:.3} {:.3} {:.3}] [{:.3} {:.3} {:.3}] [{:.3} {:.3} {:.3}] w {:.2} {:.2} {:.2} {:.2}",
                            m1[0], m1[1], m1[2], m1[4], m1[5], m1[6], m1[8], m1[9], m1[10], m1[3], m1[7], m1[11], m1[15]
                        ),
                        "cam scan: a frame-like matrix"
                    );
                }
            }
            o += 16;
        }
    }
    tracing::warn!(found, moving, "cam scan: done");
}
