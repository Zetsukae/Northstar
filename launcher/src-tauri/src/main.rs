#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

//! The launcher's native side: it keeps the path of the game's executable
//! the player chose, and starts Northstar (`victory run <game> --execute`)
//! on it with the settings the project plays with. The interface is based on
//! a launcher by NoOneCanSeeThruTheM00n (MIT).

mod compat;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, mpsc};

use discord_rich_presence::{DiscordIpc, DiscordIpcClient, activity};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};

const DISCORD_CLIENT_ID: &str = "1576910172306145310";

/// The settings every run is started with (what the project's own runs
/// use); the player's choices ([`Settings`]) add to them.
const SETTINGS: &[(&str, &str)] = &[
    ("VICTORY_TEXTURE_NO_WAIT", "1"),
    ("VICTORY_RELAY", "2"),
    ("VICTORY_WIDE_BACK", "1"),
    ("VICTORY_CARD_REHASH_RUNS", "1"),
    ("VICTORY_JOIN_COPIES", "1"),
    ("VICTORY_INDIRECT_WINDOW", "1"),
    ("VICTORY_RELAY_COPY", "1"),
    ("VICTORY_CARD_STEPS", "2"),
    ("VICTORY_INDIRECT_BATCH", "2"),
    ("VICTORY_MAP_THREADS", "1"),
    ("VICTORY_TITLE_PRIORITIES", "0"),
    ("VICTORY_CARD_AWAKE", "1"),
    ("VICTORY_SHOW_AFTER", "1"),
    ("VICTORY_AMBIENT", "0.8"),
    ("VICTORY_THIN", "1"),
    ("VICTORY_JOIN_PARTS", "8"),
    ("VICTORY_UPLOAD_AHEAD", "1"),
    ("VICTORY_SIZE_OWN_HANDLE", "1"),
    ("VICTORY_PIPELINE_BOOK", "1"),
    // Private-memory windows read in place, not copied: 10-12 MB a frame
    // less to copy (2026-11-30; shadows' known issue unchanged).
    ("VICTORY_INPLACE", "1"),
];

/// The renderer ports, set together.
const PORTS: &[&str] = &[
    "VICTORY_PORT_CONSTANTS",
    "VICTORY_PORT_DESCRIPTORS",
    "VICTORY_PORT_CBV",
    "VICTORY_PORT_GUARD",
    "VICTORY_PORT_JOURNAL",
];

/// What the player chooses in the launcher's settings.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Settings {
    /// `series-x` or `series-s`.
    console: String,
    /// `<width>x<height>`.
    output: String,
    ports: bool,
    /// The water's screen-space ray pre-pass (`VICTORY_WATER_RAYS`).
    water_rays: bool,
    /// The ray-tracing structure builder (`VICTORY_BVH_BUILDER`).
    ray_tracing: bool,
    /// The compute pipelines of device method 0x218 (`VICTORY_FSPX`).
    extra_compute: bool,
    /// A cap on the copies kept of the game's memory while the PC's memory
    /// runs short (`VICTORY_WINDOW_BUDGET_MB`).
    memory_saver: bool,
    /// Device-removed tracing (`VICTORY_D3D12_DRED=light`): says where a GPU
    /// crash happened, but turns on the texture book and the notes of every
    /// indirect draw (in a 4-minute run 512 MB more of our own memory and
    /// frames 10-15% slower, 2026-11-30). Off unless a crash is chased.
    crash_diagnostics: bool,
    /// AMD FSR 4 in place of the game's own upscaler: `off`, `quality`,
    /// `balanced`, `performance` or `ultra-performance` (`VICTORY_FSR_4K`). Needs AMD's
    /// `amd_fidelityfx_upscaler_dx12.dll` in [`fidelityfx_dir`]; renders
    /// for 4K on the Series X profile.
    upscaler: String,
    /// AMD frame generation (`VICTORY_FRAMEGEN`): a frame made between each
    /// two the game renders. Only with FSR, and AMD's
    /// `amd_fidelityfx_framegeneration_dx12.dll` beside the upscaler.
    frame_generation: bool,
    /// Linux: the folder of the Proton Northstar runs through, or empty for
    /// the newest found (Settings > Compatibility).
    proton: String,
    /// The player asked not to be told again that Northstar is made and
    /// tested on AMD graphics cards only ([`graphics_card`]).
    gpu_warning_dismissed: bool,
}

/// Northstar's own folder: `%LOCALAPPDATA%\victory` on Windows,
/// `~/.local/share/victory` on Linux (outside the Proton prefix, so that
/// the cache and the saves outlive it). The same for the AppImage and the
/// Flatpak, whose `XDG_DATA_HOME` is its own (`~/.var/app/…`).
fn victory_home() -> Option<PathBuf> {
    let base = if cfg!(target_os = "windows") {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .filter(|_| !compat::in_flatpak())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
    };
    base.map(|base| base.join("victory"))
}

