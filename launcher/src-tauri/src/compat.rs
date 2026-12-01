//! Linux: Northstar (`victory.exe`) is a Windows program, so the launcher
//! starts it through a Proton found on the PC (Steam's own, or one in a
//! `compatibilitytools.d` folder such as GE-Proton). The player chooses which
//! in Settings > Compatibility; "Automatic" takes the newest.
//!
//! In a Flatpak, Proton, its Python and Steam are the host's, not the
//! sandbox's: the launcher has the host run them (`flatpak-spawn --host`,
//! see [`on_host`]), with the sandbox's paths made the host's.

use std::fs;
use std::path::{Path, PathBuf};

/// A Proton found on the PC.
#[derive(Clone, serde::Serialize)]
pub struct Proton {
    /// Its folder's name, as Steam lists it (`GE-Proton11-12-x86_64`,
    /// `Proton - Experimental`).
    pub name: String,
    /// Its folder, the one holding the `proton` script.
    pub path: String,
    /// When it was built (the first word of its `version` file), to tell
    /// the newest.
    #[serde(skip)]
    built: u64,
}

/// What Settings > Compatibility shows.
#[derive(serde::Serialize)]
pub struct Compatibility {
    /// Whether the launcher runs Northstar through Proton (Linux only).
    pub available: bool,
    /// The Protons found, newest first.
    pub protons: Vec<Proton>,
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// Steam's installations: native, the older `~/.steam` links, Flatpak and
/// Snap. Each once, whatever links lead to it.
pub fn steam_roots() -> Vec<PathBuf> {
    let Some(home) = home() else { return Vec::new() };
    let candidates = [
        home.join(".local/share/Steam"),
        home.join(".steam/steam"),
        home.join(".steam/root"),
        home.join(".var/app/com.valvesoftware.Steam/data/Steam"),
        home.join("snap/steam/common/.local/share/Steam"),
    ];
    unique(candidates.into_iter().filter(|root| root.join("steamapps").is_dir()))
}

/// The canonical form of each path that exists, without repeats.
fn unique(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut seen = Vec::new();
    for path in paths {
        if let Ok(path) = fs::canonicalize(&path)
            && !seen.contains(&path)
        {
            seen.push(path);
        }
    }
    seen
}

/// The libraries a Steam installation lists in `libraryfolders.vdf`
/// (`"path"  "/mnt/games/SteamLibrary"`), itself included.
fn libraries(root: &Path) -> Vec<PathBuf> {
    let mut libraries = vec![root.to_path_buf()];
    if let Ok(text) = fs::read_to_string(root.join("steamapps/libraryfolders.vdf")) {
        for line in text.lines() {
            let mut quoted = line.split('"').skip(1).step_by(2);
            if quoted.next() == Some("path")
                && let Some(path) = quoted.next()
            {
                libraries.push(PathBuf::from(path.replace("\\\\", "\\")));
            }
        }
    }
    libraries
}

/// The folders Protons are installed in.
fn tool_folders() -> Vec<PathBuf> {
    let mut folders = Vec::new();
    for root in steam_roots() {
        folders.push(root.join("compatibilitytools.d"));
        for library in libraries(&root) {
            folders.push(library.join("steamapps/common"));
        }
    }
    if let Some(extra) = std::env::var_os("STEAM_EXTRA_COMPAT_TOOLS_PATHS") {
        folders.extend(std::env::split_paths(&extra));
    }
    // The host's /usr: in a Flatpak, /usr is the runtime's and the host's is
    // under /run/host.
    let root = if in_flatpak() { "/run/host" } else { "" };
    for system in ["/usr/share/steam/compatibilitytools.d", "/usr/local/share/steam/compatibilitytools.d"] {
        folders.push(PathBuf::from(format!("{root}{system}")));
    }
    unique(folders)
}

/// Every Proton found, newest first.
pub fn find() -> Vec<Proton> {
    let mut found: Vec<Proton> = Vec::new();
    let mut seen = Vec::new();
    for folder in tool_folders() {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let Ok(dir) = fs::canonicalize(entry.path()) else { continue };
            if !dir.join("proton").is_file() || seen.contains(&dir) {
                continue;
            }
            let built = fs::read_to_string(dir.join("version"))
                .ok()
                .and_then(|text| text.split_whitespace().next()?.parse().ok())
                .unwrap_or(0);
            found.push(Proton {
                name: entry.file_name().to_string_lossy().into_owned(),
                path: dir.display().to_string(),
                built,
            });
            seen.push(dir);
        }
    }
    found.sort_by(|a, b| b.built.cmp(&a.built).then_with(|| a.name.cmp(&b.name)));
    found
}

