//! AMD FidelityFX frame generation on the host: one frame made between each
//! two the title renders, shown by AMD's frame interpolation swap chain.
//!
//! The title never asks for it (only for the upscaler, which
//! `victory-hle`'s `fidelityfx` module serves); we drive it ourselves, with
//! AMD's signed PC build (`amd_fidelityfx_framegeneration_dx12.dll`, the
//! FidelityFX SDK's API, MIT) from the folder `VICTORY_FIDELITYFX_DIR`
//! names, when `VICTORY_FRAMEGEN=1`. Three places:
//! - [`swap_chain_for`]: AMD's DLL makes the swap chain for our window, and
//!   a frame generation context on our device;
//! - [`hold`]: right after the title's upscaling is recorded, its depth and
//!   motion vectors are copied, on the same host list, into textures of ours
//!   (three, in turn), and the frame's jitter, sizes and camera values are
//!   kept; when the list is submitted they become the frame the next present
//!   generates from;
//! - [`before_present`]: the generation's preparation is recorded on a list
//!   of ours from those copies and run on our queue, the generation is
//!   configured for the frame (its number, whether it runs), and our
//!   `Present` then shows the generated frame and the rendered one.
//!
//! Prepared inside the title's list (the first way), the next frame's
//! preparation ran while the swap chain still generated from this one's:
//! frames made black, the debug layer naming the generation's resources in
//! other states than expected, and in time a list that did not close. The
//! way above, preparing at the present from copies, is the one the
//! eikkapine/victory-amd fork takes (read for the idea; written anew).
//!
//! AMD's DLL offers two generators: the machine-learning one (4.0.2, its
//! default) and the analytical one of FSR 3 (3.1.6). The machine-learning
//! one is asked for (`VICTORY_FRAMEGEN_ML=0`: the analytical one): with
//! the inputs right, the owner found it the better one (the analytical one
//! left a ghost of the car being driven at 14-17 frames a second). It can
//! take the camera's position and axes too, which we do not give.
//!
//! The structures below follow the SDK's headers of v2.4.0
//! (`ffx_api.h`, `ffx_api_types.h`, `ffx_framegeneration.h`,
//! `ffx_api_framegeneration_dx12.h`), written here for our use.
//!
//! The title's interface: the title lays its whole interface over the
//! finished picture in one draw (pixel shader `default_ps_tex` of its UI
//! renderer, `sga_dr_vs_pos_color_tex`, into the display-sized target).
//! Right before that draw the target is copied ([`hudless`]): the picture
//! without the interface, which the generation is given so that it keeps
//! the interface as drawn instead of making it between frames (the map
//! and text smeared otherwise).
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dxgi::{DXGI_SWAP_CHAIN_DESC1, IDXGIFactory2, IDXGISwapChain3, IDXGISwapChain4};
use windows::core::Interface;

const DLL: &str = "amd_fidelityfx_framegeneration_dx12.dll";

const OK: u32 = 0;

// Description types (effect 0x2 is frame generation, 0x3 its swap chain).
const BACKEND_DX12: u64 = 2;
const CREATE_FRAMEGENERATION: u64 = 0x0002_0001;
const CONFIGURE_FRAMEGENERATION: u64 = 0x0002_0002;
const PREPARE_V2: u64 = 0x0002_000c;
const GET_VERSIONS: u64 = 4;
const CREATE_HUDLESS: u64 = 0x0002_0009;
const OVERRIDE_VERSION: u64 = 5;
/// The FidelityFX state of a compute read.
const FFX_COMPUTE_READ: u32 = 1 << 2;
const SWAPCHAIN_FOR_HWND_DX12: u64 = 0x0003_0006;

// Context flags. Async workload support keeps the generation's own
// resources by frame number: without it the title's preparation of the
// next frame (recorded before our present of this one) overwrote what the
// swap chain was still generating from (debug layer: `MLFI_*` resources in
// states other than the ones the generation expected; frames made black;
// a list that did not close).
const ASYNC_WORKLOADS: u32 = 1 << 0;
const DEPTH_INVERTED: u32 = 1 << 3;

#[repr(C)]
#[derive(Clone, Copy)]
struct Header {
    kind: u64,
    next: *mut Header,
}

/// A resource, its description (type, format, sizes, mips, flags, usage)
/// and its state: the SDK's `FfxApiResource`, as the title's upscaling
/// passes them.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Resource {
    pub resource: *mut c_void,
    pub description: [u32; 8],
    pub state: u32,
}

const NO_RESOURCE: Resource = Resource {
    resource: null_mut(),
    description: [0; 8],
    state: 0,
};

