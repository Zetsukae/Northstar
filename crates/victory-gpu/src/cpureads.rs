//! `VICTORY_CPU_READS=1` (a measurement, off): which regions of title memory
//! the CPU touches, and of those it can tell, which it reads without writing
//! (route 2 of the rewrite, `notes/Rewrite.md`). Memory the CPU reads cannot
//! live in the card's memory mapped through resizable BAR: a CPU read from
//! there costs about a thousand times a read of PC memory.
//!
//! Nothing is guarded: guard flags on sampled pages crashed the title (they
//! meet the layer's own write guards and patched stores). Instead, each
//! second a few 4 KiB pages are picked at random in each region the HLE side
//! names ([`region`]), committed ones only, and taken out of the process's
//! working set (`VirtualUnlock` on a page that is not locked does that); a
//! second later `QueryWorkingSetEx` says which came back, which only a touch
//! does (the CPU's, the kernel's I/O, or our own copies). Where the region
//! is watched for writes (committed memory the title asked for with no
//! address), a page not yet written since the layer last reset its write
//! watch says whether the touch wrote it: touched and not written is a read.
//!
//! A line a minute gives each region's shares since the start.

use std::sync::{Mutex, OnceLock};

const PAGE: usize = 4096;
/// Pages sampled per region each second.
const SAMPLES: usize = 64;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_CPU_READS").is_some_and(|v| v == "1"))
}

struct Region {
    base: usize,
    size: usize,
    what: String,
    /// Sampled; came back (touched); of the pages whose writes are watched:
    /// sampled, touched, written; of the touched pages, those whose bytes
    /// changed in the second and those whose bytes did not (a read, or a
    /// write of the same values).
    counts: [u64; 7],
}

static REGIONS: Mutex<Vec<Region>> = Mutex::new(Vec::new());

fn regions() -> std::sync::MutexGuard<'static, Vec<Region>> {
    REGIONS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The title made a reservation (or committed memory at an address of its
/// choosing) of `size` bytes at `base`; `what` says its protection.
pub fn region(base: usize, size: usize, what: String) {
    if !on() || size < 16 * PAGE {
        return;
    }
    {
        let mut r = regions();
        if r.iter().any(|x| x.base == base) {
            return;
        }
        r.push(Region { base, size, what, counts: [0; 7] });
    }
    start();
}

/// The kernel is about to write `[at, at + len)`: nothing to do in this
/// version (pages are not guarded).
pub(crate) fn kernel(_at: usize, _len: usize) {}

fn start() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = std::thread::Builder::new().name("victory-cpu-reads".into()).spawn(|| {
            // Not while the title loads.
            std::thread::sleep(std::time::Duration::from_secs(
                std::env::var("VICTORY_CPU_READS_AFTER_S").ok().and_then(|v| v.parse().ok()).unwrap_or(90),
            ));
            tracing::info!("VICTORY_CPU_READS: pages of title memory are sampled out of the working set to see what the CPU touches");
            let mut seed = 0x9e37_79b9_7f4a_7c15u64;
            let mut seconds = 0u64;
            loop {
                let picked = pick(&mut seed);
                std::thread::sleep(std::time::Duration::from_secs(1));
                look(&picked);
                seconds += 1;
                if seconds.is_multiple_of(60) {
                    line();
                }
            }
        });
    });
}

