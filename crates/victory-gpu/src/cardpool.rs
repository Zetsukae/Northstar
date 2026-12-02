//! Card pools (`VICTORY_CARD_POOL=<MB>[,<MB>...]`, off): title memory of
//! those sizes made in the card's memory, mapped for the CPU through
//! resizable BAR (a D3D12 GPU upload heap), at the address the title then
//! gets for it. The title's CPU stores land in the card's memory; the card
//! reads and writes the same bytes where the title has them. Nothing is
//! copied, tracked, sent up, fetched back or compared for it: buffers and
//! windows of title memory in a pool are buffers placed in its heap
//! ([`crate::shadow::Shadow`]'s in-place form, as renderer port 1 does for
//! the 32-bit heap).
//!
//! Route 2 of the rewrite (`notes/Rewrite.md`), after the SandBar fork's
//! design (its findings, none of its code). Only memory the title's CPU does
//! not read belongs here: a CPU read from the card's memory costs about a
//! thousand times a read of PC memory (the probe `upload_heap_probe`). The
//! census and `VICTORY_CPU_READS` found the 563 MB coherent reservation
//! untouched by the CPU: `VICTORY_CARD_POOL=563`.
//!
//! What it assumes, as port 1 does: the CPU steps of ours that read title
//! memory at submission (fills of constant buffers, the title's buffer
//! copies done on the CPU) read what the title's CPU wrote; here they read
//! it over the bus, slowly, and nothing tells them of what a submission
//! still in the air writes.

use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;

use crate::inplace::Placed;

const K64: u64 = 64 << 10;

/// The sizes asked for, in MiB.
fn sizes() -> &'static [usize] {
    static SIZES: OnceLock<Vec<usize>> = OnceLock::new();
    SIZES.get_or_init(|| {
        std::env::var("VICTORY_CARD_POOL")
            .unwrap_or_default()
            .split(',')
            .filter_map(|s| s.trim().parse().ok())
            .collect()
    })
}

/// Whether title memory of `size` bytes (in whole MiB, rounded down) that
/// the title asked for with protection `protect` is to be a card pool: only
/// memory shaders may write (`PAGE_GRAPHICS_READWRITE`, 0x2000), so that
/// CPU-only memory of the same size never is.
pub fn wanted(size: usize, protect: u32) -> bool {
    protect & 0x2000 != 0 && sizes().contains(&(size >> 20))
}

struct Pool {
    start: u64,
    end: u64,
    heap: ID3D12Heap,
    /// One buffer over all of it, mapped: the CPU's address of the pool.
    _whole: ID3D12Resource,
}

static POOLS: Mutex<Vec<Pool>> = Mutex::new(Vec::new());

fn pools() -> std::sync::MutexGuard<'static, Vec<Pool>> {
    POOLS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Makes a pool of `size` bytes and gives the CPU's address of it, if the
/// card offers GPU upload heaps and the mapping lies below `highest` (the
/// title's address window). `None`: the caller makes the memory as before.
pub fn alloc(size: usize, highest: usize) -> Option<usize> {
    let host = crate::host::host()?;
    let device = &host.device;
    let fail = |why: String| {
        tracing::warn!(size, why, "card pool: not made, the memory is made as before");
        None
    };
    // SAFETY: plain queries and creation on our device.
    unsafe {
        let mut o16 = D3D12_FEATURE_DATA_D3D12_OPTIONS16::default();
        let asked = device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS16,
            (&raw mut o16).cast(),
            size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS16>() as u32,
        );
        if asked.is_err() || !o16.GPUUploadHeapSupported.as_bool() {
            return fail("the device offers no GPU upload heaps (resizable BAR off, or Windows before 24H2)".into());
        }
        let bytes = (size as u64).next_multiple_of(K64);
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: bytes,
            Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_GPU_UPLOAD, ..Default::default() },
            Alignment: 0,
            Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
        };
        let mut heap: Option<ID3D12Heap> = None;
        if let Err(e) = device.CreateHeap(&desc, &mut heap) {
            return fail(format!("no GPU upload heap: {e}"));
        }
        let heap = heap?;
        let whole = match buffer(device, &heap, 0, bytes) {
            Ok(b) => b,
            Err(e) => return fail(format!("no buffer over the heap: {e}")),
        };
        let mut at = std::ptr::null_mut();
        if let Err(e) = whole.Map(0, None, Some(&mut at)) {
            return fail(format!("not mapped for the CPU: {e}"));
        }
        let at = at as usize;
        if at == 0 || at + size > highest {
            return fail(format!("mapped at {at:#x}, outside the title's window (up to {highest:#x})"));
        }
        tracing::info!(
            at = format_args!("{at:#x}"),
            mb = size >> 20,
            gpu = format_args!("{:#x}", whole.GetGPUVirtualAddress()),
            "card pool: title memory made in the card's memory, mapped for the CPU (VICTORY_CARD_POOL)"
        );
        pools().push(Pool { start: at as u64, end: at as u64 + bytes, heap, _whole: whole });
        Some(at)
    }
}

/// A buffer of `size` bytes at `offset` of a pool's heap, which shaders may
/// read and write.
fn buffer(device: &ID3D12Device, heap: &ID3D12Heap, offset: u64, size: u64) -> windows::core::Result<ID3D12Resource> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let mut placed: Option<ID3D12Resource> = None;
    // SAFETY: plain creation in a live heap.
    unsafe { device.CreatePlacedResource(heap, offset, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut placed)? };
    placed.ok_or_else(windows::core::Error::empty)
}

/// Title memory `[start, start + len)` in place, if it lies in a pool: a
/// buffer placed in the pool's heap. `None` leaves the caller to do what it
/// did before.
pub(crate) fn place_for(start: u64, len: u64, window: bool) -> Option<Placed> {
    let at = start & !(K64 - 1);
    let end = (start + len.max(1)).next_multiple_of(K64);
    let heap = {
        let pools = pools();
        let p = pools.iter().find(|p| p.start <= at && end <= p.end)?;
        (p.heap.clone(), at - p.start)
    };
    let host = crate::host::host()?;
    match buffer(&host.device, &heap.0, heap.1, end - at) {
        Ok(buffer) => {
            crate::inplace::counted(window, len);
            // SAFETY: a live buffer.
            let gpu = unsafe { buffer.GetGPUVirtualAddress() } + (start - at);
            Some(Placed { buffer, heap: heap.0, gpu, bias: start - at })
        }
        Err(e) => {
            tracing::warn!(start = format_args!("{start:#x}"), len, %e, "card pool: no buffer placed, a copy as before");
            None
        }
    }
}