/// Where AMD's upscaler DLL is looked for: `fidelityfx` in [`victory_home`].
fn fidelityfx_dir() -> Option<PathBuf> {
    victory_home().map(|home| home.join("fidelityfx"))
}

/// The folder holding AMD's upscaler, if it is there.
fn fidelityfx_ready() -> Option<PathBuf> {
    fidelityfx_dir().filter(|dir| dir.join("amd_fidelityfx_upscaler_dx12.dll").is_file())
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            console: "series-x".to_string(),
            output: "3840x2160".to_string(),
            ports: true,
            water_rays: true,
            ray_tracing: false,
            extra_compute: false,
            memory_saver: true,
            crash_diagnostics: false,
            upscaler: "off".to_string(),
            frame_generation: false,
            proton: String::new(),
            gpu_warning_dismissed: false,
        }
    }
}

impl Settings {
    /// Only values the launcher offers reach the command line and the
    /// environment.
    fn checked(mut self) -> Self {
        let defaults = Self::default();
        if !["series-x", "series-s"].contains(&self.console.as_str()) {
            self.console = defaults.console;
        }
        if !["1920x1080", "2560x1440", "3840x2160"].contains(&self.output.as_str()) {
            self.output = defaults.output;
        }
        if !["off", "quality", "balanced", "performance", "ultra-performance"].contains(&self.upscaler.as_str()) {
            self.upscaler = defaults.upscaler;
        }
        if !compat::is_proton(&self.proton) {
            self.proton = defaults.proton;
        }
        self
    }
}

/// The file that holds the player's settings.
fn settings_file(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(path_file(app)?.with_file_name("settings.json"))
}

/// The kept settings, or the defaults where none are kept or they do not read.
fn kept_settings(app: &AppHandle) -> Settings {
    settings_file(app)
        .ok()
        .and_then(|file| fs::read_to_string(file).ok())
        .and_then(|text| serde_json::from_str::<Settings>(&text).ok())
        .unwrap_or_default()
        .checked()
}

#[tauri::command]
fn get_settings(app: AppHandle) -> Settings {
    kept_settings(&app)
}

#[tauri::command]
fn set_settings(app: AppHandle, settings: Settings) -> Result<(), String> {
    let file = settings_file(&app)?;
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir).map_err(|error| format!("Could not create the launcher's settings folder: {error}"))?;
    }
    let text = serde_json::to_string_pretty(&settings.checked()).map_err(|error| error.to_string())?;
    fs::write(file, text).map_err(|error| format!("Could not keep the settings: {error}"))
}

/// The game's process while the launcher started one.
struct Game(Mutex<Option<Child>>);

/// Linux: the Proton and prefix of the running game, to end its Windows
/// processes when the player closes it.
struct WinePrefix(Mutex<Option<(PathBuf, PathBuf)>>);

#[derive(Clone, PartialEq, Eq)]
enum PresenceActivity {
    Idle,
    Playing(String),
}

enum PresenceUpdate {
    Activity(PresenceActivity),
    Shutdown,
}

struct DiscordPresence(mpsc::Sender<PresenceUpdate>);