#[repr(C)]
struct Backend {
    header: Header,
    device: *mut c_void,
}

#[repr(C)]
struct GetVersions {
    header: Header,
    create_kind: u64,
    device: *mut c_void,
    count: *mut u64,
    ids: *mut u64,
    names: *mut *const std::ffi::c_char,
}

#[repr(C)]
struct OverrideVersion {
    header: Header,
    id: u64,
}

#[repr(C)]
struct CreateHudless {
    header: Header,
    format: u32,
}

#[repr(C)]
struct CreateFrameGeneration {
    header: Header,
    flags: u32,
    display: [u32; 2],
    max_render: [u32; 2],
    back_buffer_format: u32,
}

#[repr(C)]
struct SwapChainForHwnd {
    header: Header,
    swap_chain: *mut *mut c_void,
    hwnd: *mut c_void,
    desc: *const DXGI_SWAP_CHAIN_DESC1,
    fullscreen: *const c_void,
    factory: *mut c_void,
    queue: *mut c_void,
}

/// The SDK's `ffxDispatchDescFrameGeneration`, which the swap chain hands to
/// [`generate`].
#[repr(C)]
struct DispatchFrameGeneration {
    header: Header,
}

type GenerateCallback = extern "C" fn(*mut DispatchFrameGeneration, *mut c_void) -> u32;

#[repr(C)]
struct Configure {
    header: Header,
    swap_chain: *mut c_void,
    present_callback: *const c_void,
    present_context: *mut c_void,
    generate_callback: Option<GenerateCallback>,
    generate_context: *mut c_void,
    enabled: bool,
    allow_async: bool,
    hudless: Resource,
    flags: u32,
    only_generated: bool,
    rect: [i32; 4],
    frame: u64,
}

#[repr(C)]
struct PrepareV2 {
    header: Header,
    frame: u64,
    flags: u32,
    list: *mut c_void,
    render_size: [u32; 2],
    jitter: [f32; 2],
    motion_scale: [f32; 2],
    frame_ms: f32,
    reset: bool,
    near: f32,
    far: f32,
    fov: f32,
    meters: f32,
    depth: Resource,
    motion: Resource,
    camera: [[f32; 3]; 4],
}

const _: () = assert!(size_of::<Resource>() == 0x30);
const _: () = assert!(size_of::<PrepareV2>() == 232);

type Create = unsafe extern "C" fn(*mut *mut c_void, *mut Header, *const c_void) -> u32;
type Destroy = unsafe extern "C" fn(*mut *mut c_void, *const c_void) -> u32;
type Configured = unsafe extern "C" fn(*mut *mut c_void, *const Header) -> u32;
type Dispatch = unsafe extern "C" fn(*mut *mut c_void, *const Header) -> u32;
type Query = unsafe extern "C" fn(*mut *mut c_void, *mut Header) -> u32;

struct Functions {
    create: Create,
    query: Query,
    #[allow(dead_code)]
    destroy: Destroy,
    configure: Configured,
    dispatch: Dispatch,
}

/// The contexts once made, and the frame they are at.
struct State {
    functions: Functions,
    /// The swap chain's context and the frame generation's (opaque).
    swap_context: Box<*mut c_void>,
    context: Box<*mut c_void>,
    /// AMD's swap chain, which our `Present` goes to.
    swap_chain: *mut c_void,
    /// The frame [`before_present`] configured last.
    configured: u64,
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    /// Our lists for the preparations, in turn, each with the fence value
    /// its last run signals; and the fence.
    lists: Vec<(ID3D12CommandAllocator, ID3D12GraphicsCommandList, u64)>,
    fence: ID3D12Fence,
    fenced: u64,
    /// The copies of depth and motion vectors, in turn ([`hold`]).
    held: [Option<Held>; HELD],
    /// The pictures without the interface, one per texture presented.
    hudless: Vec<Hudless>,
    next_held: usize,
    /// Display size and format of the swap chain (the format FidelityFX's).
    display: [u32; 2],
    surface: u32,
}

// SAFETY: the contexts and the swap chain are used under the lock only.
unsafe impl Send for State {}

static STATE: Mutex<Option<State>> = Mutex::new(None);
/// Frames given numbers so far (frame numbers must go up by exactly one).
static FRAMES: AtomicU64 = AtomicU64::new(0);

/// Whether frame generation is asked for and AMD's build of it is there.
pub fn wanted() -> Option<PathBuf> {
    if std::env::var_os("VICTORY_FRAMEGEN").is_none_or(|v| v != "1") {
        return None;
    }
    let dir = PathBuf::from(std::env::var_os("VICTORY_FIDELITYFX_DIR")?);
    let path = std::path::absolute(dir.join(DLL)).ok()?;
    path.is_file().then_some(path)
}

