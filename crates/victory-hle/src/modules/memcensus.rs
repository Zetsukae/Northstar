//! The census of the title's memory (`VICTORY_MEMORY_CENSUS=1`, off): every
//! reservation the title makes, the parts it commits inside them and the
//! physical pages mapped into them, each with the protection the title asked
//! for, which says how each processor reaches it (the GDK's graphics memory
//! overview: write-combined "garlic" memory the CPU writes and does not read,
//! coherent "onion" memory made for the CPU to read the GPU's results, and so
//! on). A line a minute lists them, largest first.
//!
//! What it is for: the rewrite's route 2 (`notes/Rewrite.md`) places each
//! region where its use says it belongs (the card's memory mapped for the
//! CPU, a mirror on the card, the title's pages opened in place); this finds
//! the regions in our own runs.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, OnceLock};

/// The 64 KiB page mappings are counted in.
const PAGE: usize = 64 << 10;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_MEMORY_CENSUS").is_some_and(|v| v == "1"))
}

struct Reservation {
    size: usize,
    protect: u32,
    kind: u32,
    flags: u64,
    /// Bytes committed inside it by later calls at an address, by protection.
    committed: BTreeMap<u32, usize>,
    /// Mapping calls that touched it.
    maps: u64,
}

#[derive(Default)]
struct Census {
    reservations: BTreeMap<usize, Reservation>,
    /// Committed at an address inside no known reservation: by protection.
    loose: BTreeMap<u32, usize>,
    /// 64 KiB pages mapped now.
    mapped: BTreeSet<usize>,
}

static CENSUS: Mutex<Option<Census>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Census) -> R) -> R {
    let mut c = CENSUS.lock().unwrap_or_else(|e| e.into_inner());
    f(c.get_or_insert_with(Default::default))
}

/// The reservation that holds `at`, if any.
fn holder(c: &mut Census, at: usize) -> Option<(&usize, &mut Reservation)> {
    c.reservations.range_mut(..=at).next_back().filter(|(base, r)| at < **base + r.size)
}

/// `XMemVirtualAlloc` gave `at` for `size` bytes: a reservation of its own
/// (`placed`: the title named no address), or a commit at an address.
pub(crate) fn allocated(at: usize, size: usize, kind: u32, flags: u64, protect: u32, placed: bool) {
    if !on() || at == 0 {
        return;
    }
    start_lines();
    with(|c| {
        if !placed {
            match holder(c, at) {
                Some((_, r)) => *r.committed.entry(protect).or_default() += size,
                None => *c.loose.entry(protect).or_default() += size,
            }
            return;
        }
        let committed = if kind & 0x1000 != 0 { [(protect, size)].into_iter().collect() } else { BTreeMap::new() };
        c.reservations.insert(at, Reservation { size, protect, kind, flags, committed, maps: 0 });
    });
}

/// Physical pages were mapped at `[at, at + len)` (`mapped`), or taken away.
pub(crate) fn mapping(at: usize, len: usize, mapped: bool) {
    if !on() || len == 0 {
        return;
    }
    with(|c| {
        if let Some((_, r)) = holder(c, at) {
            r.maps += 1;
        }
        for page in (at / PAGE)..(at + len).div_ceil(PAGE) {
            if mapped {
                c.mapped.insert(page);
            } else {
                c.mapped.remove(&page);
            }
        }
    });
}

/// How each processor reaches memory of this protection (the GDK's names).
pub(crate) fn class(protect: u32) -> String {
    let cpu = match protect & 0xff {
        0x01 => "cpu none",
        0x02 => "cpu read",
        0x04 => "cpu rw",
        0x10 | 0x20 | 0x40 => "cpu exec",
        _ => "cpu ?",
    };
    let cache = match protect & 0x600 {
        0x400 => " write-combined",
        0x200 => " uncached",
        _ => " cached",
    };
    let gpu = match protect & 0x1_f800 {
        0 => " gpu -",
        0x800 => " gpu none",
        0x1000 => " gpu read",
        0x2000 => " gpu rw",
        0x4000 | 0x8000 | 0x1_0000 => " gpu exec",
        _ => " gpu ?",
    };
    let coherent = if protect & 0x2_0000 != 0 { " coherent" } else { "" };
    let nocache = if protect & 0x4_0000 != 0 { " gpu-uncached" } else { "" };
    format!("{cpu}{cache}{gpu}{coherent}{nocache}")
}

fn start_lines() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = std::thread::Builder::new().name("victory-memory-census".into()).spawn(|| {
            loop {
                std::thread::sleep(std::time::Duration::from_secs(60));
                line();
            }
        });
    });
}

/// The census, largest reservation first.
pub(crate) fn line() {
    let mb = |b: usize| b as f64 / (1u64 << 20) as f64;
    let text = with(|c| {
        let mut out = Vec::new();
        let mut list: Vec<(&usize, &Reservation)> = c.reservations.iter().collect();
        list.sort_by_key(|(_, r)| std::cmp::Reverse(r.size));
        for (&base, r) in list {
            let first = base / PAGE;
            let last = (base + r.size).div_ceil(PAGE);
            let mapped = c.mapped.range(first..last).count() * PAGE;
            let committed: Vec<String> =
                r.committed.iter().map(|(p, b)| format!("{:.0} MB {} ({p:#x})", mb(*b), class(*p))).collect();
            out.push(format!(
                "  {base:#x}+{:.0} MB: {} ({:#x}), kind {:#x}, flags {:#x}; committed {}; mapped now {:.0} MB in {} calls",
                mb(r.size),
                class(r.protect),
                r.protect,
                r.kind,
                r.flags,
                if committed.is_empty() { "none".to_string() } else { committed.join(", ") },
                mb(mapped),
                r.maps
            ));
        }
        for (p, b) in &c.loose {
            out.push(format!("  outside reservations: {:.0} MB {} ({p:#x})", mb(*b), class(*p)));
        }
        out
    });
    tracing::info!("memory census (VICTORY_MEMORY_CENSUS=1): {} reservations\n{}", text.len(), text.join("\n"));
}

#[cfg(test)]
mod tests {
    #[test]
    fn protections_read_as_the_gdk_names_them() {
        assert_eq!(super::class(0x2404), "cpu rw write-combined gpu rw");
        assert_eq!(super::class(0x22004), "cpu rw cached gpu rw coherent");
        assert_eq!(super::class(0x4), "cpu rw cached gpu -");
        assert_eq!(super::class(0x801), "cpu none cached gpu none");
        assert_eq!(super::class(0x42404), "cpu rw write-combined gpu rw gpu-uncached");
    }
}
