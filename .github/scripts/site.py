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
from urllib.parse import quote, urlsplit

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


def said(stem, pattern):
    return html.escape(re.search(rf'^model {pattern}', models[stem].read_text(), re.M)[1])


names = {stem: said(stem, r'.*\bname="([^"]+)"') for stem in models}
names = dict(sorted(names.items(), key=lambda phone: phone[1]))
skins = [stem for stem in models if (docs / "design" / f"{stem}.svg").exists()]
downloads = json.loads((root / "models" / "downloads.json").read_text())["models"]
firmware = {stem: downloads[code] for stem in models if (code := html.unescape(said(stem, r'"([^"]+)"'))) in downloads}
(to / "specs" / "models").mkdir(exist_ok=True)
for model in models.values():
    shutil.copy(model, to / "specs" / "models")
for stem in skins:
    shutil.copy(docs / "design" / f"{stem}.svg", to / "phones")


def card(stem):
    family = said(stem, r'.*\bfamily="([^"]+)"')
    front = f'<img src="../phones/{stem}.svg" alt="" loading="lazy">' if stem in skins else ""
    return (f'<li data-family="{family}"><a href="?phone={stem}"><span class="face{"" if front else " empty"}">{front}</span>'
        f'<b>{names[stem]}</b> <span>{said(stem, chr(34) + "([^" + chr(34) + "]+)")}</span> <span class="family">{family}</span></a></li>')


page = to / "index.html"
text = page.read_text()
strange = [stem for stem in re.findall(r'href="specs/\?phone=([^"]+)"', text) if stem not in models]
if strange:
    sys.exit(f"{page}: no such phone: {', '.join(strange)}")
page.write_text(text.replace("@COUNT@", str(len(models))))
page = to / "specs" / "index.html"
page.write_text(page.read_text()
    .replace("@PHONES@", "\n".join(map(card, names)))
    .replace("@FILES@", "".join(f'<li><a href="models/{stem}.kdl">{name}</a></li>' for stem, name in names.items()))
    .replace("@SKINS@", " ".join(skins))
    .replace("@FIRMWARE@", " ".join(firmware))
    .replace("@FIRMWARE_FILES@", "".join(f'<li><a href="../firmware-links/{stem}/">{names[stem]} firmware</a></li>' for stem in firmware)))


# English language names, with the same everyday names as the app's Languages.kt.
language_names = dict(pair.split(":", 1) for pair in (
    "af:Afrikaans|am:Amharic|ar:Arabic|as:Assamese|az:Azerbaijani|be:Belarusian|bg:Bulgarian|bn:Bengali|"
    "bn-BD:Bengali (Bangladesh)|bs:Bosnian|ca:Catalan|cs:Czech|da:Danish|de:German|el:Greek|en:English|"
    "en-US:English (United States)|es:Spanish|es-US:Spanish (United States)|et:Estonian|eu:Basque|fa:Persian|"
    "fi:Finnish|fr:French|fr-CA:French (Canada)|gl:Galician|gu:Gujarati|ha:Hausa|he:Hebrew|hi:Hindi|hr:Croatian|"
    "hu:Hungarian|hy:Armenian|id:Indonesian|ig:Igbo|is:Icelandic|it:Italian|ka:Georgian|kk:Kazakh|km:Khmer|"
    "kn:Kannada|ks:Kashmiri|ky:Kyrgyz|ln:Lingala|lt:Lithuanian|lv:Latvian|mk:Macedonian|ml:Malayalam|"
    "mn:Mongolian|mr:Marathi|ms:Malay|nb:Norwegian Bokmål|nl:Dutch|or:Odia|pa:Punjabi|pl:Polish|ps:Pashto|"
    "pt:Portuguese|pt-BR:Portuguese (Brazil)|ro:Romanian|ru:Russian|si:Sinhala|sk:Slovak|sl:Slovenian|"
    "sq:Albanian|sr:Serbian|st:Southern Sotho|sv:Swedish|sw:Swahili|ta:Tamil|te:Telugu|tg:Tajik|th:Thai|"
    "tk:Turkmen|tl:Tagalog|tr:Turkish|uk:Ukrainian|ur:Urdu|uz:Uzbek|vi:Vietnamese|xh:Xhosa|yo:Yoruba|"
    "zh-CN:Chinese (simplified)|zh-HK:Chinese (Hong Kong)|zh-TW:Chinese (traditional)|zu:Zulu"
).split("|"))


def download_address(source, file):
    name = quote(file["name"], safe="")
    if "?" in source["address"].split("{file}")[0]:
        name = quote(name, safe="")
    return source["address"].replace("{file}", name)


def version_key(number):
    # Like downloads::order: numeric components, not alphabetical order.
    return tuple(int(part) if part.isdigit() else 0 for part in number.split("."))


def firmware_rows(model):
    # Like downloads::variants: stable order, smallest file for each version and product.
    rows = [(variant, file, source) for source in model["sources"] for file in source["files"] for variant in file["variants"]]
    rows.sort(key=lambda row: row[1]["size"])
    chosen = {}
    for row in rows:
        variant = row[0]
        chosen.setdefault((version_key(variant["version"]), variant.get("product", "")), row)
    rows = sorted(chosen.values(), key=lambda row: row[0].get("product", ""))
    return sorted(rows, key=lambda row: version_key(row[0]["version"]), reverse=True)