fn load(path: &std::path::Path) -> Result<Functions, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // Its own folder and System32 only, never the current folder.
    // SAFETY: a NUL-terminated full path.
    let module = unsafe { LoadLibraryExW(wide.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if module.is_null() {
        return Err(format!("{DLL} did not load"));
    }
    let get = |name: &[u8]| {
        // SAFETY: a loaded module and a NUL-terminated name.
        unsafe { GetProcAddress(module, name.as_ptr()) }.ok_or_else(|| format!("{DLL} has no {}", String::from_utf8_lossy(&name[..name.len() - 1])))
    };
    // SAFETY: the SDK's five entry points, with the SDK's signatures.
    unsafe {
        Ok(Functions {
            create: std::mem::transmute::<unsafe extern "system" fn() -> isize, Create>(get(b"ffxCreateContext\0")?),
            destroy: std::mem::transmute::<unsafe extern "system" fn() -> isize, Destroy>(get(b"ffxDestroyContext\0")?),
            configure: std::mem::transmute::<unsafe extern "system" fn() -> isize, Configured>(get(b"ffxConfigure\0")?),
            dispatch: std::mem::transmute::<unsafe extern "system" fn() -> isize, Dispatch>(get(b"ffxDispatch\0")?),
            query: std::mem::transmute::<unsafe extern "system" fn() -> isize, Query>(get(b"ffxQuery\0")?),
        })
    }
}

/// The SDK's surface format for a swap chain's.
fn surface_format(format: DXGI_FORMAT) -> Option<u32> {
    Some(match format {
        DXGI_FORMAT_R8G8B8A8_UNORM => 10,
        DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => 12,
        DXGI_FORMAT_B8G8R8A8_UNORM => 14,
        DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => 15,
        DXGI_FORMAT_R10G10B10A2_UNORM => 17,
        DXGI_FORMAT_R16G16B16A16_FLOAT => 4,
        _ => return None,
    })
}

/// AMD's swap chain for our window, made by AMD's DLL from our description,
/// with a frame generation context on our device, when frame generation is
/// wanted and both can be made; `None` otherwise (the caller makes its own).
/// (Wrapping a swap chain of ours was refused, code 3, on the owner's card.)
pub(crate) fn swap_chain_for(
    device: &ID3D12Device,
    queue: &ID3D12CommandQueue,
    factory: &IDXGIFactory2,
    hwnd: HWND,
    desc: &DXGI_SWAP_CHAIN_DESC1,
) -> Option<IDXGISwapChain3> {
    let path = wanted()?;
    match make(&path, device, queue, factory, hwnd, desc) {
        Ok(state) => {
            let made = state.swap_chain;
            *STATE.lock().unwrap_or_else(|e| e.into_inner()) = Some(state);
            tracing::info!(width = desc.Width, height = desc.Height, format = desc.Format.0, "frame generation: AMD's swap chain shows our frames and the ones made between them (VICTORY_FRAMEGEN=1)");
            // SAFETY: AMD's swap chain, of which we hold a reference.
            unsafe { IDXGISwapChain4::from_raw_borrowed(&made) }.and_then(|s| s.cast::<IDXGISwapChain3>().ok())
        }
        Err(why) => {
            tracing::warn!(why, "frame generation: off");
            None
        }
    }
}

fn make(
    path: &std::path::Path,
    device: &ID3D12Device,
    queue: &ID3D12CommandQueue,
    factory: &IDXGIFactory2,
    hwnd: HWND,
    desc: &DXGI_SWAP_CHAIN_DESC1,
) -> Result<State, String> {
    let surface = surface_format(desc.Format).ok_or_else(|| format!("swap chain format {} unknown to it", desc.Format.0))?;
    let functions = load(path)?;
    let _ = DISPATCH.set(functions.dispatch);
    let mut raw = null_mut::<c_void>();
    let mut swap_context = Box::new(null_mut::<c_void>());
    let mut for_hwnd = SwapChainForHwnd {
        header: Header { kind: SWAPCHAIN_FOR_HWND_DX12, next: null_mut() },
        swap_chain: &raw mut raw,
        hwnd: hwnd.0,
        desc,
        fullscreen: null(),
        factory: factory.as_raw(),
        queue: queue.as_raw(),
    };
    // SAFETY: the SDK's call with its description; everything it names
    // lives through it.
    let code = unsafe { (functions.create)(&raw mut *swap_context, &raw mut for_hwnd.header, null()) };
    if code != OK || raw.is_null() {
        return Err(format!("AMD's swap chain was not made (code {code})"));
    }
    let display = [desc.Width, desc.Height];
    let chosen = generator(&functions, device);
    let mut version = OverrideVersion { header: Header { kind: OVERRIDE_VERSION, next: null_mut() }, id: chosen.unwrap_or(0) };
    let mut backend = Backend {
        header: Header {
            kind: BACKEND_DX12,
            next: if chosen.is_some() { &raw mut version.header } else { null_mut() },
        },
        device: device.as_raw(),
    };
    let mut hudless = CreateHudless { header: Header { kind: CREATE_HUDLESS, next: &raw mut backend.header }, format: surface };
    let mut create = CreateFrameGeneration {
        header: Header { kind: CREATE_FRAMEGENERATION, next: &raw mut hudless.header },
        flags: ASYNC_WORKLOADS | DEPTH_INVERTED,
        display,
        max_render: display,
        back_buffer_format: surface,
    };
    let mut context = Box::new(null_mut::<c_void>());
    // SAFETY: as above; the descriptions live through the call.
    let code = unsafe { (functions.create)(&raw mut *context, &raw mut create.header, null()) };
    if code != OK {
        return Err(format!("the frame generation context was refused (code {code})"));
    }
    // SAFETY: plain object creation on our device.
    let (lists, fence) = unsafe {
        let mut lists = Vec::new();
        for _ in 0..HELD {
            let allocator: ID3D12CommandAllocator =
                device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).map_err(|e| e.to_string())?;
            let list: ID3D12GraphicsCommandList = device
                .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)
                .map_err(|e| e.to_string())?;
            list.Close().map_err(|e| e.to_string())?;
            lists.push((allocator, list, 0));
        }
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(|e| e.to_string())?;
        (lists, fence)
    };
    Ok(State {
        functions,
        swap_context,
        context,
        swap_chain: raw,
        configured: 0,
        device: device.clone(),
        queue: queue.clone(),
        lists,
        fence,
        fenced: 0,
        held: [const { None }; HELD],
        hudless: Vec::new(),
        next_held: 0,
        display,
        surface,
    })
}