#[tauri::command]
pub fn get_compatibility() -> Compatibility {
    let available = cfg!(target_os = "linux");
    Compatibility { available, protons: if available { find() } else { Vec::new() } }
}

/// Whether `path` is a Proton's folder.
pub fn is_proton(path: &str) -> bool {
    !path.is_empty() && Path::new(path).join("proton").is_file()
}

/// The Proton to run with: the one chosen if it is still there, else the
/// newest found.
pub fn chosen(setting: &str) -> Option<PathBuf> {
    if is_proton(setting) {
        return Some(PathBuf::from(setting));
    }
    find().into_iter().next().map(|proton| PathBuf::from(proton.path))
}

/// The Wine prefix Northstar runs in: the launcher's own, under its data
/// folder (`STEAM_COMPAT_DATA_PATH`; Proton fills it on the first run).
pub fn compat_data(data_dir: &Path) -> PathBuf {
    data_dir.join("proton")
}

/// A variable's value without the entries inside `appdir`, or `None` when
/// none is left (the variable is then removed). Unchanged when no entry is
/// inside it.
fn without_appdir(value: &std::ffi::OsStr, appdir: &Path) -> Option<Option<std::ffi::OsString>> {
    let parts: Vec<PathBuf> = std::env::split_paths(value).collect();
    if !parts.iter().any(|part| part.starts_with(appdir)) {
        return None;
    }
    let kept: Vec<PathBuf> = parts
        .into_iter()
        .filter(|part| !part.as_os_str().is_empty() && !part.starts_with(appdir))
        .collect();
    Some(if kept.is_empty() { None } else { std::env::join_paths(kept).ok() })
}

/// Gives a program the launcher starts the PC's own environment, not the
/// one an AppImage's AppRun made for the launcher: `PYTHONHOME` inside the
/// AppImage (with which Proton's Python cannot start: "No module named
/// 'encodings'"), its libraries in `LD_LIBRARY_PATH`, its `bin` in `PATH`,
/// its GTK and GStreamer modules. Every variable that names the AppImage's
/// folder loses those entries, or goes. Outside an AppImage, nothing changes.
pub fn host_environment(command: &mut std::process::Command) {
    let (Some(appdir), Some(_)) = (std::env::var_os("APPDIR"), std::env::var_os("APPIMAGE")) else {
        return;
    };
    let appdir = PathBuf::from(appdir);
    for (key, value) in std::env::vars_os() {
        match without_appdir(&value, &appdir) {
            None => {}
            Some(Some(kept)) => {
                command.env(key, kept);
            }
            Some(None) => {
                command.env_remove(key);
            }
        }
    }
    for key in ["APPDIR", "APPIMAGE", "ARGV0", "OWD"] {
        command.env_remove(key);
    }
}

/// The file Flatpak describes its sandbox in, inside it.
const FLATPAK_INFO: &str = "/.flatpak-info";

/// Whether the launcher runs in a Flatpak.
pub fn in_flatpak() -> bool {
    Path::new(FLATPAK_INFO).is_file()
}

/// Where the sandbox's `/app` is on the host (`app-path` in
/// `/.flatpak-info`).
fn flatpak_app_path() -> Option<PathBuf> {
    let info = fs::read_to_string(FLATPAK_INFO).ok()?;
    info.lines().find_map(|line| line.strip_prefix("app-path=")).map(PathBuf::from)
}

