#!/usr/bin/env python3
"""Puts the website together: docs/site, the phones from docs/, the licences of its fonts, and what the latest release has.

    gh release view -R depau/nemu --json tagName,publishedAt,assets > release.json
    .github/scripts/site.py release.json FOLDER

Fails if a page links to a file that the release does not have.
"""
import json
import re
import shutil
import sys
from datetime import datetime
from pathlib import Path

docs = Path(__file__).resolve().parents[2] / "docs"
release, to = json.loads(Path(sys.argv[1]).read_text()), Path(sys.argv[2])
tag = release["tagName"]
version = tag.removeprefix("v")
date = datetime.fromisoformat(release["publishedAt"])
sizes = {asset["name"]: asset["size"] for asset in release["assets"]}

shutil.copytree(docs / "site", to, dirs_exist_ok=True)
(to / "phones").mkdir(exist_ok=True)
for picture in ["design/nhm5.svg", "pictures/3310.png", "pictures/3410.png", "pictures/2700-classic.png"]:
    shutil.copy(docs / picture, to / "phones")
for licence in (docs / "licenses").glob("OFL-*.txt"):
    shutil.copy(licence, to / "fonts")


def size(ending):
    return f"{round(sizes[f'nemu-{version}{ending[1]}'] / 1e6)}\u00a0MB"


for page in [to / "index.html", to / "download" / "index.html"]:
    text = page.read_text()
    text = re.sub(r"@SIZE ([\w.-]+)@", size, text)
    text = text.replace("@VERSION@", version).replace("@DATE@", f"{date.day} {date:%B %Y}")
    missing = [name for name in re.findall(r"/releases/download/[^/]+/([^\"]+)", text) if name not in sizes]
    if missing:
        sys.exit(f"{page}: not in {tag}: {', '.join(missing)}")
    page.write_text(text)
