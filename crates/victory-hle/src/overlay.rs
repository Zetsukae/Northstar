//! What Northstar draws over the title's window: the frame counter (F1)
//! and the in-game menu (F2).
//!
//! Both live in a small window of their own, on a thread of their own,
//! kept over the top-left corner of the title's window while that window is
//! in front: drawing into the title's frames would need a text renderer on
//! the card. The title's window procedure hands over the keys
//! ([`key`]); while the menu is open the title gets no keyboard
//! (`gameinput` asks [`menu_open`]).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

pub mod camera;
pub mod clock;

/// Whether the frame counter is shown.
static SHOW_RATE: AtomicBool = AtomicBool::new(false);
/// Whether the menu is open.
static MENU: AtomicBool = AtomicBool::new(false);
/// The menu line chosen.
static CHOSEN: AtomicUsize = AtomicUsize::new(0);
/// The title's window the keys came from.
static TITLE: AtomicUsize = AtomicUsize::new(0);
/// Our window, once made.
static WINDOW: AtomicUsize = AtomicUsize::new(0);
/// A short note under the menu (what the last action did).
static NOTE: Mutex<String> = Mutex::new(String::new());

/// Whether the menu has the keyboard.
pub fn menu_open() -> bool {
    MENU.load(Relaxed)
}

const F1: u32 = 0x70;
const F2: u32 = 0x71;
const F9: u32 = 0x78;
const ENTER: u32 = 0x0D;
const ESC: u32 = 0x1B;
const LEFT: u32 = 0x25;
const UP: u32 = 0x26;
const RIGHT: u32 = 0x27;
const DOWN: u32 = 0x28;

/// The menu's lines.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Line {
    Time,
    FreezeTime,
    WaterReflections,
    FrameCounter,
    Close,
}

const LINES: [Line; 5] = [Line::Time, Line::FreezeTime, Line::WaterReflections, Line::FrameCounter, Line::Close];

fn line_text(line: Line) -> String {
    let on = |b: bool| if b { "ON" } else { "OFF" };
    match line {
        Line::Time => match clock::now() {
            Some((h, m)) => format!("Time of day        < {h:02}:{m:02} >"),
            None => "Time of day        (clock not found)".into(),
        },
        Line::FreezeTime => format!("Freeze time        {}", on(clock::frozen())),
        Line::WaterReflections => format!("Water reflections  {}", on(victory_gpu::pipeline::water_rays())),
        Line::FrameCounter => format!("FPS counter (F1)   {}", on(SHOW_RATE.load(Relaxed))),
        Line::Close => "Close (F2)".into(),
    }
}

fn note(text: impl Into<String>) {
    *NOTE.lock().unwrap_or_else(|e| e.into_inner()) = text.into();
}

/// A line shown for a few seconds over the game, menu or not.
static FLASH: Mutex<Option<(String, std::time::Instant)>> = Mutex::new(None);

#[allow(dead_code)]
fn flash(text: String) {
    *FLASH.lock().unwrap_or_else(|e| e.into_inner()) = Some((text, std::time::Instant::now()));
}

/// The flashed line, while it is shown.
fn flashed() -> Option<String> {
    let mut flash = FLASH.lock().unwrap_or_else(|e| e.into_inner());
    match flash.as_ref() {
        Some((text, at)) if at.elapsed() < std::time::Duration::from_secs(4) => Some(text.clone()),
        Some(_) => {
            *flash = None;
            None
        }
        None => None,
    }
}

/// What `step` (-1, +1 for left and right, 0 for Enter) does on `line`.
fn act(line: Line, step: i32) {
    match line {
        Line::Time => {
            let Some((h, _)) = clock::now() else {
                note("The game's clock is not found in this build yet.");
                return;
            };
            let hour = (h as i32 + if step == 0 { 1 } else { step }).rem_euclid(24) as u32;
            if clock::set(hour, 0) {
                note(format!("Time set to {hour:02}:00."));
            }
        }
        Line::FreezeTime => {
            if clock::now().is_none() {
                note("The game's clock is not found in this build yet.");
                return;
            }
            clock::freeze(!clock::frozen());
        }
        Line::WaterReflections => {
            let on = !victory_gpu::pipeline::water_rays();
            victory_gpu::pipeline::set_water_rays(on);
            note(if on { "Water reflections on." } else { "Water reflections off." });
        }
        Line::FrameCounter => {
            SHOW_RATE.fetch_xor(true, Relaxed);
        }
        Line::Close => {
            MENU.store(false, Relaxed);
        }
    }
}