/// A path in the sandbox as the host sees it: the host's own system under
/// `/run/host`, the app's files under `/app` (at `app_path`). Every other
/// path (the home folder, other drives) is the same on both sides, the
/// sandbox being given the host's files.
fn host_path_with(path: &Path, app_path: Option<&Path>) -> PathBuf {
    if let Ok(rest) = path.strip_prefix("/run/host") {
        return Path::new("/").join(rest);
    }
    if let (Some(app), Ok(rest)) = (app_path, path.strip_prefix("/app")) {
        return app.join(rest);
    }
    path.to_path_buf()
}

/// In a Flatpak, `command` as the host runs it (`flatpak-spawn --host`):
/// its program, arguments, environment and folder, each path in them the
/// host's. Variables removed from `command` are not carried over (the host
/// gives its own environment, without the launcher's). Outside a Flatpak,
/// `command` itself.
///
/// Called once `command` is complete, before its stdin, stdout and stderr
/// are given (they are given to `flatpak-spawn`, which hands them on).
pub fn on_host(command: std::process::Command) -> std::process::Command {
    if !in_flatpak() {
        return command;
    }
    let app = flatpak_app_path();
    let host = |value: &std::ffi::OsStr| -> std::ffi::OsString {
        if value.as_encoded_bytes().starts_with(b"/") {
            host_path_with(Path::new(value), app.as_deref()).into_os_string()
        } else {
            value.to_owned()
        }
    };
    let mut spawned = std::process::Command::new("flatpak-spawn");
    spawned.arg("--host");
    if let Some(dir) = command.get_current_dir() {
        let mut option = std::ffi::OsString::from("--directory=");
        option.push(host(dir.as_os_str()));
        spawned.arg(option);
    }
    for (key, value) in command.get_envs() {
        if let Some(value) = value {
            let mut option = std::ffi::OsString::from("--env=");
            option.push(key);
            option.push("=");
            option.push(host(value));
            spawned.arg(option);
        }
    }
    spawned.arg(host(command.get_program()));
    spawned.args(command.get_args().map(host));
    spawned
}

/// The environment every Proton call of the launcher's gets: the PC's own
/// (see [`host_environment`]), its prefix, and Steam's folder (which Proton
/// asks for, even outside Steam).
pub fn proton_command(proton: &Path, compat_data: &Path, verb: &str) -> std::process::Command {
    let mut command = std::process::Command::new(proton.join("proton"));
    host_environment(&mut command);
    command
        .arg(verb)
        .env("STEAM_COMPAT_DATA_PATH", compat_data)
        .env("STEAM_COMPAT_CLIENT_INSTALL_PATH", steam_roots().into_iter().next().unwrap_or_default());
    command
}

/// Makes the prefix ready for `proton`: on the first run, and again when
/// another Proton (or a new version of it) is chosen.
///
/// The game itself is started with `runinprefix`, the one verb that leaves
/// its output to the launcher (`run` goes through Proton's `steam.exe`,
/// which drops it, and the splash needs it to see the first scene). But
/// `runinprefix` skips Proton's setup of the prefix (its DLLs, vkd3d-proton
/// among them), so that is done here with `run`, on a command that ends at
/// once (`victory.exe --version`).
pub fn prepare(proton: &Path, compat_data: &Path, victory: &Path) -> Result<(), String> {
    let marker = compat_data.join("northstar-prepared");
    let stamp = format!(
        "{}\n{}",
        proton.display(),
        fs::read_to_string(proton.join("version")).unwrap_or_default().trim()
    );
    if fs::read_to_string(&marker).is_ok_and(|kept| kept == stamp) {
        return Ok(());
    }
    let mut command = proton_command(proton, compat_data, "run");
    command.arg(victory).arg("--version");
    let output = on_host(command)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output()
        .map_err(|error| format!("Could not start Proton: {error}"))?;
    if !output.status.success() {
        // Its last words say why (a Python error, a missing runtime...).
        let said = String::from_utf8_lossy(&output.stderr);
        let last: Vec<&str> = said.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
        let reason = last[last.len().saturating_sub(2)..].join(" ");
        return Err(format!(
            "Proton could not prepare its prefix in {} ({}){}",
            compat_data.display(),
            output.status,
            if reason.is_empty() { ".".to_string() } else { format!(": {reason}") }
        ));
    }
    fs::write(&marker, stamp).map_err(|error| format!("Could not mark the Proton prefix as ready: {error}"))
}

