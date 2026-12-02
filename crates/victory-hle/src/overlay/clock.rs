//! The title's time of day, for the in-game menu: read, set and held.
//!
//! Where the title keeps its hour and minute is not something the console
//! tells; `VICTORY_CLOCK=<hour>,<minute>` gives them as offsets (hex) into
//! the title's image, and `VICTORY_CLOCK_SCAN=1` (diagnostics) looks for
//! them: the writable sections of the image are watched for dwords that
//! count minutes, and the log names them with their neighbours.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

/// The title's image: base and size.
static IMAGE: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];
static FROZEN: AtomicBool = AtomicBool::new(false);
/// The time held while frozen.
static HELD: Mutex<(u32, u32)> = Mutex::new((0, 0));

/// The title's image: base and size (0 before it is mapped).
pub(crate) fn image() -> (usize, usize) {
    (IMAGE[0].load(Relaxed), IMAGE[1].load(Relaxed))
}

/// Told by the launcher once the title's image is mapped.
pub fn title_image(base: usize, size: usize) {
    IMAGE[0].store(base, Relaxed);
    IMAGE[1].store(size, Relaxed);
    #[cfg(all(windows, feature = "diagnostics"))]
    match std::env::var("VICTORY_CLOCK_SCAN").as_deref() {
        Ok("1") => {
            let _ = std::thread::Builder::new().name("northstar-clock-scan".into()).spawn(scan::run);
        }
        Ok("2") => {
            let _ = std::thread::Builder::new().name("northstar-clock-scan".into()).spawn(scan::source);
        }
        _ => {}
    }
    #[cfg(all(windows, feature = "diagnostics"))]
    super::camera::diagnostics();
    // `VICTORY_WATCH_LOD0=1`: the first nearest-level entry a listed frame
    // finds at -1 (`victory_gpu`'s `lod0_census`) is watched for writes,
    // 8 s, with who wrote it (`notes/Black sand.md`).
    #[cfg(all(windows, feature = "diagnostics"))]
    if std::env::var_os("VICTORY_WATCH_LOD0").is_some_and(|v| v == "1") {
        let _ = std::thread::Builder::new().name("northstar-lod0-watch".into()).spawn(move || {
            loop {
                std::thread::sleep(std::time::Duration::from_millis(500));
                let at = victory_gpu::lod0_watch_wanted();
                if at != 0 {
                    tracing::warn!(at = format_args!("{at:#x}"), "nearest-level entry at -1: watched for writes (VICTORY_WATCH_LOD0)");
                    writer::watch(at, IMAGE[0].load(Relaxed), IMAGE[1].load(Relaxed));
                    return;
                }
            }
        });
    }
    // `VICTORY_CLOCK_POKE=<seconds>:<offset>:<u32|f32>:<value>;...`: writes
    // each value into the image at those times and logs the clock after.
    #[cfg(all(windows, feature = "diagnostics"))]
    if let Ok(list) = std::env::var("VICTORY_CLOCK_POKE") {
        let pokes: Vec<(u64, usize, String, String)> = list
            .split(';')
            .filter_map(|p| {
                let mut f = p.split(':');
                Some((
                    f.next()?.parse().ok()?,
                    usize::from_str_radix(f.next()?.trim_start_matches("0x"), 16).ok()?,
                    f.next()?.to_string(),
                    f.next()?.to_string(),
                ))
            })
            .collect();
        let began = std::time::Instant::now();
        for (at, offset, kind, value) in pokes {
            let _ = std::thread::Builder::new().name("northstar-clock-poke".into()).spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(at).saturating_sub(began.elapsed()));
                let bits = match kind.as_str() {
                    "f32" => value.parse::<f32>().map(f32::to_bits).ok(),
                    _ => value.parse::<u32>().ok(),
                };
                let base = IMAGE[0].load(Relaxed);
                let before = now();
                let done = bits.is_some_and(|b| write(base + offset, b));
                for wait in [100u64, 3000] {
                    std::thread::sleep(std::time::Duration::from_millis(wait));
                    tracing::warn!(offset = format_args!("{offset:#x}"), kind, value, done, ?before, after = ?now(), wait, "clock poke");
                }
            });
        }
    }
    // `VICTORY_CLOCK_WRITER=<seconds>`: a hardware watchpoint on the minute
    // that long after the start names the code that writes it.
    #[cfg(all(windows, feature = "diagnostics"))]
    if let Some(after) = std::env::var("VICTORY_CLOCK_WRITER").ok().and_then(|v| v.parse::<u64>().ok()) {
        let _ = std::thread::Builder::new().name("northstar-clock-writer".into()).spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(after));
            if let Some((_, m)) = addresses() {
                writer::watch(m, IMAGE[0].load(Relaxed), IMAGE[1].load(Relaxed));
            }
        });
    }
    // `VICTORY_CLOCK_SET=<seconds>:<hour>`: sets the hour that long after
    // the start and logs the clock for a minute after.
    #[cfg(all(windows, feature = "diagnostics"))]
    if let Some((after, hour)) = std::env::var("VICTORY_CLOCK_SET")
        .ok()
        .and_then(|v| v.split_once(':').and_then(|(a, h)| Some((a.parse::<u64>().ok()?, h.parse::<u32>().ok()?))))
    {
        let _ = std::thread::Builder::new().name("northstar-clock-set".into()).spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(after));
            tracing::warn!(before = ?now(), "clock test: setting the hour to {hour}");
            set(hour, 0);
            for i in 0..12 {
                std::thread::sleep(std::time::Duration::from_millis(if i == 0 { 100 } else { 5000 }));
                let (_, m) = addresses().unwrap_or((0, 0));
                tracing::warn!(now = ?now(), ms_of_day = read(m + 8), minutes_of_day = read(m + 12), "clock test");
            }
        });
    }
}