/// The generator asked for: AMD's machine-learning one unless
/// `VICTORY_FRAMEGEN_ML=0` (then FSR 3's analytical one); `None` leaves the
/// DLL's default.
fn generator(functions: &Functions, device: &ID3D12Device) -> Option<u64> {
    let mut count: u64 = 8;
    let mut ids = [0u64; 8];
    let mut names = [null::<std::ffi::c_char>(); 8];
    let mut query = GetVersions {
        header: Header { kind: GET_VERSIONS, next: null_mut() },
        create_kind: CREATE_FRAMEGENERATION,
        device: device.as_raw(),
        count: &raw mut count,
        ids: ids.as_mut_ptr(),
        names: names.as_mut_ptr(),
    };
    // SAFETY: a query without a context, into arrays of the count given.
    let code = unsafe { (functions.query)(null_mut(), &raw mut query.header) };
    if code != OK {
        tracing::warn!(code, "frame generation: the generators on offer were not said");
        return None;
    }
    let offered: Vec<(u64, String)> = (0..(count as usize).min(8))
        .map(|i| {
            let name = if names[i].is_null() {
                String::new()
            } else {
                // SAFETY: a NUL-terminated name the DLL keeps.
                unsafe { std::ffi::CStr::from_ptr(names[i]) }.to_string_lossy().into_owned()
            };
            (ids[i], name)
        })
        .collect();
    let ml = std::env::var_os("VICTORY_FRAMEGEN_ML").is_none_or(|v| v != "0");
    // The analytical generator is FSR 3's (a version 3.x); the ML one is 4.x.
    let pick = offered.iter().find(|(_, name)| if ml { !name.starts_with('3') } else { name.starts_with('3') });
    tracing::info!(?offered, chosen = ?pick, "frame generation: the generators AMD's DLL offers");
    pick.map(|p| p.0)
}

/// Copies kept, in turn: the present prepares from one while the title may
/// already copy the next frame's into another.
const HELD: usize = 5;

/// A frame's depth and motion vectors, copied, and what the generation
/// needs with them.
struct Held {
    depth: ID3D12Resource,
    motion: ID3D12Resource,
    /// The title's descriptions of them (FidelityFX's), for our copies.
    depth_desc: [u32; 8],
    motion_desc: [u32; 8],
    frame: Option<Frame>,
}