/// A key went down in the title's window `window` (`repeat`: held, not
/// newly pressed). Whether it was ours.
pub fn key(window: usize, vk: u32, repeat: bool) -> bool {
    TITLE.store(window, Relaxed);
    let ours = match vk {
        F1 if !repeat => {
            SHOW_RATE.fetch_xor(true, Relaxed);
            true
        }
        F2 if !repeat => {
            MENU.fetch_xor(true, Relaxed);
            note("");
            true
        }
        // F9: the next frames saved with everything they draw to, for
        // finding what draws wrong where the player stands.
        F9 if !repeat => {
            #[cfg(feature = "diagnostics")]
            match victory_gpu::ask_capture(3) {
                Some(folder) => flash(format!("Frame saved to {}", folder.display())),
                None => flash("Could not save the frame.".to_string()),
            }
            true
        }
        _ if !menu_open() => false,
        ESC if !repeat => {
            MENU.store(false, Relaxed);
            true
        }
        UP | DOWN => {
            let n = LINES.len();
            let at = CHOSEN.load(Relaxed) % n;
            CHOSEN.store(if vk == UP { (at + n - 1) % n } else { (at + 1) % n }, Relaxed);
            true
        }
        LEFT | RIGHT | ENTER => {
            let line = LINES[CHOSEN.load(Relaxed) % LINES.len()];
            act(line, match vk {
                LEFT => -1,
                RIGHT => 1,
                _ => 0,
            });
            true
        }
        // The rest of the keyboard is the menu's too while it is open.
        _ => true,
    };
    tracing::debug!(vk, repeat, ours, menu = menu_open(), chosen = CHOSEN.load(Relaxed), "overlay key");
    if ours {
        show::ensure();
        show::redraw();
    }
    ours
}

#[cfg(windows)]
mod show {
    use std::sync::atomic::Ordering::Relaxed;

    use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi as gdi;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    use windows_sys::core::w;

    use super::{CHOSEN, LINES, MENU, NOTE, SHOW_RATE, TITLE, WINDOW, flashed, line_text};

    /// The colour the system leaves out (see-through).
    const KEY: COLORREF = 0x00FF00FF;
    const PANEL: COLORREF = 0x00141414;
    const TEXT: COLORREF = 0x00F0F0F0;
    const DIM: COLORREF = 0x00A0A0A0;
    const ACCENT: COLORREF = 0x0035C8FF;
    const CHOSEN_BG: COLORREF = 0x00404040;
    const TIMER: usize = 1;

    /// Makes our window and its thread, once.
    pub(super) fn ensure() {
        static STARTED: std::sync::Once = std::sync::Once::new();
        STARTED.call_once(|| {
            let _ = std::thread::Builder::new().name("northstar-overlay".into()).spawn(run);
        });
    }

    /// Our window is drawn again soon.
    pub(super) fn redraw() {
        let window = WINDOW.load(Relaxed) as HWND;
        if !window.is_null() {
            // SAFETY: our own window; posting is allowed from any thread.
            unsafe { wm::PostMessageW(window, wm::WM_TIMER, TIMER, 0) };
        }
    }

