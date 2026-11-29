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

/// Told by the launcher once the title's image is mapped.
pub fn title_image(base: usize, size: usize) {
    IMAGE[0].store(base, Relaxed);
    IMAGE[1].store(size, Relaxed);
    #[cfg(all(windows, feature = "diagnostics"))]
    if std::env::var_os("VICTORY_CLOCK_SCAN").is_some_and(|v| v == "1") {
        let _ = std::thread::Builder::new().name("northstar-clock-scan".into()).spawn(scan::run);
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

/// Where the clock scan found the hour and the minute in this build of
/// the title (2026-11-29): a block of the game's date and time, weekday,
/// day, month, year, hour, minute (the year 2019 four bytes before the
/// hour). Used only while the year is where it should be
/// ([`addresses`]), so that another build's image is left alone.
const FOUND: (usize, usize) = (0x74df898, 0x74df89c);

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
    write(m, minute) && write(h, hour)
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

/// `VICTORY_CLOCK_SCAN=1`: finds dwords of the title's image that count
/// like a clock's minutes.
#[cfg(all(windows, feature = "diagnostics"))]
mod scan {
    use std::collections::BTreeMap;
    use std::sync::atomic::Ordering::Relaxed;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    use super::IMAGE;

    fn bytes(at: usize, len: usize) -> Vec<u8> {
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
    fn sections(base: usize) -> Vec<(usize, usize)> {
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