/// A picture without the interface ([`hudless`]), by the texture it was
/// copied from (the one that is then presented): the copy, and whether it
/// is of the frame not presented yet.
struct Hudless {
    from: usize,
    copy: ID3D12Resource,
    fresh: bool,
}

/// What the title's upscaling knows of a frame, for the generation.
#[derive(Clone, Copy)]
pub struct Frame {
    pub jitter: [f32; 2],
    pub motion_scale: [f32; 2],
    pub render_size: [u32; 2],
    pub frame_ms: f32,
    pub reset: bool,
    pub near: f32,
    pub far: f32,
    pub fov: f32,
    pub meters: f32,
}

/// The held copies whose lists were submitted and not presented yet,
/// oldest first. Our submissions may send the title's next frame before
/// the present of this one: the present takes the oldest (with the last
/// one submitted, the frame made between was blended with the next
/// frame's motion: trails behind what moved).
static SUBMITTED: Mutex<std::collections::VecDeque<usize>> = Mutex::new(std::collections::VecDeque::new());
/// The presenting thread's waits for one of our lists to be free again:
/// microseconds in all, the longest, and how many (for the log line).
static WAITED: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Copies waiting at presents, summed, and presents (for the log line).
static WAITING: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// A texture like `like`, for copies of it, in the state copies leave it.
fn copy_of(device: &ID3D12Device, like: &ID3D12Resource) -> Option<ID3D12Resource> {
    // SAFETY: plain queries and creation on our device.
    unsafe {
        let mut desc = like.GetDesc();
        desc.Flags = D3D12_RESOURCE_FLAG_NONE;
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut made: Option<ID3D12Resource> = None;
        device
            .CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                None,
                &mut made,
            )
            .ok()?;
        made
    }
}

/// At the title's upscaling, recorded on the host list (`commands`): its
/// depth and motion vectors (host textures in the states given, with the
/// title's FidelityFX descriptions) are copied into the next of our held
/// textures. The work to run when the list is submitted (it makes them the
/// next present's frame); `None` when frame generation is off.
pub(crate) fn hold(
    commands: &ID3D12GraphicsCommandList,
    depth: (&ID3D12Resource, D3D12_RESOURCE_STATES, [u32; 8]),
    motion: (&ID3D12Resource, D3D12_RESOURCE_STATES, [u32; 8]),
    frame: Frame,
) -> Option<Box<dyn Fn() + Send>> {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let s = state.as_mut()?;
    let slot = s.next_held;
    // The first frames' values, to check what the generation is told.
    static SEEN: AtomicU64 = AtomicU64::new(0);
    if SEEN.fetch_add(1, Ordering::Relaxed).is_multiple_of(600) {
        // SAFETY: plain queries of live textures.
        let (dd, md) = unsafe { (depth.0.GetDesc(), motion.0.GetDesc()) };
        tracing::info!(
            render = ?frame.render_size, jitter = ?frame.jitter, motion_scale = ?frame.motion_scale,
            frame_ms = frame.frame_ms, reset = frame.reset, near = frame.near, far = frame.far, fov = frame.fov,
            meters = frame.meters, depth = ?(dd.Width, dd.Height, dd.Format.0), motion = ?(md.Width, md.Height, md.Format.0),
            depth_ffx = ?depth.2, motion_ffx = ?motion.2,
            "frame generation: what the title's upscaling gives"
        );
    }
    let same = |a: &ID3D12Resource, b: &ID3D12Resource| {
        // SAFETY: plain queries of live textures.
        let (a, b) = unsafe { (a.GetDesc(), b.GetDesc()) };
        (a.Width, a.Height, a.Format, a.DepthOrArraySize) == (b.Width, b.Height, b.Format, b.DepthOrArraySize)
    };
    let fits = s.held[slot].as_ref().is_some_and(|h| same(&h.depth, depth.0) && same(&h.motion, motion.0));
    if !fits {
        s.held[slot] = Some(Held {
            depth: copy_of(&s.device, depth.0)?,
            motion: copy_of(&s.device, motion.0)?,
            depth_desc: depth.2,
            motion_desc: motion.2,
            frame: None,
        });
    }
    let held = s.held[slot].as_mut()?;
    held.depth_desc = depth.2;
    held.motion_desc = motion.2;
    held.frame = Some(frame);
    let (copy_src, copy_dst, read) = (
        D3D12_RESOURCE_STATE_COPY_SOURCE,
        D3D12_RESOURCE_STATE_COPY_DEST,
        D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
    );
    let t = crate::host::transition;
    let mut before = Vec::new();
    let mut after = Vec::new();
    for (from, at, to) in [(depth.0, depth.1, &held.depth), (motion.0, motion.1, &held.motion)] {
        if at != copy_src {
            before.push(t(from, at, copy_src));
            after.push(t(from, copy_src, at));
        }
        before.push(t(to, read, copy_dst));
        after.push(t(to, copy_dst, read));
    }
    // SAFETY: an open host list and live textures in the states named.
    unsafe {
        commands.ResourceBarrier(&before);
        commands.CopyResource(&held.depth, depth.0);
        commands.CopyResource(&held.motion, motion.0);
        commands.ResourceBarrier(&after);
    }
    s.next_held = (slot + 1) % HELD;
    COUNTS[2].fetch_add(1, Ordering::Relaxed);
    Some(Box::new(move || {
        let mut submitted = SUBMITTED.lock().unwrap_or_else(|e| e.into_inner());
        submitted.push_back(slot);
        // Never more than the copies kept minus the two in use.
        while submitted.len() > HELD - 2 {
            submitted.pop_front();
        }
    }))
}