    fn run() {
        // SAFETY: a class and a window of our own, and their message loop on
        // this thread.
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let class = wm::WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                lpszClassName: w!("NorthstarOverlay"),
                hCursor: std::ptr::null_mut(),
                ..std::mem::zeroed()
            };
            wm::RegisterClassW(&class);
            let window = wm::CreateWindowExW(
                wm::WS_EX_LAYERED
                    | wm::WS_EX_TOPMOST
                    | wm::WS_EX_TOOLWINDOW
                    | wm::WS_EX_NOACTIVATE
                    | wm::WS_EX_TRANSPARENT,
                w!("NorthstarOverlay"),
                w!("Northstar"),
                wm::WS_POPUP,
                0,
                0,
                16,
                16,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            );
            if window.is_null() {
                return;
            }
            wm::SetLayeredWindowAttributes(window, KEY, 235, wm::LWA_COLORKEY | wm::LWA_ALPHA);
            WINDOW.store(window as usize, Relaxed);
            wm::SetTimer(window, TIMER, 250, None);
            place(window);
            let mut message: wm::MSG = std::mem::zeroed();
            while wm::GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                wm::DispatchMessageW(&message);
            }
        }
    }

    /// The text height for the title's window height.
    fn text_height(client_height: i32) -> i32 {
        (client_height / 48).clamp(16, 44)
    }

    /// What is drawn: the counter's line, the menu's lines and the note.
    fn content() -> (Option<String>, Vec<String>, String) {
        let rate = SHOW_RATE.load(Relaxed).then(|| match victory_gpu::meter::rate() {
            // With frame generation: all frames shown, the title's own (*),
            // and the milliseconds of the title's.
            Some((fps, ms)) => match victory_gpu::framegen::generated_share() {
                Some(share) => format!("{:.0} FPS | {fps:.0}* FPS | {ms:.1} MS", fps * (1.0 + share)),
                None => format!("{fps:.0} FPS | {ms:.1} MS"),
            },
            None => "-- FPS | -- MS".into(),
        });
        let menu = if MENU.load(Relaxed) { LINES.iter().map(|&l| line_text(l)).collect() } else { Vec::new() };
        let note = NOTE.lock().unwrap_or_else(|e| e.into_inner()).clone();
        (rate, menu, note)
    }

    /// Puts our window over the title's, shown while there is something to
    /// show and the title's window is in front.
    unsafe fn place(window: HWND) {
        let title = TITLE.load(Relaxed) as HWND;
        let (rate, menu, _) = content();
        // SAFETY: plain queries about windows that may be gone (refused then).
        unsafe {
            let front = !title.is_null()
                && wm::GetForegroundWindow() == title
                && wm::IsIconic(title) == 0
                && wm::IsWindowVisible(title) != 0;
            if !front || (rate.is_none() && menu.is_empty() && flashed().is_none()) {
                wm::ShowWindow(window, wm::SW_HIDE);
                return;
            }
            let mut client = RECT::default();
            wm::GetClientRect(title, &mut client);
            let mut at = POINT { x: 0, y: 0 };
            gdi::ClientToScreen(title, &mut at);
            let h = text_height(client.bottom - client.top);
            let width = h * 26;
            let height = h * 18;
            let margin = h;
            wm::SetWindowPos(
                window,
                wm::HWND_TOPMOST,
                at.x + margin,
                at.y + margin,
                width,
                height,
                wm::SWP_NOACTIVATE | wm::SWP_SHOWWINDOW,
            );
            gdi::InvalidateRect(window, std::ptr::null(), 0);
        }
    }

    unsafe fn text(dc: gdi::HDC, x: i32, y: i32, s: &str, colour: COLORREF) {
        let wide: Vec<u16> = s.encode_utf16().collect();
        // SAFETY: a device context of ours and the string's own length.
        unsafe {
            gdi::SetTextColor(dc, colour);
            gdi::TextOutW(dc, x, y, wide.as_ptr(), wide.len() as i32);
        }
    }

    unsafe fn fill(dc: gdi::HDC, rect: RECT, colour: COLORREF) {
        // SAFETY: a brush made and deleted here.
        unsafe {
            let brush = gdi::CreateSolidBrush(colour);
            gdi::FillRect(dc, &rect, brush);
            gdi::DeleteObject(brush as _);
        }
    }

    unsafe fn paint(window: HWND) {
        // SAFETY: painting our own window into a bitmap of its size, then
        // onto it.
        unsafe {
            let mut ps: gdi::PAINTSTRUCT = std::mem::zeroed();
            let screen = gdi::BeginPaint(window, &mut ps);
            let mut all = RECT::default();
            wm::GetClientRect(window, &mut all);
            let (w, h) = (all.right, all.bottom);
            let dc = gdi::CreateCompatibleDC(screen);
            let bitmap = gdi::CreateCompatibleBitmap(screen, w.max(1), h.max(1));
            let old_bitmap = gdi::SelectObject(dc, bitmap as _);
            fill(dc, all, KEY);
            // (`place` made the window 18 text lines high.)
            let line = (h / 18).max(12);
            let font = gdi::CreateFontW(
                line,
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                0,
                0,
                0,
                gdi::CLEARTYPE_QUALITY as u32,
                0,
                w!("Consolas"),
            );
            let old_font = gdi::SelectObject(dc, font as _);
            gdi::SetBkMode(dc, gdi::TRANSPARENT as i32);
            let pad = line / 2;
            let (rate, menu, note) = content();
            let mut y = 0;
            if let Some(rate) = rate {
                let box_w = line * 9;
                fill(dc, RECT { left: 0, top: 0, right: box_w, bottom: line + pad * 2 }, PANEL);
                text(dc, pad, pad, &rate, TEXT);
                y = line + pad * 3;
            }
            if let Some(flash) = flashed() {
                fill(dc, RECT { left: 0, top: y, right: w, bottom: y + line + pad * 2 }, PANEL);
                text(dc, pad, y + pad, &flash, ACCENT);
                y += line + pad * 3;
            }
            if !menu.is_empty() {
                let rows = menu.len() as i32 + 3 + i32::from(!note.is_empty());
                let bottom = (y + pad * 2 + rows * line + pad).min(h);
                fill(dc, RECT { left: 0, top: y, right: w, bottom }, PANEL);
                fill(dc, RECT { left: 0, top: y, right: w, bottom: y + pad / 3 }, ACCENT);
                y += pad;
                text(dc, pad, y, "CHEAT MENU", ACCENT);
                y += line + pad / 2;
                let chosen = CHOSEN.load(Relaxed) % menu.len();
                for (i, entry) in menu.iter().enumerate() {
                    if i == chosen {
                        fill(dc, RECT { left: pad / 2, top: y, right: w - pad / 2, bottom: y + line }, CHOSEN_BG);
                    }
                    text(dc, pad, y, entry, if i == chosen { TEXT } else { DIM });
                    y += line;
                }
                y += pad / 2;
                text(dc, pad, y, "Up/Down choose  Left/Right/Enter change", DIM);
                y += line;
                if !note.is_empty() {
                    text(dc, pad, y, &note, ACCENT);
                }
            }
            gdi::BitBlt(screen, 0, 0, w, h, dc, 0, 0, gdi::SRCCOPY);
            gdi::SelectObject(dc, old_font);
            gdi::DeleteObject(font as _);
            gdi::SelectObject(dc, old_bitmap);
            gdi::DeleteObject(bitmap as _);
            gdi::DeleteDC(dc);
            gdi::EndPaint(window, &ps);
        }
    }

    unsafe extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        // SAFETY: our own window's messages.
        unsafe {
            match message {
                wm::WM_TIMER => {
                    place(window);
                    0
                }
                wm::WM_PAINT => {
                    paint(window);
                    0
                }
                wm::WM_ERASEBKGND => 1,
                wm::WM_MOUSEACTIVATE => wm::MA_NOACTIVATE as LRESULT,
                _ => wm::DefWindowProcW(window, message, wparam, lparam),
            }
        }
    }
}

#[cfg(not(windows))]
mod show {
    pub(super) fn ensure() {}
    pub(super) fn redraw() {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f2_opens_the_menu_and_takes_its_keys() {
        MENU.store(false, Relaxed);
        assert!(!key(0, UP, false), "no menu: the title's key");
        assert!(key(0, F2, false) && menu_open());
        CHOSEN.store(0, Relaxed);
        assert!(key(0, DOWN, false));
        assert_eq!(CHOSEN.load(Relaxed), 1);
        assert!(key(0, UP, false) && key(0, UP, false));
        assert_eq!(CHOSEN.load(Relaxed), LINES.len() - 1);
        assert!(key(0, 0x57, false), "W goes to the menu while it is open");
        assert!(key(0, ENTER, false), "Close");
        assert!(!menu_open());
        assert!(!key(0, F2, true), "a held F2 does not toggle");
    }
}
