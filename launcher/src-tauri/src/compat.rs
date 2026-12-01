//! Linux: Northstar (`victory.exe`) is a Windows program, so the launcher
//! starts it through a Proton found on the PC (Steam's own, or one in a
//! `compatibilitytools.d` folder such as GE-Proton). The player chooses which
//! in Settings > Compatibility; "Automatic" takes the newest.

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
    for system in ["/usr/share/steam/compatibilitytools.d", "/usr/local/share/steam/compatibilitytools.d"] {
        folders.push(PathBuf::from(system));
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

/// The environment every Proton call of the launcher's gets: its prefix, and
/// Steam's folder (which Proton asks for, even outside Steam).
pub fn proton_command(proton: &Path, compat_data: &Path, verb: &str) -> std::process::Command {
    let mut command = std::process::Command::new(proton.join("proton"));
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
    let status = proton_command(proton, compat_data, "run")
        .arg(victory)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|error| format!("Could not start Proton: {error}"))?;
    if !status.success() {
        return Err(format!("Proton could not prepare its prefix in {} ({status}).", compat_data.display()));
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
    let _ = std::process::Command::new(wineserver)
        .arg("-k")
        .env("WINEPREFIX", compat_data.join("pfx"))
        .status();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_paths_land_on_the_z_drive() {
        assert_eq!(windows_path(Path::new("/home/a/Game/game.exe")), "Z:\\home\\a\\Game\\game.exe");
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