/// A Linux path as the Windows program sees it: Wine's `Z:` drive is `/`.
pub fn windows_path(path: &Path) -> String {
    format!("Z:{}", path.display().to_string().replace('/', "\\"))
}

/// The `wineserver` of a Proton (newer ones keep Wine in `files`, older ones
/// in `dist`).
pub fn wineserver(proton: &Path) -> Option<PathBuf> {
    ["files/bin/wineserver", "dist/bin/wineserver"]
        .into_iter()
        .map(|at| proton.join(at))
        .find(|path| path.is_file())
}

/// Ends every Windows process of the prefix: killing the `proton` script
/// alone would leave the game running under Wine.
pub fn end_prefix(proton: &Path, compat_data: &Path) {
    let Some(wineserver) = wineserver(proton) else { return };
    let mut command = std::process::Command::new(wineserver);
    host_environment(&mut command);
    command.arg("-k").env("WINEPREFIX", compat_data.join("pfx"));
    let _ = on_host(command).status();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_paths_land_on_the_z_drive() {
        assert_eq!(windows_path(Path::new("/home/a/Game/game.exe")), "Z:\\home\\a\\Game\\game.exe");
    }

    #[test]
    fn the_appimage_entries_leave_the_environment() {
        let appdir = Path::new("/tmp/.mount_North");
        let value = |text: &str| std::ffi::OsString::from(text);
        // Only the AppImage's entries go; the PC's stay, in order.
        assert_eq!(
            without_appdir(&value("/tmp/.mount_North/usr/bin/:/usr/local/bin:/usr/bin"), appdir),
            Some(Some(value("/usr/local/bin:/usr/bin")))
        );
        // Nothing of the PC's left: the variable goes.
        assert_eq!(without_appdir(&value("/tmp/.mount_North/usr/"), appdir), Some(None));
        assert_eq!(without_appdir(&value("/tmp/.mount_North//usr/share/pyshared/:"), appdir), Some(None));
        // A variable that does not name the AppImage is left alone.
        assert_eq!(without_appdir(&value("/usr/share:/usr/local/share"), appdir), None);
        assert_eq!(without_appdir(&value("Adwaita:dark"), appdir), None);
    }

    #[test]
    fn sandbox_paths_become_the_hosts() {
        let app = Path::new("/var/lib/flatpak/app/com.zetsukae.northstarlaunchervi/x86_64/master/abc/files");
        assert_eq!(
            host_path_with(Path::new("/app/bin/victory.exe"), Some(app)),
            app.join("bin/victory.exe")
        );
        assert_eq!(
            host_path_with(Path::new("/run/host/usr/share/steam/compatibilitytools.d/GE"), Some(app)),
            PathBuf::from("/usr/share/steam/compatibilitytools.d/GE")
        );
        // The home folder and other drives are the same on both sides.
        assert_eq!(
            host_path_with(Path::new("/home/a/.local/share/Steam"), Some(app)),
            PathBuf::from("/home/a/.local/share/Steam")
        );
        // Not a prefix by text alone: /application is not /app.
        assert_eq!(host_path_with(Path::new("/application/x"), Some(app)), PathBuf::from("/application/x"));
    }

    #[test]
    fn library_paths_are_read_from_the_vdf() {
        let dir = std::env::temp_dir().join(format!("northstar-vdf-{}", std::process::id()));
        fs::create_dir_all(dir.join("steamapps")).unwrap();
        fs::write(
            dir.join("steamapps/libraryfolders.vdf"),
            "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"/mnt/games/SteamLibrary\"\n\t\t\"label\"\t\t\"\"\n\t}\n}\n",
        )
        .unwrap();
        let found = libraries(&dir);
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found, vec![dir.clone(), PathBuf::from("/mnt/games/SteamLibrary")]);
    }
}
