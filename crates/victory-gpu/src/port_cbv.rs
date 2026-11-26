//! Renderer port #5: the title's constant buffers read by the card where the
//! title has them (`VICTORY_PORT_CBV=1`, off by default; read in [`on`]).
//!
//! What the console allows: a constant buffer anywhere on 16 bytes. What
//! D3D12 asks: a constant buffer view on 256. So the layer made every
//! constant buffer a draw's tables name afresh at each submission: a copy of
//! its bytes (out of title memory, on the CPU) into upload memory of its own
//! on 256, and a view of that ([`crate::draw`]'s tables, `defer_constants`):
//! ~23,000 a frame of the city, ~9 MB, and as many steps of the submitting
//! thread. With renderer port 1 (`VICTORY_PORT_CONSTANTS=1`) the memory they
//! are copied out of is the card's to read in place already.
//!
//! What is done here instead: shaders are translated to read constant buffers
//! as raw bytes (`victory_shader::emit::constants_raw`): a table's through
//! the raw twin of its slot, a root one as a root SRV. A raw view starts on 16
//! bytes, a root SRV on 4. So a constant buffer of a table in title memory in
//! place is a raw view of the title's bytes, made in the twin of its slot,
//! and nothing is copied or done at submission; a root one is bound at its
//! address as root SRVs are. Constant buffers anywhere else are copied as
//! before (the twin of their slot is a raw view of the copy, as it was).
//! The twin of a title slot that holds a constant buffer view is a raw view
//! of its bytes too (it was a constant buffer view: a raw read through one
//! on AMD has no end).
//!
//! What it assumes: what the card reads of a constant buffer at a draw is
//! what the title's CPU wrote before it submitted, as for every other title
//! buffer in place (renderer port 1): before, the copy at submission was
//! taken then whatever the title wrote after. The title writes its constants
//! into a ring it waits on its fences for.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Whether renderer port #5 is on: the shaders' side
/// (`victory_shader::emit::constants_raw`) and the host's views follow the
/// same switch.
pub(crate) fn on() -> bool {
    victory_shader::emit::constants_raw()
}

/// Whether a table's constant buffer in title memory in place is given to the
/// card where it is (on with the port; `VICTORY_PORT_CBV_PLACE=0`: copied as
/// before, and read through the raw twin all the same). With
/// `VICTORY_AB=<s>,VICTORY_PORT_CBV_PLACE` (diagnostics builds) on and off
/// while the title runs: both sides measured in one run.
pub(crate) fn in_place_on() -> bool {
    on() && crate::toggled!("VICTORY_PORT_CBV_PLACE")
}

/// Since the last line: tables' constant buffers given in place, their bytes;
/// copied as before because not in place, because not on 16 bytes; title
/// slots' constant buffers whose twin is a raw view; copied because hot.
static STATS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

/// Whether constant buffers the title rewrites where they are are copied at
/// submission all the same (`VICTORY_PORT_CBV_HOT=0`: all read in place).
///
/// What the port assumes does not hold for all of them: the title keeps
/// some at the same address and writes them again every frame (the camera,
/// last frame's camera, the jitter the temporal passes undo) while the card
/// may still read the frame before. Read in place, those mix two frames:
/// characters drawn faded and trailing (ghosts) where the temporal passes
/// blend frames they cannot line up (user report, 2026-11-26: with
/// `VICTORY_AB=15,VICTORY_PORT_CBV_PLACE` the ghosts came and went with the
/// phases). The others come from the title's rings, at a new address each
/// frame, or never change.
fn hot_on() -> bool {
    crate::toggled!("VICTORY_PORT_CBV_HOT")
}

/// Constant buffers by address: the frame each was last bound in and a hash
/// of its bytes then; and the addresses found rewritten (hot).
struct Seen {
    last: std::collections::HashMap<u64, (u64, u64)>,
    hot: std::collections::HashSet<u64>,
    swept: u64,
}