impl DiscordPresence {
    fn start() -> Self {
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let mut client: Option<DiscordIpcClient> = None;
            let mut current = PresenceActivity::Idle;
            let mut dirty = true;
            let mut clear_before_update = false;
            let mut changed_at = std::time::Instant::now();
            let mut last_update = std::time::Instant::now();
            let mut next_retry = std::time::Instant::now();
            let settle_time = std::time::Duration::from_millis(500);

            loop {
                match receiver.recv_timeout(std::time::Duration::from_millis(100)) {
                    Ok(PresenceUpdate::Activity(activity)) => {
                        if current != activity {
                            clear_before_update = matches!(&current, PresenceActivity::Playing(_))
                                && matches!(&activity, PresenceActivity::Idle);
                            current = activity;
                            dirty = true;
                            changed_at = std::time::Instant::now();
                        }
                    }
                    Ok(PresenceUpdate::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                        if let Some(mut client) = client {
                            let _ = client.clear_activity();
                            let _ = client.close();
                        }
                        break;
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }

                if client.is_none() && std::time::Instant::now() >= next_retry {
                    let mut connecting = DiscordIpcClient::new(DISCORD_CLIENT_ID);
                    match connecting.connect() {
                        Ok(()) => client = Some(connecting),
                        Err(error) => {
                            eprintln!("Could not connect Discord Rich Presence: {error}");
                            next_retry =
                                std::time::Instant::now() + std::time::Duration::from_secs(30);
                        }
                    }
                }

                let state_settled = dirty && changed_at.elapsed() >= settle_time;
                let refresh_due = !dirty && last_update.elapsed() >= std::time::Duration::from_secs(30);
                if state_settled || refresh_due {
                    if let Some(connection) = client.as_mut() {
                        if clear_before_update
                            && let Err(error) = connection.clear_activity()
                        {
                            eprintln!("Could not clear Discord Rich Presence: {error}");
                            client = None;
                            next_retry =
                                std::time::Instant::now() + std::time::Duration::from_secs(30);
                            continue;
                        }
                        let presence = match &current {
                            PresenceActivity::Idle => {
                                activity::Activity::new().details("Browsing the launcher")
                            }
                            PresenceActivity::Playing(game) => activity::Activity::new()
                                .details(format!("Playing {game}"))
                                .state("In game")
                                .assets(
                                    activity::Assets::new()
                                        .small_image("game_icon_v2")
                                        .small_text(game),
                                ),
                        };
                        if let Err(error) = connection.set_activity(presence) {
                            eprintln!("Could not update Discord Rich Presence: {error}");
                            client = None;
                            next_retry =
                                std::time::Instant::now() + std::time::Duration::from_secs(30);
                        } else {
                            dirty = false;
                            clear_before_update = false;
                            last_update = std::time::Instant::now();
                        }
                    }
                }
            }
        });
        Self(sender)
    }

    fn update(&self, activity: PresenceActivity) {
        if let Err(error) = self.0.send(PresenceUpdate::Activity(activity)) {
            eprintln!("Could not send Discord Rich Presence update: {error}");
        }
    }

    fn shutdown(&self) {
        if let Err(error) = self.0.send(PresenceUpdate::Shutdown) {
            eprintln!("Could not stop Discord Rich Presence: {error}");
        }
    }
}

/// Total playtime is kept on disk; the active session uses a monotonic clock.
struct Playtime(Mutex<Option<PlaytimeState>>);

#[derive(Default)]
struct PlaytimeState {
    total_seconds: u64,
    started_at: Option<std::time::Instant>,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct StoredPlaytime {
    total_seconds: u64,
}

/// The window shown over the game's own while it starts.
const SPLASH: &str = "splash";
/// What Northstar's log says once the title draws its first real scene (the
/// screen that asks for a button): until then its window is black.
const FIRST_SCENE: &str = "host mesh shader support";
/// How long the start is taken to last before one was timed, in seconds.
const START_SECONDS: f64 = 45.0;
/// The window goes after this long whatever the log says.
const START_LIMIT: std::time::Duration = std::time::Duration::from_secs(300);

/// The file that keeps how long the last start took.
fn start_file(app: &AppHandle) -> Option<PathBuf> {
    path_file(app).ok().map(|file| file.with_file_name("start-seconds.txt"))
}

/// Shows the splash window and follows the game's start in `log`: the
/// percentage is the time passed against how long the last start took (99 at
/// most until the first scene is there), and the window closes at the first
/// scene, when the game is gone, or after [`START_LIMIT`]. Northstar keeps
/// the game's window out of sight until the file `shown` is written.
fn show_start(app: &AppHandle, log: PathBuf, shown: PathBuf) {
    if let Some(old) = app.get_webview_window(SPLASH) {
        let _ = old.close();
    }
    let window = WebviewWindowBuilder::new(app, SPLASH, WebviewUrl::App("splash.html".into()))
        .title("Northstar Launcher")
        .decorations(false)
        // A floating window, 16:9 as the image is, in the middle of the screen.
        .inner_size(960.0, 540.0)
        .center()
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        .build();
    let Ok(window) = window else { return };
    let app = app.clone();
    std::thread::spawn(move || {
        use std::io::{Read, Seek, SeekFrom};
        let expected = start_file(&app)
            .and_then(|file| fs::read_to_string(file).ok())
            .and_then(|text| text.trim().parse::<f64>().ok())
            .filter(|seconds| (5.0..600.0).contains(seconds))
            .unwrap_or(START_SECONDS);
        let began = std::time::Instant::now();
        let (mut read, mut tail) = (0u64, String::new());
        let mut there = false;
        while began.elapsed() < START_LIMIT {
            std::thread::sleep(std::time::Duration::from_millis(100));
            // What the log gained since the last look (a marker may lie
            // across two reads: the end of the last one is kept).
            if let Ok(mut file) = fs::File::open(&log)
                && file.seek(SeekFrom::Start(read)).is_ok()
            {
                let mut bytes = Vec::new();
                if let Ok(n) = file.read_to_end(&mut bytes) {
                    read += n as u64;
                    tail.push_str(&String::from_utf8_lossy(&bytes));
                    if tail.contains(FIRST_SCENE) {
                        there = true;
                        break;
                    }
                    let keep = tail.len().saturating_sub(FIRST_SCENE.len());
                    let keep = (keep..=tail.len()).find(|&at| tail.is_char_boundary(at)).unwrap_or(tail.len());
                    tail.drain(..keep);
                }
            }
            let gone = app
                .state::<Game>()
                .0
                .lock()
                .map(|mut game| !running(&mut game))
                .unwrap_or(true);
            if gone {
                break;
            }
            let percent = (began.elapsed().as_secs_f64() / expected * 100.0).min(99.0);
            let _ = window.emit("loading-progress", percent);
        }
        if there {
            let _ = window.emit("loading-progress", 100.0);
            if let Some(file) = start_file(&app) {
                let _ = fs::write(file, format!("{:.1}", began.elapsed().as_secs_f64()));
            }
            std::thread::sleep(std::time::Duration::from_millis(400));
        }
        // Northstar keeps the game's window out of sight until this file
        // is there (`VICTORY_START_HIDDEN`).
        let _ = fs::write(&shown, b"");
        let _ = window.close();
    });
}

/// The file that holds the chosen path of the game's executable.
fn path_file(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|error| format!("Could not find the launcher's settings folder: {error}"))?;
    Ok(dir.join("game-path.txt"))
}

