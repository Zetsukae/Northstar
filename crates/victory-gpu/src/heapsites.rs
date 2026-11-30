//! Diagnostics: who holds our small heap blocks. `VICTORY_HEAP_SITES=<file>`:
//! one small allocation (under 4 KiB) in [`EVERY`] is followed from the
//! allocator ([`crate::copystat`]'s `Counting`): the call stack that made it
//! is kept as a site, and the block counts at that site until it is freed.
//! At each memory line the sites holding the most live sampled blocks are
//! written to the file (`victory.exe+<rva>` frames, innermost first), to say
//! which code keeps the millions of small blocks a long run piles up (3.0
//! million, 3.2 GB, in the owner's 6-minute drive of 2026-11-30).
//!
//! Called from inside the global allocator: nothing here allocates. The
//! tables are fixed and static; a full table drops samples.

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering::Relaxed};

/// One small allocation in this many is followed.
const EVERY: u64 = 256;
/// Frames kept per site.
const FRAMES: usize = 10;
/// Frames skipped at the top: this module and the allocator.
const SKIP: u32 = 3;
const SITES: usize = 1 << 13;
const LIVE: usize = 1 << 20;
/// A freed live entry (the probe goes on past it).
const GONE: usize = 1;

struct Site {
    hash: AtomicU64,
    frames: [AtomicU64; FRAMES],
    blocks: AtomicU64,
    bytes: AtomicU64,
    made: AtomicU64,
}

static TABLE: [Site; SITES] = [const {
    Site {
        hash: AtomicU64::new(0),
        frames: [const { AtomicU64::new(0) }; FRAMES],
        blocks: AtomicU64::new(0),
        bytes: AtomicU64::new(0),
        made: AtomicU64::new(0),
    }
}; SITES];

/// Live sampled blocks: address (0 empty, [`GONE`] freed), site, size.
static AT: [AtomicUsize; LIVE] = [const { AtomicUsize::new(0) }; LIVE];
static SITE_OF: [AtomicU32; LIVE] = [const { AtomicU32::new(0) }; LIVE];
static SIZE_OF: [AtomicU32; LIVE] = [const { AtomicU32::new(0) }; LIVE];

static COUNT: AtomicU64 = AtomicU64::new(0);
static DROPPED: AtomicU64 = AtomicU64::new(0);
/// 0 not asked yet, 1 being asked, 2 on, 3 off.
static STATE: AtomicU8 = AtomicU8::new(0);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetEnvironmentVariableW(name: *const u16, buffer: *mut u16, size: u32) -> u32;
}

fn on() -> bool {
    match STATE.load(Relaxed) {
        2 => true,
        0 => {
            if STATE.compare_exchange(0, 1, Relaxed, Relaxed).is_err() {
                return false;
            }
            let name: [u16; 19] = {
                let mut n = [0u16; 19];
                for (i, b) in b"VICTORY_HEAP_SITES".iter().enumerate() {
                    n[i] = u16::from(*b);
                }
                n
            };
            let mut buffer = [0u16; 8];
            // SAFETY: a NUL-terminated name and a buffer of its stated size.
            let len = unsafe { GetEnvironmentVariableW(name.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32) };
            STATE.store(if len > 0 { 2 } else { 3 }, Relaxed);
            false
        }
        _ => false,
    }
}

fn mix(mut x: u64) -> u64 {
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    x
}