/// The title's interface draw's pixel shader (see the module's note).
pub(crate) const INTERFACE_PIXEL_SHADER: &str = "a78d088fa55aa495";

/// Right before the title's interface draw into `target` (a host texture in
/// the render-target state, recorded on `commands`): the picture without
/// the interface, copied, for the present of `target`. Paired by the
/// texture, not by the frame last upscaled: the title records its lists on
/// several threads, and the interface of one frame came after the next
/// frame's upscaling (one frame in eight went without, and the interface
/// flickered). Nothing unless frame generation runs and `target` is the
/// display's size and format.
pub(crate) fn hudless(commands: &ID3D12GraphicsCommandList, target: &ID3D12Resource) {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = state.as_mut() else {
        return;
    };
    // SAFETY: a plain query of a live texture.
    let desc = unsafe { target.GetDesc() };
    if [desc.Width as u32, desc.Height] != s.display || surface_format(desc.Format) != Some(s.surface) {
        return;
    }
    let from = target.as_raw() as usize;
    let at = match s.hudless.iter().position(|h| h.from == from) {
        Some(at) => at,
        None => {
            let Some(copy) = copy_of(&s.device, target) else {
                return;
            };
            // A few textures are presented in turn; more would be a leak.
            if s.hudless.len() >= 8 {
                s.hudless.remove(0);
            }
            s.hudless.push(Hudless { from, copy, fresh: false });
            s.hudless.len() - 1
        }
    };
    let h = &mut s.hudless[at];
    if h.fresh {
        // Already copied for this frame (a second interface draw).
        return;
    }
    let t = crate::host::transition;
    let (rt, src, dst, read) = (
        D3D12_RESOURCE_STATE_RENDER_TARGET,
        D3D12_RESOURCE_STATE_COPY_SOURCE,
        D3D12_RESOURCE_STATE_COPY_DEST,
        D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
    );
    // SAFETY: an open host list; the target is bound as a render target
    // (so in that state) and goes back to it.
    unsafe {
        commands.ResourceBarrier(&[t(target, rt, src), t(&h.copy, read, dst)]);
        commands.CopyResource(&h.copy, target);
        commands.ResourceBarrier(&[t(target, src, rt), t(&h.copy, dst, read)]);
    }
    h.fresh = true;
    COUNTS[5].fetch_add(1, Ordering::Relaxed);
}