fn playtime_file(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(path_file(app)?.with_file_name("playtime.json"))
}

fn load_playtime(app: &AppHandle) -> Result<PlaytimeState, String> {
    let file = playtime_file(app)?;
    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(PlaytimeState::default()),
        Err(error) => return Err(format!("Could not read playtime: {error}")),
    };
    let stored = serde_json::from_str::<StoredPlaytime>(&text)
        .map_err(|error| format!("Could not read playtime: {error}"))?;
    Ok(PlaytimeState {
        total_seconds: stored.total_seconds,
        started_at: None,
    })
}

fn save_playtime(app: &AppHandle, total_seconds: u64) -> Result<(), String> {
    let file = playtime_file(app)?;
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir).map_err(|error| format!("Could not create the launcher's settings folder: {error}"))?;
    }
    let text = serde_json::to_string(&StoredPlaytime { total_seconds }).map_err(|error| error.to_string())?;
    fs::write(file, text).map_err(|error| format!("Could not save playtime: {error}"))
}

fn loaded_playtime<'a>(app: &AppHandle, state: &'a mut Option<PlaytimeState>) -> Result<&'a mut PlaytimeState, String> {
    if state.is_none() {
        *state = Some(load_playtime(app)?);
    }
    state.as_mut().ok_or_else(|| "Could not access playtime.".to_string())
}

fn finish_playtime(app: &AppHandle, playtime: &Playtime) -> Result<(), String> {
    let mut playtime = playtime.0.lock().map_err(|_| "Could not access playtime.".to_string())?;
    let state = loaded_playtime(app, &mut playtime)?;
    let Some(started_at) = state.started_at else {
        return Ok(());
    };
    let total_seconds = state.total_seconds.saturating_add(started_at.elapsed().as_secs());
    save_playtime(app, total_seconds)?;
    state.total_seconds = total_seconds;
    state.started_at = None;
    Ok(())
}

#[tauri::command]
fn get_playtime(app: AppHandle, playtime: State<'_, Playtime>) -> Result<u64, String> {
    let mut playtime = playtime.0.lock().map_err(|_| "Could not access playtime.".to_string())?;
    let state = loaded_playtime(&app, &mut playtime)?;
    let active_seconds = state.started_at.map_or(0, |started_at| started_at.elapsed().as_secs());
    Ok(state.total_seconds.saturating_add(active_seconds))
}

/// The chosen path, if one is kept and the file is still there.
fn kept_path(app: &AppHandle) -> Result<Option<PathBuf>, String> {
    let Ok(text) = fs::read_to_string(path_file(app)?) else {
        return Ok(None);
    };
    let path = PathBuf::from(text.trim());
    Ok(path.is_file().then_some(path))
}

