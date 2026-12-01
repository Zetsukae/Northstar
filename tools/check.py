"""Checks the mods branch: every mod's folder and manifest, and the index.

Run from the branch's root: `python tools/check.py`. Exits non-zero, with
every problem found, if anything is wrong. CI runs it on every pull request
(.github/workflows/check.yml). It catches what can be told from the files;
the review catches the rest (see README.md).
"""

import json
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
MODS = os.path.join(ROOT, "mods")
ID = re.compile(r"^[a-z0-9]+(-[a-z0-9]+)*$")
VERSION = re.compile(r"^\d+\.\d+\.\d+$")
FIELDS = ["id", "name", "version", "author", "description", "license", "northstar", "files"]
MOST_FILE = 25 << 20
MOST_MOD = 100 << 20

# Formats a mod may not hold: programs and archives (README.md).
FORBIDDEN_MAGIC = [
    (b"MZ", "a Windows program or DLL"),
    (b"\x7fELF", "a Linux program"),
    (b"PK\x03\x04", "a zip archive"),
    (b"7z\xbc\xaf", "a 7-zip archive"),
    (b"Rar!", "a rar archive"),
    (b"MSCF", "a cabinet archive"),
    (b"\xd0\xcf\x11\xe0", "an installer (MSI)"),
    (b"DXBC", "a compiled shader container (the game's kind)"),
]
FORBIDDEN_EXTENSIONS = {
    ".exe", ".dll", ".sys", ".bat", ".cmd", ".ps1", ".vbs", ".msi", ".scr",
    ".zip", ".7z", ".rar", ".cab",
}
# What may sit at the branch's root.
ROOT_ENTRIES = {".git", ".github", ".gitattributes", "README.md", "index.json", "mods", "tools"}


def check() -> list[str]:
    problems = []
    for entry in os.listdir(ROOT):
        if entry not in ROOT_ENTRIES:
            problems.append(f"{entry}: only mods/, tools/, index.json and README.md belong at the root")
    try:
        with open(os.path.join(ROOT, "index.json"), encoding="utf-8") as f:
            index = json.load(f)
    except (OSError, ValueError) as e:
        return problems + [f"index.json: unreadable ({e})"]
    listed = {}
    for item in index.get("mods", []):
        mod_id = item.get("id")
        if mod_id in listed:
            problems.append(f"index.json: {mod_id} listed twice")
        listed[mod_id] = item
    folders = sorted(os.listdir(MODS)) if os.path.isdir(MODS) else []
    for mod_id in folders:
        path = os.path.join(MODS, mod_id)
        if not os.path.isdir(path):
            problems.append(f"mods/{mod_id}: only folders belong in mods/")
            continue
        problems += check_mod(mod_id, path, listed.get(mod_id))
    for mod_id in listed:
        if mod_id not in folders:
            problems.append(f"index.json: {mod_id} has no folder in mods/")
    return problems


def check_mod(mod_id: str, path: str, listed: dict | None) -> list[str]:
    where = f"mods/{mod_id}"
    problems = []
    if not ID.match(mod_id):
        problems.append(f"{where}: the id is lowercase letters, digits and dashes")
    for name in ["mod.json", "README.md", "LICENSE"]:
        if not os.path.isfile(os.path.join(path, name)):
            problems.append(f"{where}: {name} is missing")
    try:
        with open(os.path.join(path, "mod.json"), encoding="utf-8") as f:
            manifest = json.load(f)
    except (OSError, ValueError) as e:
        return problems + [f"{where}/mod.json: unreadable ({e})"]
    for field in FIELDS:
        if not manifest.get(field):
            problems.append(f"{where}/mod.json: {field} is missing or empty")
    if manifest.get("id") != mod_id:
        problems.append(f"{where}/mod.json: id is not the folder's name")
    for field in ["version", "northstar"]:
        if manifest.get(field) and not VERSION.match(str(manifest[field])):
            problems.append(f"{where}/mod.json: {field} is not x.y.z")
    if listed is None:
        problems.append(f"{where}: not listed in index.json")
    else:
        for field in ["name", "version"]:
            if listed.get(field) != manifest.get(field):
                problems.append(f"index.json: {mod_id}'s {field} is not its mod.json's")
    # Every file: listed, small enough, of a kind a mod may hold.
    found = []
    total = 0
    for folder, _, names in os.walk(path):
        for name in names:
            full = os.path.join(folder, name)
            relative = os.path.relpath(full, path).replace(os.sep, "/")
            size = os.path.getsize(full)
            total += size
            if size > MOST_FILE:
                problems.append(f"{where}/{relative}: {size >> 20} MB, more than 25 MB")
            if os.path.splitext(name)[1].lower() in FORBIDDEN_EXTENSIONS:
                problems.append(f"{where}/{relative}: programs, scripts and archives are not accepted")
            with open(full, "rb") as f:
                head = f.read(32)
            for magic, what in FORBIDDEN_MAGIC:
                if head.startswith(magic):
                    problems.append(f"{where}/{relative}: {what}, which a mod may not hold")
            if relative.startswith("files/"):
                found.append(relative)
    if total > MOST_MOD:
        problems.append(f"{where}: {total >> 20} MB in all, more than 100 MB")
    declared = manifest.get("files") or []
    for missing in sorted(set(declared) - set(found)):
        problems.append(f"{where}/mod.json: {missing} is listed but not there")
    for extra in sorted(set(found) - set(declared)):
        problems.append(f"{where}/{extra}: not listed in mod.json's files")
    return problems


if __name__ == "__main__":
    found = check()
    for problem in found:
        print(problem)
    if found:
        sys.exit(1)
    print("mods: all good")
