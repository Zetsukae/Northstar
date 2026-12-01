#!/usr/bin/env bash
# Builds the launcher's Flatpak bundle from a launcher built for Linux and
# Northstar's victory.exe, on GNOME's runtime (which has the WebKitGTK 4.1 the
# launcher links to). Nothing is compiled here, so the SDK is not needed:
# only the runtime, installed from Flathub.
#
#   launcher/flatpak/build.sh <northstar-launcher-vi> <victory.exe> <out.flatpak>
#
# In the sandbox the launcher has the host run Proton (flatpak-spawn --host,
# hence org.freedesktop.Flatpak), and sees the host's files (Steam's
# libraries, the game wherever it is, ~/.local/share/victory).
set -euo pipefail

id=com.zetsukae.northstarlaunchervi
runtime=org.gnome.Platform
runtime_version=51

if [[ $# -ne 3 ]]; then
  echo "usage: $0 <northstar-launcher-vi> <victory.exe> <out.flatpak>" >&2
  exit 2
fi
here=$(cd "$(dirname "$0")" && pwd)
icons="$here/../src-tauri/icons"
launcher=$(realpath "$1")
victory=$(realpath "$2")
out=$(realpath -m "$3")

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

flatpak build-init "$work/app" "$id" "$runtime" "$runtime" "$runtime_version"
files="$work/app/files"
# victory.exe beside the launcher, where it looks first.
install -Dm755 "$launcher" "$files/bin/northstar-launcher-vi"
install -Dm755 "$victory" "$files/bin/victory.exe"
# The menu entry (written here: the asset policy keeps .desktop files out of
# the repository's allowed types).
install -d "$files/share/applications"
cat > "$files/share/applications/$id.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Northstar Launcher
Comment=Play with Northstar
Exec=northstar-launcher-vi
Icon=$id
Categories=Game;
Terminal=false
StartupWMClass=northstar-launcher-vi
DESKTOP
install -Dm644 "$icons/32x32.png" "$files/share/icons/hicolor/32x32/apps/$id.png"
install -Dm644 "$icons/128x128.png" "$files/share/icons/hicolor/128x128/apps/$id.png"
install -Dm644 "$icons/128x128@2x.png" "$files/share/icons/hicolor/256x256/apps/$id.png"

flatpak build-finish "$work/app" \
  --command=northstar-launcher-vi \
  --share=ipc \
  --share=network \
  --socket=wayland \
  --socket=fallback-x11 \
  --device=dri \
  --filesystem=host \
  --filesystem=~/.var/app/com.valvesoftware.Steam:ro \
  --filesystem=xdg-run/discord-ipc-0 \
  --talk-name=org.freedesktop.Flatpak

flatpak build-export "$work/repo" "$work/app"
# Installing the bundle fetches GNOME's runtime from Flathub if it is missing.
flatpak build-bundle "$work/repo" "$out" "$id" \
  --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo
echo "Built $out"