/// Northstar's executable: `NORTHSTAR_VICTORY`, else `victory.exe` beside
/// the launcher (or in its resources, or beside its AppImage), else the
/// repository's own build (a launcher run from it; on Linux the Windows
/// build cross-compiled to `target/x86_64-pc-windows-*`):
/// the release build, which ran about 10% faster than the diagnostics one
/// in the same scene (2026-11-30), unless `diagnostics` (the "Crash
/// diagnostics" setting) asks for the build with the tracing and captures.
fn victory(app: &AppHandle, diagnostics: bool) -> Result<PathBuf, String> {
    // A Windows program on every system: on Linux it runs through Proton.
    let name = "victory.exe";
    let mut places = Vec::new();
    if let Some(path) = std::env::var_os("NORTHSTAR_VICTORY") {
        places.push(PathBuf::from(path));
    }
    if let Some(dir) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)) {
        places.push(dir.join(name));
    }
    if let Ok(dir) = app.path().resource_dir() {
        places.push(dir.join(name));
    }
    if let Some(dir) = std::env::var_os("APPIMAGE").and_then(|image| PathBuf::from(image).parent().map(Path::to_path_buf)) {
        places.push(dir.join(name));
    }
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let profiles = if diagnostics { ["diag", "release"] } else { ["release", "diag"] };
    for profile in profiles {
        places.push(repository.join("target").join(profile).join(name));
        for target in ["x86_64-pc-windows-msvc", "x86_64-pc-windows-gnu"] {
            places.push(repository.join("target").join(target).join(profile).join(name));
        }
    }
    places
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| format!("Northstar's executable ({name}) was not found beside the launcher or in the repository's build folder."))
}

#[tauri::command]
fn get_game_path(app: AppHandle) -> Result<Option<String>, String> {
    Ok(kept_path(&app)?.map(|path| path.display().to_string()))
}

#[tauri::command]
fn set_game_path(app: AppHandle, path: String) -> Result<String, String> {
    let path = PathBuf::from(path);
    if !path.is_file() {
        return Err(format!("There is no file at {}.", path.display()));
    }
    let file = path_file(&app)?;
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir).map_err(|error| format!("Could not create the launcher's settings folder: {error}"))?;
    }
    fs::write(&file, path.display().to_string()).map_err(|error| format!("Could not keep the game path: {error}"))?;
    Ok(path.display().to_string())
}

/// The pictures the launcher shows are the game's own, read from the folder
/// of the game the player chose: nothing of the game's publisher ships with
/// the launcher. `which` is `splash`, `logo` or `icon`.
const GAME_IMAGES: [(&str, &str); 3] = [("splash", "xbs_splash.png"), ("logo", "xbs_logo_480.png"), ("icon", "xbs_logo_150.png")];

/// The game's picture `which` as a `data:` URL, or `None` when no game path
/// is set or the game's folder does not have it.
#[tauri::command]
fn game_image(app: AppHandle, which: String) -> Result<Option<String>, String> {
    let Some(&(_, name)) = GAME_IMAGES.iter().find(|(key, _)| *key == which) else {
        return Err(format!("No game picture is called {which}."));
    };
    let Some(executable) = kept_path(&app)? else { return Ok(None) };
    let Some(folder) = executable.parent() else { return Ok(None) };
    match fs::read(folder.join(name)) {
        Ok(bytes) => Ok(Some(format!("data:image/png;base64,{}", base64(&bytes)))),
        Err(_) => Ok(None),
    }
}

/// The game's name, as its own `MicrosoftGame.Config` gives it
/// (`DefaultDisplayName`), or `None` when no game path is set or the file
/// does not say. The launcher itself names no game.
#[tauri::command]
fn game_name(app: AppHandle) -> Result<Option<String>, String> {
    let Some(executable) = kept_path(&app)? else { return Ok(None) };
    let Some(folder) = executable.parent() else { return Ok(None) };
    let Ok(text) = fs::read_to_string(folder.join("MicrosoftGame.Config")) else { return Ok(None) };
    Ok(display_name(&text))
}

/// `DefaultDisplayName="…"` of a game config, with XML's entities undone.
fn display_name(config: &str) -> Option<String> {
    const KEY: &str = "DefaultDisplayName=\"";
    let start = config.find(KEY)? + KEY.len();
    let end = start + config[start..].find('"')?;
    let name = config[start..end]
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    let name = name.trim().to_string();
    (!name.is_empty()).then_some(name)
}

fn game_title(executable: &Path) -> String {
    let from_config = executable
        .parent()
        .and_then(|folder| fs::read_to_string(folder.join("MicrosoftGame.Config")).ok())
        .and_then(|config| display_name(&config));
    from_config
        .or_else(|| {
            executable
                .file_stem()
                .map(|name| name.to_string_lossy().trim().to_string())
        })
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Game".to_string())
}

/// Standard base64, with padding.
fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[tauri::command]
fn forget_game_path(app: AppHandle) -> Result<(), String> {
    match fs::remove_file(path_file(&app)?) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("Could not forget the game path: {error}")),
    }
}

/// Whether the game the launcher started is still running.
fn running(game: &mut Option<Child>) -> bool {
    let over = match game {
        Some(child) => !matches!(child.try_wait(), Ok(None)),
        None => return false,
    };
    if over {
        *game = None;
    }
    !over
}