const SHARDS: usize = 16;
static SEEN: [std::sync::Mutex<Option<Seen>>; SHARDS] = [const { std::sync::Mutex::new(None) }; SHARDS];

fn hash(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for word in bytes.chunks(8) {
        let mut w = [0u8; 8];
        w[..word.len()].copy_from_slice(word);
        h = (h ^ u64::from_le_bytes(w)).wrapping_mul(0x0100_0000_01b3).rotate_left(27);
    }
    h
}

/// Whether the constant buffer of `size` bytes at title `address` is to be
/// copied at submission instead of read in place: bound in an earlier frame
/// at the same address with other bytes, now or before.
pub(crate) fn hot(address: u64, size: u32) -> bool {
    if !hot_on() {
        return false;
    }
    let frame = crate::queue::presented();
    let shard = ((address >> 8) as usize).wrapping_mul(0x9e37_79b9) % SHARDS;
    let mut guard = SEEN[shard].lock().unwrap_or_else(|e| e.into_inner());
    let seen = guard.get_or_insert_with(|| Seen {
        last: std::collections::HashMap::new(),
        hot: std::collections::HashSet::new(),
        swept: frame,
    });
    if seen.hot.contains(&address) {
        STATS[5].fetch_add(1, Relaxed);
        return true;
    }
    let mut bytes = vec![0u8; size.min(4096) as usize];
    crate::host::read_into(address as *const u8, &mut bytes);
    let now = hash(&bytes);
    // Rewritten in the very next frame: a ring's slot comes back with new
    // bytes only after the ring went round (frames later), and copying
    // those too took 5,000 of 12,000 buffers a frame (13.9 against 16.6
    // fps).
    let rewritten = match seen.last.insert(address, (frame, now)) {
        Some((before, was)) => before + 1 == frame && was != now,
        None => false,
    };
    // Ring addresses come and go: what was not bound for a few frames is
    // forgotten.
    if frame >= seen.swept + 64 {
        seen.last.retain(|_, (f, _)| *f + 8 >= frame);
        seen.swept = frame;
    }
    if rewritten {
        seen.hot.insert(address);
        STATS[5].fetch_add(1, Relaxed);
    }
    rewritten
}

/// A table's constant buffer of `size` bytes was given in place.
pub(crate) fn in_place(size: u32) {
    STATS[0].fetch_add(1, Relaxed);
    STATS[1].fetch_add(u64::from(size), Relaxed);
}

/// A table's constant buffer was copied as before: `aligned` false when it
/// is in place but not on 16 bytes.
pub(crate) fn copied(aligned: bool) {
    STATS[if aligned { 2 } else { 3 }].fetch_add(1, Relaxed);
}

/// A title slot's constant buffer view got a raw twin.
pub(crate) fn twinned() {
    STATS[4].fetch_add(1, Relaxed);
}

/// Whether a constant buffer at host address `gpu` can be a raw view of
/// those bytes: on 16 bytes.
pub(crate) fn raw_ok(gpu: u64) -> bool {
    gpu.is_multiple_of(16)
}

/// For the frame-rate line.
pub(crate) fn log(frames: f64) {
    if !on() {
        return;
    }
    let s: Vec<f64> = STATS.iter().map(|s| s.swap(0, Relaxed) as f64 / frames.max(1e-9)).collect();
    tracing::info!(
        "renderer port 5 (VICTORY_PORT_CBV=1) per frame: {:.0} tables' constant buffers read by the card in place ({:.1} KB not copied, \
         no step at submission); copied as before: {:.0} not in place, {:.0} not on 16 bytes, {:.0} rewritten where they are (hot); \
         {:.0} title slots' constant buffers with a raw twin",
        s[0],
        s[1] / 1024.0,
        s[2],
        s[3],
        s[5],
        s[4],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_views_need_sixteen_bytes() {
        assert!(raw_ok(0x3500_0010));
        assert!(raw_ok(0x3500_0100));
        assert!(!raw_ok(0x3500_0008));
        assert!(!raw_ok(0x3500_0004));
    }
}