/// Offsets of the hour and the minute in the title's image: what this build
/// of the title was found to use, or `VICTORY_CLOCK`.
fn offsets() -> Option<(usize, usize)> {
    static AT: std::sync::OnceLock<Option<(usize, usize)>> = std::sync::OnceLock::new();
    *AT.get_or_init(|| {
        let Ok(text) = std::env::var("VICTORY_CLOCK") else {
            return Some(FOUND);
        };
        let (h, m) = text.split_once(',')?;
        let hex = |s: &str| usize::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok();
        Some((hex(h)?, hex(m)?))
    })
}

/// The hour and the minute of this build of the title (2026-11-29): six
/// dwords, day, month, year, hour, minute, second, that the code which
/// fills the clock the rest of the game reads (`VICTORY_CLOCK_WRITER`: a
/// copy at title+0x74df888, made again from these whenever they differ)
/// takes its time from. Written here, the sky follows. Used only while the
/// year is where it should be ([`addresses`]), so that another build's
/// image is left alone.
const FOUND: (usize, usize) = (0xab5cdd0, 0xab5cdd4);

fn addresses() -> Option<(usize, usize)> {
    let (base, size) = (IMAGE[0].load(Relaxed), IMAGE[1].load(Relaxed));
    let (h, m) = offsets()?;
    if base == 0 || h < 4 || h + 4 > size || m + 4 > size {
        return None;
    }
    if (h, m) == FOUND && !read(base + h - 4).is_some_and(|year| (1900..2200).contains(&year)) {
        return None;
    }
    Some((base + h, base + m))
}

#[cfg(windows)]
fn read(at: usize) -> Option<u32> {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut value = 0u32;
    let mut done = 0usize;
    // SAFETY: a read of our own process that fails rather than faults.
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), at as _, (&raw mut value).cast(), 4, &mut done) };
    (ok != 0 && done == 4).then_some(value)
}