#[tauri::command]
// (Asynchronous: on Windows a window made from a synchronous command hangs.)
async fn play_game(
    app: AppHandle,
    game: State<'_, Game>,
    prefix: State<'_, WinePrefix>,
    playtime: State<'_, Playtime>,
) -> Result<String, String> {
    if running(&mut *game.0.lock().map_err(|_| "Could not access the game's state.".to_string())?) {
        return Err("The game is already running.".to_string());
    }
    let victory = victory(&app, kept_settings(&app).crash_diagnostics)?;
    // On Linux, through Proton, in the launcher's own prefix: made ready
    // first, before anything is locked (the first time takes Proton a while,
    // and the launcher's window keeps asking whether the game runs).
    let proton = if cfg!(target_os = "windows") {
        None
    } else {
        let proton = compat::chosen(&kept_settings(&app).proton).ok_or_else(|| {
            "No Proton was found. Install Proton from Steam or GE-Proton in compatibilitytools.d, then choose it in Settings > Compatibility.".to_string()
        })?;
        let data = app
            .path()
            .app_local_data_dir()
            .map_err(|error| format!("Could not find the launcher's data folder: {error}"))?;
        let compat_data = compat::compat_data(&data);
        fs::create_dir_all(&compat_data).map_err(|error| format!("Could not create the Proton prefix: {error}"))?;
        let (at, prefix, exe) = (proton.clone(), compat_data.clone(), victory.clone());
        tauri::async_runtime::spawn_blocking(move || compat::prepare(&at, &prefix, &exe))
            .await
            .map_err(|error| format!("Could not prepare Proton: {error}"))??;
        Some((proton, compat_data))
    };
    let mut game = game.0.lock().map_err(|_| "Could not access the game's state.".to_string())?;
    if running(&mut game) {
        return Err("The game is already running.".to_string());
    }
    let mut playtime = playtime.0.lock().map_err(|_| "Could not access playtime.".to_string())?;
    let playtime_state = loaded_playtime(&app, &mut playtime)?;
    if playtime_state.started_at.is_some() {
        return Err("The previous play session has not finished.".to_string());
    }
    let executable = kept_path(&app)?.ok_or_else(|| "Choose the game's executable first.".to_string())?;
    let title = game_title(&executable);
    // Its output goes to a log beside Northstar's own files.
    let logs = app
        .path()
        .app_local_data_dir()
        .map_err(|error| format!("Could not find the folder for logs: {error}"))?;
    fs::create_dir_all(&logs).map_err(|error| format!("Could not create the folder for logs: {error}"))?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let log = logs.join(format!("play-{stamp}.log"));
    let output = fs::File::create(&log).map_err(|error| format!("Could not create the log: {error}"))?;
    let errors = output.try_clone().map_err(|error| format!("Could not create the log: {error}"))?;
    let mut settings = kept_settings(&app);
    // FSR: the Series X profile at 4K, with AMD's DLL; without the DLL the
    // game starts with its own upscaler.
    let fsr = (settings.upscaler != "off").then(fidelityfx_ready).flatten();
    if fsr.is_some() {
        settings.console = "series-x".to_string();
        settings.output = "3840x2160".to_string();
    }
    // Under Proton (`proton runinprefix victory.exe …`, see
    // [`compat::prepare`]), the paths Northstar is given are as Wine sees
    // them.
    let host_path = |path: &Path| -> std::ffi::OsString {
        if proton.is_some() { compat::windows_path(path).into() } else { path.as_os_str().to_owned() }
    };
    let mut command = match &proton {
        Some((proton, compat_data)) => {
            let mut command = compat::proton_command(proton, compat_data, "runinprefix");
            command.arg(&victory);
            command
        }
        None => Command::new(&victory),
    };
    command
        .arg("run")
        .arg(host_path(&executable))
        .args(["--execute", "--console", settings.console.as_str()]);
    // Only these settings: what the launcher's own environment holds of
    // Northstar's switches is left out.
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("VICTORY_") {
            command.env_remove(name);
        }
    }
    command.envs(SETTINGS.iter().copied());
    // Its window stays out of sight until the splash is done.
    let shown = log.with_extension("shown");
    let _ = fs::remove_file(&shown);
    command.env("VICTORY_START_HIDDEN", host_path(&shown));
    // Under Proton, Northstar's default folders (`%LOCALAPPDATA%\victory`)
    // would be inside the prefix: the translated shaders and the saves are
    // kept in ~/.local/share/victory instead, and outlive a new prefix.
    if proton.is_some()
        && let Some(home) = victory_home()
    {
        for (name, sub) in [("VICTORY_CACHE_DIR", "cache"), ("VICTORY_DATA_DIR", "data")] {
            let dir = home.join(sub);
            fs::create_dir_all(&dir).map_err(|error| format!("Could not create {}: {error}", dir.display()))?;
            command.env(name, host_path(&dir));
        }
    }
    // Over the whole screen; F11 in the game's window changes that.
    command.env("VICTORY_FULLSCREEN", "1");
    command.env("VICTORY_OUTPUT", &settings.output);
    if settings.ports {
        command.envs(PORTS.iter().map(|name| (*name, "1")));
    }
    if settings.water_rays {
        command.env("VICTORY_WATER_RAYS", "1");
    }
    if settings.ray_tracing {
        command.env("VICTORY_BVH_BUILDER", "1");
    }
    if settings.extra_compute {
        command.env("VICTORY_FSPX", "1");
    }
    if settings.crash_diagnostics {
        command.env("VICTORY_D3D12_DRED", "light");
    }
    if settings.memory_saver {
        command.env("VICTORY_WINDOW_BUDGET_MB", "1536");
    }
    if let Some(dir) = &fsr {
        command.env("VICTORY_FSR_4K", &settings.upscaler);
        command.env("VICTORY_FIDELITYFX_DIR", host_path(dir));
        if settings.frame_generation && dir.join("amd_fidelityfx_framegeneration_dx12.dll").is_file() {
            command.env("VICTORY_FRAMEGEN", "1");
        }
    }
    if let Some(dir) = victory.parent() {
        command.current_dir(dir);
    }
    // In a Flatpak, Proton runs on the host (see [`compat::on_host`]).
    let mut command = compat::on_host(command);
    command.stdin(Stdio::null()).stdout(output).stderr(errors);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let child = command.spawn().map_err(|error| format!("Could not start Northstar: {error}"))?;
    *game = Some(child);
    if let Ok(mut running) = prefix.0.lock() {
        *running = proton;
    }
    playtime_state.started_at = Some(std::time::Instant::now());
    drop(playtime);
    drop(game);
    app.state::<DiscordPresence>()
        .update(PresenceActivity::Playing(title));
    // The launcher steps aside while the game runs.
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.minimize();
    }
    show_start(&app, log.clone(), shown);
    Ok(log.display().to_string())
}