/// A block of `size` bytes was made at `at`.
pub(crate) fn made(at: *mut u8, size: usize) {
    if size >= 4096 || !COUNT.fetch_add(1, Relaxed).is_multiple_of(EVERY) || !on() {
        return;
    }
    let mut frames = [std::ptr::null_mut::<core::ffi::c_void>(); FRAMES];
    // SAFETY: a buffer of `FRAMES` frames; this thread's own stack.
    let got = unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace(SKIP, FRAMES as u32, frames.as_mut_ptr(), std::ptr::null_mut())
    } as usize;
    let hash = frames[..got].iter().fold(0x9e37_79b9_7f4a_7c15u64, |h, f| mix(h ^ *f as u64)) | 1;
    // The site: found or claimed.
    let mut s = (hash as usize) & (SITES - 1);
    let mut site = None;
    for _ in 0..64 {
        let t = &TABLE[s];
        match t.hash.compare_exchange(0, hash, Relaxed, Relaxed) {
            Ok(_) => {
                for (k, f) in frames[..got].iter().enumerate() {
                    t.frames[k].store(*f as u64, Relaxed);
                }
                site = Some(s);
                break;
            }
            Err(h) if h == hash => {
                site = Some(s);
                break;
            }
            Err(_) => s = (s + 1) & (SITES - 1),
        }
    }
    let Some(site) = site else {
        DROPPED.fetch_add(1, Relaxed);
        return;
    };
    // The block, until freed.
    let mut i = mix(at as u64) as usize & (LIVE - 1);
    for _ in 0..64 {
        let slot = &AT[i];
        let now = slot.load(Relaxed);
        if (now == 0 || now == GONE) && slot.compare_exchange(now, at as usize, Relaxed, Relaxed).is_ok() {
            SITE_OF[i].store(site as u32, Relaxed);
            SIZE_OF[i].store(size as u32, Relaxed);
            let t = &TABLE[site];
            t.blocks.fetch_add(1, Relaxed);
            t.bytes.fetch_add(size as u64, Relaxed);
            t.made.fetch_add(1, Relaxed);
            return;
        }
        i = (i + 1) & (LIVE - 1);
    }
    DROPPED.fetch_add(1, Relaxed);
}

/// The block at `at` was freed.
pub(crate) fn freed(at: *mut u8) {
    if STATE.load(Relaxed) != 2 {
        return;
    }
    let mut i = mix(at as u64) as usize & (LIVE - 1);
    for _ in 0..64 {
        let now = AT[i].load(Relaxed);
        if now == 0 {
            return;
        }
        if now == at as usize && AT[i].compare_exchange(now, GONE, Relaxed, Relaxed).is_ok() {
            let t = &TABLE[SITE_OF[i].load(Relaxed) as usize];
            t.blocks.fetch_sub(1, Relaxed);
            t.bytes.fetch_sub(u64::from(SIZE_OF[i].load(Relaxed)), Relaxed);
            return;
        }
        i = (i + 1) & (LIVE - 1);
    }
}

/// Writes the sites holding the most live sampled blocks to the file
/// `VICTORY_HEAP_SITES` names (outside the allocator: this may allocate).
pub(crate) fn write() {
    if STATE.load(Relaxed) != 2 {
        return;
    }
    let Some(file) = std::env::var_os("VICTORY_HEAP_SITES") else { return };
    let base = {
        // SAFETY: the module of this process's executable.
        unsafe { windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null()) as u64 }
    };
    let mut sites: Vec<(u64, u64, u64, usize)> = (0..SITES)
        .filter(|&s| TABLE[s].hash.load(Relaxed) != 0)
        .map(|s| (TABLE[s].blocks.load(Relaxed), TABLE[s].bytes.load(Relaxed), TABLE[s].made.load(Relaxed), s))
        .collect();
    sites.sort_unstable_by_key(|s| std::cmp::Reverse(s.0));
    let mut text = format!(
        "sampled one in {EVERY} small blocks; {} sites; {} samples dropped; live blocks x{EVERY} for an estimate\n",
        sites.len(),
        DROPPED.load(Relaxed)
    );
    for (blocks, bytes, made, s) in sites.iter().take(40) {
        let frames: Vec<String> = TABLE[*s]
            .frames
            .iter()
            .map(|f| f.load(Relaxed))
            .take_while(|&f| f != 0)
            .map(|f| if f >= base && f - base < 0x1000_0000 { format!("victory.exe+{:#x}", f - base) } else { format!("{f:#x}") })
            .collect();
        text.push_str(&format!("{blocks} live ({bytes} bytes; {made} made) {}\n", frames.join(";")));
    }
    let _ = std::fs::write(file, text);
}