/// Records and runs, on our queue, the generation's preparation from the
/// held copy last submitted; the frame's number, or `None` if there is none.
fn prepare_held(s: &mut State) -> Option<u64> {
    let slot = {
        let mut submitted = SUBMITTED.lock().unwrap_or_else(|e| e.into_inner());
        WAITING[0].fetch_add(submitted.len() as u64, Ordering::Relaxed);
        WAITING[1].fetch_add(1, Ordering::Relaxed);
        submitted.pop_front()?
    };
    let (depth, motion, depth_desc, motion_desc, frame) = {
        let held = s.held[slot].as_ref()?;
        (held.depth.clone(), held.motion.clone(), held.depth_desc, held.motion_desc, held.frame?)
    };
    let number = FRAMES.fetch_add(1, Ordering::Relaxed) + 1;
    let at = (number as usize) % s.lists.len();
    let resource = |texture: &ID3D12Resource, description: [u32; 8]| Resource {
        resource: texture.as_raw(),
        description,
        state: FFX_COMPUTE_READ,
    };
    // SAFETY: our fence, allocator and list; the allocator is reset only
    // once the card has run what was last recorded from it.
    unsafe {
        let waited_for = s.lists[at].2;
        if s.fence.GetCompletedValue() < waited_for {
            let began = std::time::Instant::now();
            let event = windows::Win32::System::Threading::CreateEventW(None, false, false, None).ok()?;
            s.fence.SetEventOnCompletion(waited_for, event).ok()?;
            windows::Win32::System::Threading::WaitForSingleObject(event, 2000);
            let _ = windows::Win32::Foundation::CloseHandle(event);
            let us = began.elapsed().as_micros() as u64;
            WAITED[0].fetch_add(us, Ordering::Relaxed);
            WAITED[1].fetch_max(us, Ordering::Relaxed);
            WAITED[2].fetch_add(1, Ordering::Relaxed);
        }
        let (allocator, list) = (s.lists[at].0.clone(), s.lists[at].1.clone());
        allocator.Reset().ok()?;
        list.Reset(&allocator, None).ok()?;
        let mut prepare = PrepareV2 {
            header: Header { kind: PREPARE_V2, next: null_mut() },
            frame: number,
            flags: 0,
            list: list.as_raw(),
            render_size: frame.render_size,
            jitter: frame.jitter,
            motion_scale: frame.motion_scale,
            frame_ms: frame.frame_ms,
            reset: frame.reset,
            // The title gives its upscaler the planes the other way round
            // (near 10000, far 0.15, its depth being inverted) and no scale
            // to metres (0): the generation, which makes distances of depth,
            // is given them in order and one unit a metre.
            near: frame.near.min(frame.far),
            far: frame.near.max(frame.far),
            fov: frame.fov,
            meters: if frame.meters > 0.0 { frame.meters } else { 1.0 },
            depth: resource(&depth, depth_desc),
            motion: resource(&motion, motion_desc),
            camera: [[0.0; 3]; 4],
        };
        let code = (s.functions.dispatch)(&raw mut *s.context, &raw mut prepare.header);
        list.Close().ok()?;
        if code != OK {
            once_warn(code, "frame generation: the preparation was refused");
            return None;
        }
        let run: ID3D12CommandList = list.cast().ok()?;
        s.queue.ExecuteCommandLists(&[Some(run)]);
        s.fenced += 1;
        s.queue.Signal(&s.fence, s.fenced).ok()?;
        s.lists[at].2 = s.fenced;
    }
    Some(number)
}

/// The DLL's dispatch, for [`generate`] (which the swap chain may call on a
/// thread of its own, while another holds [`STATE`]).
static DISPATCH: std::sync::OnceLock<Dispatch> = std::sync::OnceLock::new();

/// Counted since the start: presents configured with generation on, and
/// off; preparations recorded; generations the swap chain asked for, and
/// those refused (for the log line and the frame counter).
static COUNTS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

/// The swap chain's call for the generation of a frame: our context's.
extern "C" fn generate(params: *mut DispatchFrameGeneration, context: *mut c_void) -> u32 {
    let Some(dispatch) = DISPATCH.get() else {
        return 1;
    };
    // SAFETY: `context` is the slot of our live context (boxed, never
    // freed); `params` the swap chain's description for this frame.
    let code = unsafe { dispatch(context.cast::<*mut c_void>(), &raw mut (*params).header) };
    COUNTS[if code == OK { 3 } else { 4 }].fetch_add(1, Ordering::Relaxed);
    code
}

/// AMD's debug view in the made frames (`FFX_FRAMEGENERATION_FLAG_DRAW_DEBUG_VIEW`).
const DRAW_DEBUG_VIEW: u32 = 1 << 2;

/// `VICTORY_FRAMEGEN_DEBUG=1`: AMD's debug view in the made frames.
fn debug_view() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_FRAMEGEN_DEBUG").is_some_and(|v| v == "1"))
}

/// `VICTORY_FRAMEGEN_ONLY_MADE=1`: only the made frames are shown.
fn only_made() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_FRAMEGEN_ONLY_MADE").is_some_and(|v| v == "1"))
}

/// Whether frame generation runs.
pub fn on() -> bool {
    DISPATCH.get().is_some()
}

/// Frames made between the title's per frame of the title's, over the
/// last second or so (0 to 1), once frame generation runs.
pub fn generated_share() -> Option<f64> {
    struct Last {
        at: std::time::Instant,
        generated: u64,
        presents: u64,
        share: f64,
    }
    static LAST: Mutex<Option<Last>> = Mutex::new(None);
    if !on() {
        return None;
    }
    let generated = COUNTS[3].load(Ordering::Relaxed);
    let presents = COUNTS[0].load(Ordering::Relaxed) + COUNTS[1].load(Ordering::Relaxed);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let l = last.get_or_insert_with(|| Last { at: std::time::Instant::now(), generated, presents, share: 0.0 });
    if l.at.elapsed() >= std::time::Duration::from_secs(1) {
        let made = generated.saturating_sub(l.generated) as f64;
        let shown = presents.saturating_sub(l.presents).max(1) as f64;
        *l = Last { at: std::time::Instant::now(), generated, presents, share: (made / shown).min(1.0) };
    }
    Some(l.share)
}