#[tauri::command]
fn get_game_running(app: AppHandle, game: State<'_, Game>, playtime: State<'_, Playtime>) -> Result<bool, String> {
    let mut game = game.0.lock().map_err(|_| "Could not access the game's state.".to_string())?;
    let is_running = running(&mut game);
    drop(game);
    if !is_running {
        finish_playtime(&app, &playtime)?;
        app.state::<DiscordPresence>()
            .update(PresenceActivity::Idle);
    }
    Ok(is_running)
}

#[tauri::command]
fn close_game(
    app: AppHandle,
    game: State<'_, Game>,
    prefix: State<'_, WinePrefix>,
    playtime: State<'_, Playtime>,
) -> Result<(), String> {
    let mut game = game.0.lock().map_err(|_| "Could not access the game's state.".to_string())?;
    if let Some(mut child) = game.take() {
        child.kill().map_err(|error| format!("Could not close the game: {error}"))?;
        let _ = child.wait();
    }
    if let Some((proton, compat_data)) = prefix.0.lock().ok().and_then(|mut running| running.take()) {
        compat::end_prefix(&proton, &compat_data);
    }
    drop(game);
    finish_playtime(&app, &playtime)?;
    app.state::<DiscordPresence>()
        .update(PresenceActivity::Idle);
    Ok(())
}

/// Closing the launcher's own window ends the application, the splash
/// window with it.
fn main_closed(window: &tauri::Window, event: &tauri::WindowEvent) {
    if window.label() == "main" && matches!(event, tauri::WindowEvent::Destroyed) {
        window.app_handle().state::<DiscordPresence>().shutdown();
        if let Some(splash) = window.app_handle().get_webview_window(SPLASH) {
            let _ = splash.close();
        }
    }
}

/// Opens `target` (a folder or a page) with the system's own handler.
fn open(target: &std::ffi::OsStr) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let opened = Command::new("explorer.exe").arg(target).spawn();
    #[cfg(not(target_os = "windows"))]
    let opened = {
        let mut command = Command::new("xdg-open");
        compat::host_environment(&mut command);
        command.arg(target);
        compat::on_host(command).spawn()
    };
    opened.map(drop).map_err(|error| format!("Could not open it: {error}"))
}

#[tauri::command]
fn open_game_folder(app: AppHandle) -> Result<(), String> {
    let executable = kept_path(&app)?.ok_or_else(|| "Choose the game's executable first.".to_string())?;
    let folder = executable.parent().ok_or_else(|| "The game path has no folder.".to_string())?;
    open(folder.as_os_str())
}

/// Where a mod is submitted: the section of the contributing guide.
const SUBMIT_MOD_URL: &str = "https://github.com/Zetsukae/Northstar-AMD/blob/development/CONTRIBUTING.md#submitting-a-mod";