fn next(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

/// A sampled page: its address, its region, whether its writes are watched,
/// its bytes when picked.
type Picked = Vec<(usize, usize, bool, Box<[u8; PAGE]>)>;

fn pick(seed: &mut u64) -> Picked {
    use windows_sys::Win32::System::Memory::{
        GetWriteWatch, MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, VirtualQuery, VirtualUnlock,
    };
    let spans: Vec<(usize, usize)> = regions().iter().map(|r| (r.base, r.size)).collect();
    let mut picked = Vec::new();
    for (index, (base, size)) in spans.into_iter().enumerate() {
        let pages = size / PAGE;
        let (mut tries, mut got) = (0, 0);
        while got < SAMPLES && tries < SAMPLES * 8 {
            tries += 1;
            let at = base + (next(seed) as usize % pages) * PAGE;
            let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
            // SAFETY: a query of our own process.
            if unsafe { VirtualQuery(at as *const _, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
                continue;
            }
            if info.State != MEM_COMMIT || info.Protect == 0 || info.Protect == PAGE_NOACCESS || info.Protect & PAGE_GUARD != 0 {
                continue;
            }
            // The write watch of the page, read and never reset (the layer's
            // own tracking reads it): a page not written since its last
            // reset can tell a write in the next second; one already written
            // cannot, and counts as not watched. An error says it has none.
            let mut found = [0usize; 1];
            let (mut count, mut granularity) = (1usize, 0u32);
            // SAFETY: a query of our own process into a buffer of one entry.
            let watched = unsafe { GetWriteWatch(0, at as *const _, PAGE, found.as_mut_ptr().cast(), &mut count, &mut granularity) } == 0
                && count == 0;
            // Its bytes now, read before it leaves the working set (the
            // read brings it in).
            let mut bytes = Box::new([0u8; PAGE]);
            if !crate::host::read_into(at as *const u8, &mut bytes[..]) {
                continue;
            }
            // Out of the working set (the call "fails" on an unlocked page and
            // removes it all the same).
            // SAFETY: a committed page of ours.
            unsafe { VirtualUnlock(at as *const _, PAGE) };
            picked.push((at, index, watched, bytes));
            got += 1;
        }
    }
    picked
}

fn look(picked: &Picked) {
    use windows_sys::Win32::System::Memory::GetWriteWatch;
    use windows_sys::Win32::System::ProcessStatus::{K32QueryWorkingSetEx, PSAPI_WORKING_SET_EX_INFORMATION};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    if picked.is_empty() {
        return;
    }
    let mut infos: Vec<PSAPI_WORKING_SET_EX_INFORMATION> = picked
        .iter()
        // SAFETY: a plain union of flags, zero is a valid value.
        .map(|&(at, _, _, _)| PSAPI_WORKING_SET_EX_INFORMATION { VirtualAddress: at as *mut _, VirtualAttributes: unsafe { std::mem::zeroed() } })
        .collect();
    // SAFETY: a query of our own process into a buffer of its size.
    let ok = unsafe {
        K32QueryWorkingSetEx(
            GetCurrentProcess(),
            infos.as_mut_ptr().cast(),
            (infos.len() * size_of::<PSAPI_WORKING_SET_EX_INFORMATION>()) as u32,
        )
    } != 0;
    if !ok {
        return;
    }
    let mut r = regions();
    let mut now = Box::new([0u8; PAGE]);
    for ((at, index, watched, then), info) in picked.iter().zip(&infos) {
        let (at, index, watched) = (*at, *index, *watched);
        // SAFETY: the union's flags word.
        let touched = unsafe { info.VirtualAttributes.Flags } & 1 != 0;
        let c = &mut r[index].counts;
        c[0] += 1;
        c[1] += u64::from(touched);
        // (Read after the working set was asked: this read brings it in.)
        if touched && crate::host::read_into(at as *const u8, &mut now[..]) {
            if now[..] == then[..] {
                c[6] += 1;
            } else {
                c[5] += 1;
            }
        }
        if watched {
            let mut found = [0usize; 1];
            let (mut count, mut granularity) = (1usize, 0u32);
            // SAFETY: as in `pick`.
            let asked = unsafe { GetWriteWatch(0, at as *const _, PAGE, found.as_mut_ptr().cast(), &mut count, &mut granularity) } == 0;
            if asked {
                c[2] += 1;
                c[3] += u64::from(touched);
                c[4] += u64::from(count > 0);
            }
        }
    }
}

/// Each region's shares since the start.
fn line() {
    let lines: Vec<String> = {
        let r = regions();
        let mut list: Vec<&Region> = r.iter().collect();
        list.sort_by_key(|x| std::cmp::Reverse(x.size));
        list.iter()
            .map(|x| {
                let [sampled, touched, watched, w_touched, written, changed, same] = x.counts;
                let pct = |n: u64, of: u64| if of == 0 { 0.0 } else { 100.0 * n as f64 / of as f64 };
                let reads = if watched == 0 {
                    "writes not watched".to_string()
                } else {
                    format!(
                        "of {watched} watched: written {:.1}%, touched without a write (read) {:.1}%",
                        pct(written, watched),
                        pct(w_touched.saturating_sub(written), watched)
                    )
                };
                format!(
                    "  {:#x}+{} MB ({}): {sampled} pages sampled, touched within a second {:.1}% (bytes changed {:.1}%,                      unchanged: read {:.1}%); {reads}",
                    x.base,
                    x.size >> 20,
                    x.what,
                    pct(touched, sampled),
                    pct(changed, sampled),
                    pct(same, sampled)
                )
            })
            .collect()
    };
    tracing::info!("what the CPU touches, by region (VICTORY_CPU_READS=1)\n{}", lines.join("\n"));
}