def language_list(tags):
    return sorted((language_names.get(tag, tag) for tag in tags), key=lambda name: (not name.startswith("English"), name))


def firmware_size(count):
    # The same rounding and units as Add firmware.
    if count < 9_950_000:
        tenths = (count + 50_000) // 100_000
        return f"{tenths // 10}.{tenths % 10} MB"
    return f"{(count + 500_000) // 1_000_000} MB"


def firmware_row(row, model, suggested=False, first=False):
    variant, file, source = row
    number, product = variant["version"], variant.get("product", "")
    changed = file.get("changed")
    note = model.get("versions", {}).get(number, {}).get("note", "")
    languages = language_list(variant.get("languages", []))
    text = [f'<p class="languages">{html.escape(", ".join(languages) or "Languages not listed")}</p>']
    if suggested:
        badge = "Changed" if changed else "Suggested" if first else ""
        text.insert(0, f'<h3>{html.escape(number)}{f" <span class=badge>{badge}</span>" if badge else ""}</h3>')
        if note:
            text.append(f'<p>{html.escape(note)}</p>')
    if changed:
        by = f'By {changed["by"]}' + (f', from {changed["from"]}' if changed["from"] != number else "")
        text.append(f'<p>{html.escape(by)}</p>')
    if variant.get("description") or len(product) > 1:
        description = " · ".join(filter(None, [product if len(product) > 1 else "", variant.get("description")]))
        text.append(f'<p class="quiet">{html.escape(description)}</p>')
    if variant.get("games"):
        games = sorted(variant["games"], key=lambda game: not game.startswith("Snake"))
        text.append(f'<p class="games">{html.escape(", ".join(games))}</p>')
    host = urlsplit(source["address"]).hostname
    account = "Needs a free account there." if source.get("account") else "No account needed."
    text.append(f'<p class="get-file"><a href="{html.escape(download_address(source, file))}" rel="noreferrer nofollow">From {html.escape(host)}</a> <span>{firmware_size(file["size"])}</span></p>')
    text.append(f'<p class="quiet file-name">{html.escape(file["name"])}</p>')
    # Above the versions, one line says it for all.
    if suggested or not source.get("account"):
        text.append(f'<p class="quiet">{account}</p>')
    if file["name"].lower().endswith(".rar"):
        text.append('<p class="quiet">Unpack the .rar file, then choose the files inside.</p>')
    elif suggested and file["name"].lower().endswith(".exe"):
        text.append('<p class="quiet">The file is a Windows program (.exe). Nemu only reads it.</p>')
    elif suggested:
        text.append('<p class="quiet">Choose this file in Nemu. No unpacking needed.</p>')
    return (f'<li data-version="{html.escape(number)}" data-product="{html.escape(product)}" '
        f'data-languages="{html.escape(" ".join(variant.get("languages", [])))}">{"".join(text)}</li>')


template = (docs / "site" / "firmware-links" / "phone.html").read_text()
(to / "firmware-links" / "phone.html").unlink()
for stem, model in firmware.items():
    rows = firmware_rows(model)
    by_id = {" ".join(filter(None, [row[0].get("product", ""), row[0]["version"]])): row for row in rows}
    suggested = [by_id[identifier] for identifier in model.get("suggested", [])]
    suggestions = "".join(firmware_row(row, model, suggested=True, first=i == 0) for i, row in enumerate(suggested))
    versions = []
    for number in dict.fromkeys(row[0]["version"] for row in rows):
        its = [row for row in rows if row[0]["version"] == number]
        info = model.get("versions", {}).get(number, {})
        tags = {tag for row in its for tag in row[0].get("languages", [])}
        count = f'{len(tags)} language{"s" if len(tags) != 1 else ""}' if tags else "Languages not listed"
        day = info.get("date")
        when = f'<time datetime="{html.escape(day)}">{datetime.fromisoformat(day):%d %b %Y}</time>' if day else "Date not listed"
        special = info.get("note", "")
        if not special and all(row[1].get("changed") for row in its):
            special = "Changed. " + its[0][0].get("description", "")
        versions.append(f'<details class="version"><summary><h3>{html.escape(number)}'
            f'<span>{when} · {count}</span>{f"<span>{html.escape(special)}</span>" if special else ""}</h3></summary>'
            f'<ul>{"".join(firmware_row(row, model) for row in its)}</ul></details>')
    tags = sorted({tag for row in rows for tag in row[0].get("languages", [])}, key=lambda tag: language_names.get(tag, tag))
    options = "".join(f'<option value="{html.escape(tag)}">{html.escape(language_names.get(tag, tag))}</option>' for tag in tags)
    text = template.replace("@NAME@", names[stem]).replace("@STEM@", stem)
    accounts = sorted({urlsplit(row[2]["address"]).hostname for row in rows if row[2].get("account")})
    about = f'Files from {" and ".join(accounts)} need a free account there. ' if accounts else ""
    if any(row[1]["name"].lower().endswith(".exe") for row in rows):
        about += "An .exe is a Windows program. Nemu only reads it."
    text = text.replace("@ABOUT@", f'<p class="quiet">{about}</p>' if about else "")
    text = text.replace("@SUGGESTED@", suggestions).replace("@VERSIONS@", "".join(versions)).replace("@LANGUAGES@", options)
    folder = to / "firmware-links" / stem
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "index.html").write_text(text)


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
