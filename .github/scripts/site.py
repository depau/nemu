#!/usr/bin/env python3
"""Puts the website together: docs/site, the phones from docs/ and models/, the licences of its fonts, and what the latest release has.

    gh release view -R depau/nemu --json tagName,publishedAt,assets > release.json
    .github/scripts/site.py release.json FOLDER

Fails if a page links to a file that the release does not have.
"""
import html
import json
import re
import shutil
import sys
from datetime import datetime
from pathlib import Path

root = Path(__file__).resolve().parents[2]
docs = root / "docs"
release, to = json.loads(Path(sys.argv[1]).read_text()), Path(sys.argv[2])
tag = release["tagName"]
version = tag.removeprefix("v")
date = datetime.fromisoformat(release["publishedAt"])
sizes = {asset["name"]: asset["size"] for asset in release["assets"]}

shutil.copytree(docs / "site", to, dirs_exist_ok=True)
(to / "phones").mkdir(exist_ok=True)
for picture in ["pictures/3310.png", "pictures/3410.png", "pictures/2700-classic.png"]:
    shutil.copy(docs / picture, to / "phones")
for licence in (docs / "licenses").glob("OFL-*.txt"):
    shutil.copy(licence, to / "fonts")

# The page of specs: each phone with its file and, if there is one, its skin. The names are in the files.
models = {model.stem: model for model in sorted((root / "models").glob("*.kdl"))}
names = {stem: html.escape(re.search(r'^model .*\bname="([^"]+)"', model.read_text(), re.M)[1]) for stem, model in models.items()}
names = dict(sorted(names.items(), key=lambda phone: phone[1]))
skins = [stem for stem in models if (docs / "design" / f"{stem}.svg").exists()]
(to / "specs" / "models").mkdir(exist_ok=True)
for model in models.values():
    shutil.copy(model, to / "specs" / "models")
for stem in skins:
    shutil.copy(docs / "design" / f"{stem}.svg", to / "phones")
page = to / "specs" / "index.html"
page.write_text(page.read_text()
    .replace("@PHONES@", "".join(f'<li><a href="?phone={stem}">{name}</a></li>' for stem, name in names.items()))
    .replace("@FILES@", "".join(f'<li><a href="models/{stem}.kdl">{name}</a></li>' for stem, name in names.items()))
    .replace("@SKINS@", " ".join(skins)))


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