/// Opens the contributing guide at its mod section (Mods > Submit my mod).
#[tauri::command]
fn open_submit_mod() -> Result<(), String> {
    open(std::ffi::OsStr::new(SUBMIT_MOD_URL))
}

/// The graphics card the game will run on, for the warning before a launch
/// on a card that is not AMD's.
#[derive(serde::Serialize)]
struct GraphicsCard {
    name: String,
    amd: bool,
}

/// AMD's PCI vendor number.
const AMD: u32 = 0x1002;

/// The card the game will use: on Windows the first hardware adapter by
/// the high-performance preference, as Northstar picks its device; on Linux
/// an AMD card if there is one among the cards the system shows, else the
/// first. None when nothing could be read: then nothing is shown.
#[tauri::command]
fn graphics_card() -> Option<GraphicsCard> {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::Graphics::Dxgi::{
            CreateDXGIFactory2, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_CREATE_FACTORY_FLAGS, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
            IDXGIAdapter1, IDXGIFactory6,
        };
        // SAFETY: plain adapter queries.
        unsafe {
            let factory: IDXGIFactory6 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
            for index in 0.. {
                let adapter: IDXGIAdapter1 =
                    factory.EnumAdapterByGpuPreference(index, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE).ok()?;
                let desc = adapter.GetDesc1().ok()?;
                if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                    continue;
                }
                let name = String::from_utf16_lossy(&desc.Description);
                return Some(GraphicsCard { name: name.trim_end_matches('\0').trim().to_string(), amd: desc.VendorId == AMD });
            }
            None
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let mut vendors: Vec<u32> = std::fs::read_dir("/sys/class/drm")
            .ok()?
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("card") && !entry.file_name().to_string_lossy().contains('-'))
            .filter_map(|entry| std::fs::read_to_string(entry.path().join("device/vendor")).ok())
            .filter_map(|text| u32::from_str_radix(text.trim().trim_start_matches("0x"), 16).ok())
            .collect();
        vendors.sort_by_key(|&vendor| vendor != AMD);
        let vendor = *vendors.first()?;
        const NVIDIA: u32 = 0x10de;
        const INTEL: u32 = 0x8086;
        let name = match vendor {
            AMD => "an AMD graphics card",
            NVIDIA => "an NVIDIA graphics card",
            INTEL => "an Intel graphics card",
            _ => "a graphics card of another maker",
        };
        Some(GraphicsCard { name: name.to_string(), amd: vendor == AMD })
    }
}

/// Opens the Northstar Tavern invite.
#[tauri::command]
fn open_tavern() -> Result<(), String> {
    open(std::ffi::OsStr::new("https://tav.gg/invite/northstar"))
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                if let Err(error) = window.unminimize() {
                    eprintln!("Could not restore the existing launcher window: {error}");
                    return;
                }
                if let Err(error) = window.show() {
                    eprintln!("Could not show the existing launcher window: {error}");
                    return;
                }
                if let Err(error) = window.set_focus() {
                    eprintln!("Could not focus the existing launcher window: {error}");
                }
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .manage(Game(Mutex::new(None)))
        .manage(WinePrefix(Mutex::new(None)))
        .manage(Playtime(Mutex::new(None)))
        .setup(|app| {
            app.manage(DiscordPresence::start());
            Ok(())
        })
        .on_window_event(main_closed)
        .invoke_handler(tauri::generate_handler![
            get_settings,
            set_settings,
            compat::get_compatibility,
            get_game_path,
            set_game_path,
            forget_game_path,
            game_image,
            game_name,
            play_game,
            get_game_running,
            get_playtime,
            close_game,
            open_game_folder,
            open_tavern,
            open_submit_mod,
            graphics_card
        ])
        .run(tauri::generate_context!())
        .expect("error while running the launcher");
}

#[cfg(test)]
mod tests {
    #[test]
    fn default_output_resolution_is_4k() {
        assert_eq!(super::Settings::default().output, "3840x2160");
    }

    #[test]
    fn base64_pads_as_the_standard_says() {
        assert_eq!(super::base64(b"Man"), "TWFu");
        assert_eq!(super::base64(b"Ma"), "TWE=");
        assert_eq!(super::base64(b"M"), "TQ==");
        assert_eq!(super::base64(b""), "");
        assert_eq!(super::base64(&[0xff, 0xfe, 0xfd, 0xfc]), "//79/A==");
    }

    #[test]
    fn the_display_name_comes_from_the_config() {
        let config = r#"<ShellVisuals DefaultDisplayName="Tom &amp; Jerry" Description="x" />"#;
        assert_eq!(super::display_name(config).as_deref(), Some("Tom & Jerry"));
        assert_eq!(super::display_name(r#"<ShellVisuals DefaultDisplayName="" />"#), None);
        assert_eq!(super::display_name("<Game />"), None);
    }
}
