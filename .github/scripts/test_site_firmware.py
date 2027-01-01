#!/usr/bin/env python3
"""Check a built site's firmware rows against the app's download selection rule.

    python3 .github/scripts/test_site_firmware.py SITE_FOLDER
"""
import gzip
import json
import re
import sys
from collections import Counter
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import quote


class FirmwarePage(HTMLParser):
    def __init__(self):
        super().__init__()
        self.all_versions = False
        self.current = None
        self.rows = []
        self.versions = 0

    def handle_starttag(self, tag, attributes):
        attributes = dict(attributes)
        if tag == 'div' and attributes.get('id') == 'version-list':
            self.all_versions = True
        if not self.all_versions:
            return
        if tag == 'li':
            self.current = (attributes['data-version'], attributes['data-product'] or '')
        if tag == 'a' and self.current:
            self.rows.append((*self.current, attributes['href']))
        if tag == 'details':
            self.versions += 1

    def handle_endtag(self, tag):
        if tag == 'li':
            self.current = None
        if tag == 'div' and self.all_versions:
            self.all_versions = False


def address(source, name):
    encoded = quote(name, safe='')
    if '?' in source['address'].partition('{file}')[0]:
        encoded = quote(encoded, safe='')
    return source['address'].replace('{file}', encoded)


def number(version):
    return tuple(int(part) if part.isdigit() else 0 for part in version.split('.'))


root = Path(__file__).resolve().parents[2]
build = Path(sys.argv[1])
models = json.loads((root / 'models/downloads.json').read_text())['models']
profiles = {}
for profile in (root / 'models').glob('*.kdl'):
    code = re.search(r'^model "([^"]+)"', profile.read_text(), re.M)[1]
    profiles[code] = profile.stem
for code, model in models.items():
    selected = {}
    files = {}
    for source in model['sources']:
        for file in source['files']:
            url = address(source, file['name'])
            files[url] = file['name']
            for variant in file['variants']:
                key = (number(variant['version']), variant.get('product', ''))
                # Rust's stable sort keeps the first file on a size tie.
                if key not in selected or file['size'] < selected[key][0]:
                    selected[key] = (file['size'], (variant['version'], variant.get('product', ''), url))
    expected = Counter(row for _, row in selected.values())
    page = build / 'firmware-links' / profiles[code] / 'index.html'
    data = page.read_bytes()
    parsed = FirmwarePage()
    parsed.feed(data.decode())
    assert Counter(parsed.rows) == expected, f'{code}: firmware rows or links differ'
    assert all(count == 1 for count in Counter(parsed.rows).values()), f'{code}: duplicate rows'
    assert list(dict.fromkeys(row[0] for row in parsed.rows)) == sorted({row[0] for row in parsed.rows}, key=number, reverse=True), f'{code}: versions out of order'
    assert parsed.versions == len({row[0] for row in parsed.rows}), f'{code}: missing version sections'
    used = {row[2] for row in parsed.rows}
    dropped = [name for url, name in files.items() if url not in used]
    print(f'{code}: {len(parsed.rows)} variants, {len(used)}/{len(files)} file URLs, {len(data):,} bytes, {len(gzip.compress(data, mtime=0)):,} gzipped')
    if dropped:
        print('  Dropped by the app: ' + ', '.join(dropped))