/// Configures the frame generation for the frame about to be presented:
/// on if its preparation was recorded, off otherwise (a frame without the
/// title's upscaling: menus, loading).
pub(crate) fn before_present(presented: &ID3D12Resource) {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = state.as_mut() else {
        return;
    };
    let next = prepare_held(s);
    let enabled = next.is_some();
    let frame = next.unwrap_or(s.configured);
    // The picture without the interface copied from the texture shown now.
    let from = presented.as_raw() as usize;
    let hudless = s.hudless.iter_mut().find(|h| h.from == from && h.fresh).map(|h| {
        h.fresh = false;
        h.copy.clone()
    });
    let hudless_resource = hudless.as_ref().map_or(NO_RESOURCE, |h| {
        // SAFETY: a plain query of a live texture.
        let d = unsafe { h.GetDesc() };
        // A 2D texture (FidelityFX type 2) of the display's format and size.
        Resource { resource: h.as_raw(), description: [2, s.surface, d.Width as u32, d.Height, 1, 1, 0, 0], state: FFX_COMPUTE_READ }
    });
    let mut configure = Configure {
        header: Header { kind: CONFIGURE_FRAMEGENERATION, next: null_mut() },
        swap_chain: s.swap_chain,
        present_callback: null(),
        present_context: null_mut(),
        generate_callback: Some(generate),
        generate_context: (&raw mut *s.context).cast(),
        enabled,
        allow_async: true,
        hudless: hudless_resource,
        // Diagnostics: `VICTORY_FRAMEGEN_DEBUG=1` draws AMD's debug view
        // (the inputs it was given) into the frames it makes.
        flags: if debug_view() { DRAW_DEBUG_VIEW } else { 0 },
        // Diagnostics: `VICTORY_FRAMEGEN_ONLY_MADE=1` shows only the frames
        // made between the title's, to look at their faults at leisure.
        only_generated: only_made(),
        rect: [0, 0, s.display[0] as i32, s.display[1] as i32],
        frame,
    };
    // SAFETY: the SDK's call on our live context.
    let code = unsafe { (s.functions.configure)(&raw mut *s.context, &raw mut configure.header) };
    if code != OK {
        once_warn(code, "frame generation: the configuration was refused");
    }
    s.configured = frame;
    let _ = &s.swap_context;
    COUNTS[if enabled { 0 } else { 1 }].fetch_add(1, Ordering::Relaxed);
    // Every 5 s: what ran.
    static LOGGED: Mutex<Option<(std::time::Instant, [u64; 6])>> = Mutex::new(None);
    let now = COUNTS.each_ref().map(|c| c.load(Ordering::Relaxed));
    let mut logged = LOGGED.lock().unwrap_or_else(|e| e.into_inner());
    let _ = &hudless;
    let (at, before) = logged.get_or_insert((std::time::Instant::now(), now));
    if at.elapsed() >= std::time::Duration::from_secs(5) {
        let d: Vec<u64> = now.iter().zip(before.iter()).map(|(a, b)| a - b).collect();
        tracing::info!(
            "frame generation in 5 s: {} presents with it on, {} off, {} preparations, {} frames generated, {} generations refused, {} pictures without the interface; copies waiting at a present {:.2}",
            d[0], d[1], d[2], d[3], d[4], d[5],
            WAITING[0].swap(0, Ordering::Relaxed) as f64 / WAITING[1].swap(0, Ordering::Relaxed).max(1) as f64
        );
        let [waited, longest, waits] = WAITED.each_ref().map(|w| w.swap(0, Ordering::Relaxed));
        let card = crate::host::host().and_then(|h| h.video_memory());
        tracing::info!(
            waits,
            waited_ms = waited / 1000,
            longest_ms = longest as f64 / 1000.0,
            card_budget_mb = card.map(|c| c[0] >> 20),
            card_used_mb = card.map(|c| c[1] >> 20),
            "frame generation in 5 s: the present's waits for our lists, and the card's memory"
        );
        *logged = Some((std::time::Instant::now(), now));
    }
}

fn once_warn(code: u32, what: &'static str) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| tracing::warn!(code, "{what}"));
}
