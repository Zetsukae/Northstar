//! The frame rate as the player sees it: the time between the host's
//! presents, smoothed, for the in-game counter (`victory_hle::overlay`).

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// When the last present was, in microseconds since the first.
static LAST: AtomicU64 = AtomicU64::new(0);
/// The smoothed time between presents, in microseconds (0: none yet).
static SMOOTH: AtomicU64 = AtomicU64::new(0);

fn now_us() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_micros() as u64 + 1
}

/// A frame was presented.
pub fn presented() {
    let now = now_us();
    let last = LAST.swap(now, Relaxed);
    if last == 0 {
        return;
    }
    let took = now - last;
    // `VICTORY_LONG_FRAMES=<ms>`: frames longer than that are logged, with
    // the time (to set beside the system's paging counters: whether the
    // stutters are pages read back from disk).
    if let Some(over) = long_frames()
        && took >= over * 1000
    {
        tracing::info!(ms = took / 1000, "long frame");
    }
    // A pause (a loading screen, the window away) starts the count over.
    if took > 2_000_000 {
        SMOOTH.store(0, Relaxed);
        return;
    }
    let old = SMOOTH.load(Relaxed);
    let new = if old == 0 { took } else { (old * 7 + took) / 8 };
    SMOOTH.store(new, Relaxed);
}

/// `VICTORY_LONG_FRAMES` in milliseconds, if set.
fn long_frames() -> Option<u64> {
    static MS: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *MS.get_or_init(|| std::env::var("VICTORY_LONG_FRAMES").ok().and_then(|v| v.trim().parse().ok()).filter(|&ms| ms > 0))
}

/// Frames per second and milliseconds per frame, once frames are coming.
pub fn rate() -> Option<(f64, f64)> {
    let smooth = SMOOTH.load(Relaxed);
    let last = LAST.load(Relaxed);
    if smooth == 0 || now_us().saturating_sub(last) > 2_000_000 {
        return None;
    }
    let ms = smooth as f64 / 1000.0;
    Some((1000.0 / ms, ms))
}

#[cfg(test)]
mod tests {
    #[test]
    fn steady_presents_give_their_rate() {
        for _ in 0..40 {
            super::presented();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let (fps, ms) = super::rate().unwrap();
        assert!((15.0..60.0).contains(&ms), "{ms}");
        assert!((fps * ms - 1000.0).abs() < 1.0);
    }
}