#[cfg(windows)]
fn write(at: usize, value: u32) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut done = 0usize;
    // SAFETY: a write of our own process that fails rather than faults, to a
    // dword the title keeps its clock in.
    let ok = unsafe { WriteProcessMemory(GetCurrentProcess(), at as _, (&raw const value).cast(), 4, &mut done) };
    ok != 0 && done == 4
}

#[cfg(not(windows))]
fn read(_: usize) -> Option<u32> {
    None
}

#[cfg(not(windows))]
fn write(_: usize, _: u32) -> bool {
    false
}

/// The title's hour and minute, if they are known and look like a time.
pub fn now() -> Option<(u32, u32)> {
    let (h, m) = addresses()?;
    let (h, m) = (read(h)?, read(m)?);
    (h < 24 && m < 60).then_some((h, m))
}

/// Sets the title's time; whether it was written.
pub fn set(hour: u32, minute: u32) -> bool {
    let Some((h, m)) = addresses() else { return false };
    *HELD.lock().unwrap_or_else(|e| e.into_inner()) = (hour, minute);
    let done = write(m, minute) && write(h, hour);
    tracing::info!(hour, minute, done, "the title's clock set");
    done
}

pub fn frozen() -> bool {
    FROZEN.load(Relaxed)
}

/// Holds the title's time where it is (written again every few
/// milliseconds), or lets it run.
pub fn freeze(on: bool) {
    if let Some(time) = now() {
        *HELD.lock().unwrap_or_else(|e| e.into_inner()) = time;
    }
    FROZEN.store(on, Relaxed);
    static STARTED: std::sync::Once = std::sync::Once::new();
    if on {
        STARTED.call_once(|| {
            let _ = std::thread::Builder::new().name("northstar-clock-hold".into()).spawn(|| {
                loop {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    if FROZEN.load(Relaxed) {
                        let (h, m) = *HELD.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some((ha, ma)) = addresses() {
                            write(ma, m);
                            write(ha, h);
                        }
                    }
                }
            });
        });
    }
}

/// `VICTORY_CLOCK_WRITER`: which code of the title writes the clock block.
/// Debug register 0 of every thread watches the minute for writes for a
/// few seconds; the first writers are logged with the code around them and
/// their registers at the write.
#[cfg(all(windows, feature = "diagnostics"))]
pub(crate) mod writer {
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

