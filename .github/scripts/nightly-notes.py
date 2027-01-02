#!/usr/bin/env python3
"""The notes of the nightly build: what is new since the last release, and links to the files in the folder that is given.

After generate-release-notes.sh of Loak, https://github.com/loakapp/loak.
"""
import os
import re
import subprocess
import sys

REPO = "https://github.com/depau/nemu"
GROUPS = {"feat": "New", "fix": "Fixed", "perf": "Faster"}
ELSEWHERE = {"site", "docs", "web", "ci"}  # not in these files
MOST = 30
FILES = [
    ("Android", [("APK", ".apk")], None),
    ("Windows", [("installer", "-win-x86_64.msi"), ("ZIP", "-win-x86_64.zip")], [("installer", "-win-arm64.msi"), ("ZIP", "-win-arm64.zip")]),
    ("macOS", [("DMG", "-mac-x86_64.dmg"), ("ZIP", "-mac-x86_64.zip")], [("DMG", "-mac-arm64.dmg"), ("ZIP", "-mac-arm64.zip")]),
    *[("Linux", *[[(name, f"-linux-{arch}{end}") for name, end in (
        ("Flatpak", ".flatpak"), ("AppImage", ".AppImage"), ("deb", ".deb"), ("rpm", ".rpm"), ("tar.gz", ".tar.gz"))]
        for arch in ("x86_64", "aarch64")])],
]


def git(*words):
    return subprocess.run(["git", *words], capture_output=True, text=True, check=True, env={**os.environ, "TZ": "UTC"}).stdout.strip()


def cell(folder, files):
    there = [f"[{name}]({REPO}/releases/download/nightly/nemu-nightly{end})"
             for name, end in files or [] if os.path.exists(f"{folder}/nemu-nightly{end}")]
    return " · ".join(there) or ("" if files is None else "not this time")


def main(folder):
    release = git("describe", "--tags", "--abbrev=0", "--match", "v[0-9]*")
    commit, short, date = git("log", "-1", "--date=format-local:%Y-%m-%d", "--format=%H %h %cd").split()
    print(f"The newest changes, from {date}, commit [{short}]({REPO}/commit/{commit}). "
          "Nemu Nightly is installed beside Nemu and has its own phones.")
    changes = {kind: [] for kind in GROUPS}
    taken_out = set()
    for subject in git("log", "--no-merges", "--format=%s", f"{release}..HEAD").splitlines():
        found = re.fullmatch(r"(\w+)(?:\(([^)]*)\))?!?: (.+)", subject)
        if found and found[1] == "revert":
            taken_out.add(found[3])
        elif found and found[3] in taken_out:
            taken_out.remove(found[3])
        elif found and found[1] in changes and found[2] not in ELSEWHERE:
            changes[found[1]].append(found[3][0].upper() + found[3][1:])
    for kind, heading in GROUPS.items():
        if changes[kind]:
            print(f"\n### {heading} since {release[1:]}\n")
            print("\n".join(f"- {change}" for change in changes[kind][:MOST]))
            if len(changes[kind]) > MOST:
                print(f"- and {len(changes[kind]) - MOST} more")
    print(f"\n[All changes]({REPO}/compare/{release}...{commit})")
    print("\n### Files\n\n| | Intel, AMD | ARM |\n|---|---|---|")
    for system, intel, arm in FILES:
        # There is only one for Android.
        print(f"| **{system}** | {cell(folder, intel if arm else None)} | {cell(folder, arm or intel)} |")
    print(f"\n[Checksums]({REPO}/releases/download/nightly/SHA256SUMS)")


if __name__ == "__main__":
    main(sys.argv[1])