    use windows_sys::Win32::Foundation::{CloseHandle, EXCEPTION_SINGLE_STEP};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, CONTEXT, EXCEPTION_POINTERS, GetThreadContext, ReadProcessMemory,
        RemoveVectoredExceptionHandler, SetThreadContext,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, OpenThread, ResumeThread, SuspendThread,
        THREAD_GET_CONTEXT, THREAD_SET_CONTEXT, THREAD_SUSPEND_RESUME,
    };

    const HITS: usize = 8;
    /// The instruction after each different write seen, and how often.
    static RIPS: [AtomicU64; HITS] = [const { AtomicU64::new(0) }; HITS];
    static COUNTS: [AtomicU64; HITS] = [const { AtomicU64::new(0) }; HITS];
    /// The registers at each one's first write: rax, rbx, rcx, rdx, rsi,
    /// rdi, rbp, rsp, r8..r15.
    static REGS: [[AtomicU64; 16]; HITS] = [const { [const { AtomicU64::new(0) }; 16] }; HITS];
    static TAKEN: AtomicUsize = AtomicUsize::new(0);
    /// 96 qwords of the stack at the first write.
    static STACK: [AtomicU64; 96] = [const { AtomicU64::new(0) }; 96];

    #[repr(C, align(16))]
    struct Aligned(CONTEXT);

    const CONTEXT_DEBUG_REGISTERS: u32 = 0x0010_0010;

    unsafe extern "system" fn caught(info: *mut EXCEPTION_POINTERS) -> i32 {
        // SAFETY: the system's own record of the exception.
        unsafe {
            let record = &*(*info).ExceptionRecord;
            let context = &mut *(*info).ContextRecord;
            if record.ExceptionCode != EXCEPTION_SINGLE_STEP || context.Dr6 & 1 == 0 {
                return 0; // EXCEPTION_CONTINUE_SEARCH
            }
            context.Dr6 = 0;
            let rip = context.Rip;
            for i in 0..HITS {
                let seen = RIPS[i].load(Relaxed);
                if seen == rip {
                    COUNTS[i].fetch_add(1, Relaxed);
                    break;
                }
                if seen == 0 && TAKEN.fetch_add(1, Relaxed) == i {
                    let r = [
                        context.Rax, context.Rbx, context.Rcx, context.Rdx, context.Rsi, context.Rdi, context.Rbp,
                        context.Rsp, context.R8, context.R9, context.R10, context.R11, context.R12, context.R13,
                        context.R14, context.R15,
                    ];
                    for (slot, v) in REGS[i].iter().zip(r) {
                        slot.store(v, Relaxed);
                    }
                    // The stack above the write (the caller's frame and its
                    // return address).
                    if i == 0 {
                        let top = context.Rsp as *const u64;
                        for (k, slot) in STACK.iter().enumerate() {
                            slot.store(top.add(k).read_volatile(), Relaxed);
                        }
                    }
                    RIPS[i].store(rip, Relaxed);
                    COUNTS[i].store(1, Relaxed);
                    break;
                }
            }
            -1 // EXCEPTION_CONTINUE_EXECUTION
        }
    }

    /// Sets (or clears, `at` 0) debug register 0 of every other thread.
    fn arm(at: usize) -> usize {
        let mut armed = 0;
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
                    let thread = OpenThread(
                        THREAD_GET_CONTEXT | THREAD_SET_CONTEXT | THREAD_SUSPEND_RESUME,
                        0,
                        entry.th32ThreadID,
                    );
                    if !thread.is_null() {
                        if SuspendThread(thread) != u32::MAX {
                            let mut c: Aligned = std::mem::zeroed();
                            c.0.ContextFlags = CONTEXT_DEBUG_REGISTERS;
                            if GetThreadContext(thread, &mut c.0) != 0 {
                                c.0.Dr0 = at as u64;
                                // L0, write, four bytes; or nothing.
                                c.0.Dr7 = if at == 0 { c.0.Dr7 & !0xF0003 } else { (c.0.Dr7 & !0xF0003) | 1 | 0b01 << 16 | 0b11 << 18 };
                                if SetThreadContext(thread, &c.0) != 0 {
                                    armed += 1;
                                }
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
        armed
    }

    fn code(at: usize, len: usize) -> String {
        let mut b = vec![0u8; len];
        let mut done = 0usize;
        // SAFETY: a read of our own process that fails rather than faults.
        unsafe { ReadProcessMemory(GetCurrentProcess(), at as _, b.as_mut_ptr().cast(), len, &mut done) };
        b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ")
    }

    pub(crate) fn watch(at: usize, base: usize, size: usize) {
        // SAFETY: a handler of ours, removed below.
        let handler = unsafe { AddVectoredExceptionHandler(1, Some(caught)) };
        let armed = arm(at);
        tracing::warn!(armed, at = format_args!("{at:#x}"), "clock writer: watching the minute");
        std::thread::sleep(std::time::Duration::from_secs(8));
        arm(0);
        std::thread::sleep(std::time::Duration::from_millis(200));
        // SAFETY: the handler added above.
        unsafe { RemoveVectoredExceptionHandler(handler) };
        for i in 0..HITS {
            let rip = RIPS[i].load(Relaxed) as usize;
            if rip == 0 {
                continue;
            }
            let name = if rip >= base && rip < base + size { format!("title+{:#x}", rip - base) } else { format!("{rip:#x}") };
            let regs: Vec<String> = ["rax", "rbx", "rcx", "rdx", "rsi", "rdi", "rbp", "rsp", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15"]
                .iter()
                .zip(&REGS[i])
                .map(|(n, v)| format!("{n}={:#x}", v.load(Relaxed)))
                .collect();
            tracing::warn!(
                after = name,
                times = COUNTS[i].load(Relaxed),
                before_bytes = code(rip - 160, 160),
                after_bytes = code(rip, 48),
                regs = regs.join(" "),
                "clock writer: a write of the minute"
            );
        }
        // Return addresses into the title on that stack, with the code before
        // each (the call and what set up its arguments).
        for (k, v) in STACK.iter().enumerate() {
            let v = v.load(Relaxed) as usize;
            if v > base + 0x1000 && v < base + size && k < 96 {
                tracing::warn!(
                    slot = format_args!("rsp+{:#x}", k * 8),
                    to = format_args!("title+{:#x}", v - base),
                    before_bytes = code(v - 200, 200),
                    "clock writer: a title address on the stack"
                );
            }
        }
        let words: Vec<String> = STACK.iter().map(|v| format!("{:x}", v.load(Relaxed))).collect();
        tracing::warn!(stack = words.join(" "), "clock writer: the stack");
    }
}

/// `VICTORY_CLOCK_SCAN=1`: finds dwords of the title's image that count
/// like a clock's minutes.
#[cfg(all(windows, feature = "diagnostics"))]
pub(crate) mod scan {
    use std::collections::BTreeMap;
    use std::sync::atomic::Ordering::Relaxed;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    use super::IMAGE;

    pub(crate) fn bytes(at: usize, len: usize) -> Vec<u8> {
        let mut out = vec![0u8; len];
        // Page by page: one page that cannot be read leaves zeros.
        for start in (0..len).step_by(4096) {
            let n = 4096.min(len - start);
            let mut done = 0usize;
            // SAFETY: a read of our own process that fails rather than faults.
            unsafe {
                ReadProcessMemory(GetCurrentProcess(), (at + start) as _, out[start..].as_mut_ptr().cast(), n, &mut done)
            };
        }
        out
    }

    /// The writable sections of the image: (offset, length).
    pub(crate) fn sections(base: usize) -> Vec<(usize, usize)> {
        let head = bytes(base, 4096);
        let word = |at: usize| u32::from_le_bytes(head[at..at + 4].try_into().unwrap_or([0; 4])) as usize;
        let half = |at: usize| u16::from_le_bytes(head[at..at + 2].try_into().unwrap_or([0; 2])) as usize;
        let nt = word(0x3c);
        if nt + 24 > head.len() {
            return Vec::new();
        }
        let count = half(nt + 6);
        let first = nt + 24 + half(nt + 20);
        (0..count)
            .filter_map(|i| {
                let s = first + i * 40;
                (s + 40 <= head.len()).then(|| (word(s + 12), word(s + 8), word(s + 36)))
            })
            .filter(|&(_, _, flags)| flags & 0x8000_0000 != 0)
            .map(|(at, len, _)| (at, len))
            .collect()
    }

    /// `VICTORY_CLOCK_SCAN=2`: the block [`super::FOUND`] names is the
    /// title's copy, made again every frame (a time written there is gone
    /// at once). This looks for what it is made from: dwords and floats of
    /// the writable image that hold the same time in another unit (seconds
    /// or milliseconds of the day, minutes of the day, hours as a float,
    /// seconds since 1970), at two moments 20 s apart.
    pub(super) fn source() {
        let wait = std::env::var("VICTORY_CLOCK_SCAN_AFTER").ok().and_then(|v| v.parse().ok()).unwrap_or(110);
        std::thread::sleep(Duration::from_secs(wait));
        let base = IMAGE[0].load(Relaxed);
        let parts = sections(base);
        let block = |b: &[u8]| -> Option<[u32; 7]> {
            let at = super::FOUND.1 - 20;
            let (start, len) = parts.iter().copied().find(|&(s, l)| at >= s && at + 28 <= s + l)?;
            let _ = len;
            let o = at - start;
            let mut out = [0u32; 7];
            for (i, v) in out.iter_mut().enumerate() {
                *v = u32::from_le_bytes(b[o + 4 * i..o + 4 * i + 4].try_into().ok()?);
            }
            Some(out)
        };
        // (Each snapshot reads the block from the same bytes.)
        let snapshot = || -> Vec<Vec<u8>> { parts.iter().map(|&(at, len)| bytes(base + at, len)).collect() };
        let first = snapshot();
        let main = parts.iter().position(|&(s, l)| super::FOUND.1 >= s && super::FOUND.1 < s + l);
        let Some(t0) = main.and_then(|i| block(&first[i])) else {
            tracing::warn!("clock scan 2: the time block is not there");
            return;
        };
        std::thread::sleep(Duration::from_secs(20));
        let second = snapshot();
        let Some(t1) = main.and_then(|i| block(&second[i])) else { return };
        tracing::warn!(?t0, ?t1, "clock scan 2: weekday, day, month, year, hour, minute, then the next dword");
        // What each unit should read at a moment of the block: (low, high).
        let minutes = |t: &[u32; 7]| t[4] * 60 + t[5];
        let unix = |t: &[u32; 7]| {
            // Days from 1970-01-01 to the block's date (month counted from 0 or
            // 1: both are tried by the width of the window).
            let (y, m, d) = (t[3] as i64, t[2] as i64, t[1] as i64);
            let days = |y: i64, m: i64, d: i64| {
                let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
                let era = y.div_euclid(400);
                let yoe = y - era * 400;
                let doy = (153 * m + 2) / 5 + d - 1;
                let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
                era * 146_097 + doe - 719_468
            };
            let day = days(y, m + 1, d).min(days(y, m, d).max(0));
            (day * 86_400 + i64::from(minutes(t)) * 60) as u64
        };
        let mut found = 0;
        for (p, (&(at, _), (a, b))) in parts.iter().zip(first.iter().zip(&second)).enumerate() {
            let _ = p;
            for i in 0..a.len() / 4 {
                let ua = u32::from_le_bytes(a[4 * i..4 * i + 4].try_into().unwrap_or([0; 4]));
                let ub = u32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap_or([0; 4]));
                if ua == ub {
                    continue;
                }
                let fa = f32::from_bits(ua) as f64;
                let fb = f32::from_bits(ub) as f64;
                let (ma, mb) = (f64::from(minutes(&t0)), f64::from(minutes(&t1)));
                let near = |x: f64, y: f64, slack: f64| (x - y).abs() <= slack;
                let kind = if near(ua as f64, ma * 60.0 + 30.0, 31.0) && near(ub as f64, mb * 60.0 + 30.0, 31.0) {
                    "u32 seconds of the day"
                } else if near(ua as f64, ma * 60_000.0 + 30_000.0, 31_000.0)
                    && near(ub as f64, mb * 60_000.0 + 30_000.0, 31_000.0)
                {
                    "u32 milliseconds of the day"
                } else if ua == minutes(&t0) && ub == minutes(&t1) {
                    "u32 minutes of the day"
                } else if fa.is_finite() && near(fa, ma / 60.0, 0.02) && near(fb, mb / 60.0, 0.02) {
                    "f32 hours"
                } else if fa.is_finite() && near(fa, ma, 1.0) && near(fb, mb, 1.0) {
                    "f32 minutes of the day"
                } else if fa.is_finite() && near(fa, ma * 60.0 + 30.0, 31.0) && near(fb, mb * 60.0 + 30.0, 31.0) {
                    "f32 seconds of the day"
                } else if fa.is_finite() && near(fa, ma / 1440.0, 0.001) && near(fb, mb / 1440.0, 0.001) {
                    "f32 fraction of the day"
                } else if i + 1 < a.len() / 4 && {
                    let wa = u64::from_le_bytes(a[4 * i..4 * i + 8].try_into().unwrap_or([0; 8]));
                    let wb = u64::from_le_bytes(b[4 * i..4 * i + 8].try_into().unwrap_or([0; 8]));
                    near(wa as f64, unix(&t0) as f64 + 30.0, 86_400.0 + 31.0)
                        && near(wb as f64, unix(&t1) as f64 + 30.0, 86_400.0 + 31.0)
                } {
                    "u64 seconds since 1970"
                } else {
                    continue;
                };
                tracing::warn!(offset = format_args!("{:#x}", at + 4 * i), kind, ua, ub, "clock scan 2: the time in another unit");
                found += 1;
                if found > 80 {
                    return;
                }
            }
        }
        tracing::warn!(found, "clock scan 2: done");
    }

    fn dwords(b: &[u8]) -> impl Iterator<Item = u32> + '_ {
        b.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
    }

    pub(super) fn run() {
        let wait = std::env::var("VICTORY_CLOCK_SCAN_AFTER").ok().and_then(|v| v.parse().ok()).unwrap_or(100);
        std::thread::sleep(Duration::from_secs(wait));
        let base = IMAGE[0].load(Relaxed);
        let parts = sections(base);
        tracing::warn!(?parts, "clock scan: writable sections of the image");
        // Dwords below 60 that changed within ten seconds.
        let first: Vec<Vec<u8>> = parts.iter().map(|&(at, len)| bytes(base + at, len)).collect();
        std::thread::sleep(Duration::from_secs(10));
        let mut watched: BTreeMap<usize, Vec<(u32, u32)>> = BTreeMap::new();
        for (&(at, len), old) in parts.iter().zip(&first) {
            let new = bytes(base + at, len);
            for (i, (a, b)) in dwords(old).zip(dwords(&new)).enumerate() {
                if a != b && a < 60 && b < 60 {
                    watched.insert(at + 4 * i, vec![(0, b)]);
                }
            }
        }
        tracing::warn!(candidates = watched.len(), "clock scan: dwords below 60 that changed in 10 s");
        if watched.len() > 200_000 {
            return;
        }
        // Their values for four minutes, every 100 ms.
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(240) {
            std::thread::sleep(Duration::from_millis(100));
            let ms = began.elapsed().as_millis() as u32;
            for (&at, seen) in watched.iter_mut() {
                let mut v = [0u8; 4];
                let mut done = 0usize;
                // SAFETY: as in `bytes`.
                unsafe { ReadProcessMemory(GetCurrentProcess(), (base + at) as _, v.as_mut_ptr().cast(), 4, &mut done) };
                let v = u32::from_le_bytes(v);
                if seen.last().is_some_and(|&(_, last)| last != v) {
                    seen.push((ms, v));
                }
            }
        }
        // Minute-like: every change +1 (59 to 0 too), at least four.
        let mut found = 0;
        for (&at, seen) in &watched {
            let steps = &seen[1..];
            if steps.len() < 4 || steps.len() > 400 {
                continue;
            }
            let counts = seen.windows(2).skip(1).all(|w| w[1].1 == (w[0].1 + 1) % 60);
            if !counts {
                continue;
            }
            let period = (steps[steps.len() - 1].0 - steps[0].0) / (steps.len() as u32 - 1).max(1);
            let near: Vec<String> = (at.saturating_sub(32)..at + 36)
                .step_by(4)
                .map(|n| {
                    let mut v = [0u8; 4];
                    let mut done = 0usize;
                    // SAFETY: as in `bytes`.
                    unsafe {
                        ReadProcessMemory(GetCurrentProcess(), (base + n) as _, v.as_mut_ptr().cast(), 4, &mut done)
                    };
                    format!("{:+}:{}", n as isize - at as isize, u32::from_le_bytes(v))
                })
                .collect();
            tracing::warn!(
                offset = format_args!("{at:#x}"),
                changes = steps.len(),
                period_ms = period,
                last = seen[seen.len() - 1].1,
                near = near.join(" "),
                "clock scan: a dword that counts like minutes"
            );
            found += 1;
            if found > 60 {
                break;
            }
        }
        tracing::warn!(found, "clock scan: done");
    }
}
