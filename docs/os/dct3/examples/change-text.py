#!/usr/bin/env python3
"""Change a text string inside a DCT3 PPM language pack.

The PPM pack starts at flash offset 0x140000. Its chunks are chained by
length: each chunk is

    u32 sum | u32 length | 4-byte tag | 8-byte id | sub-entries

and the chunk sum is the 32-bit sum of big-endian words from +4 to the end,
with the sum word itself first. Inside the TEXT chunk, each language is a
sub-entry

    u32 id | u32 length | 4-byte name | 4-byte flags | body

and the body starts with an encoding word (8-bit or Unicode), then a table of
one-byte string lengths ended by 0xFF, then the strings one after another.

This tool finds a string by its exact old bytes and replaces it with a new
string of the SAME length, or, if the new string is shorter, pads it with
spaces to the old length. A longer new string is refused, because it would
shift every following string and resize the whole chunk: the flash is not a
file, bytes have nowhere to move to. It then recomputes the sum of the chunk,
writes a new file and prints what it did. Your original is only read.

The sum of the program is not touched: it covers the bytes from 0x24 to the
language pack, and a text is behind them.

Usage: change-text.py <flash.fls> <output.fls> <old-string> <new-string> [language]
       language: name of a language block such as ENGL, needed only if more
       than one block has the string

Only strings encoded as single bytes can be replaced. Strings in the Unicode
table (encoding word 0x8800) are two bytes per character and do not match.
"""

import struct
import sys

PPM = 0x140000  # flash offset of the PPM pack in >=05.57 3310 images


class Skip(Exception):
    """This language does not hold the string; keep looking."""


def fail(message):
    print(f"change-text: {message}", file=sys.stderr)
    sys.exit(1)


def words(data, start, end):
    """Big-endian 32-bit words covering [start, end), end - start made even in 4s."""
    if (end - start) % 4:
        fail(f"chunk at {start:#x} is not a whole number of words")
    for at in range(start, end, 4):
        yield at, struct.unpack_from(">I", data, at)[0]


def find_text_chunk(data):
    """Walk the chunk chain from the PPM header and return the TEXT chunk offset."""
    at = PPM + 0x2C  # the DCT3 header is 0x2C bytes, the first chunk follows
    while True:
        if at + 0x14 > len(data):
            fail("chunk chain runs past the end of the file, not a PPM image?")
        length = struct.unpack_from(">I", data, at + 4)[0]
        tag = data[at + 8:at + 12]
        if tag == b"TEXT":
            return at
        if tag == b"DUMF" or length == 0:
            fail("no TEXT chunk in this pack")
        at += length


def languages(data, text_at):
    """Yield the offset of every sub-entry inside the TEXT chunk."""
    at = text_at + 0x14
    end = text_at + struct.unpack_from(">I", data, text_at + 4)[0]
    while at + 0x10 <= end:
        sub_id, length = struct.unpack_from(">II", data, at)
        if sub_id == 0 or length < 0x10:
            break  # the closing sub-entry
        yield at, data[at + 8:at + 12].decode("latin-1")
        at += length


def replace(data, old, new, language=None):
    """Find the old bytes in an ordinary byte-coded language and swap them."""
    text_at = find_text_chunk(data)
    if language is not None:
        found = [at for at, name in languages(data, text_at) if name == language]
        if not found:
            fail(f"no language {language!r} in the TEXT chunk")
        lang_at = found[0]
        try:
            name, offset = swap_in_language(data, lang_at, old, new)
        except Skip as reason:
            fail(str(reason))
        return (text_at, lang_at, name, offset)
    hits = []
    for lang_at, name in languages(data, text_at):
        try:
            swap_name, offset = swap_in_language(data, lang_at, old, new)
            hits.append((lang_at, swap_name, offset))
        except Skip:
            pass
    if not hits:
        fail(f"{old!r} not found in any language of the TEXT chunk")
    if len(hits) > 1:
        fail(f"{old!r} appears in {len(hits)} languages: "
             + ", ".join(name for _, name, _ in hits)
             + "; name the language to pick one")
    lang_at, name, offset = hits[0]
    return (text_at, lang_at, name, offset)


def swap_in_language(data, lang_at, old, new):
    """Search one sub-entry and write the change. Returns (name, offset)."""
    name = data[lang_at + 8:lang_at + 12].decode("latin-1")
    length = struct.unpack_from(">I", data, lang_at + 4)[0]
    if length < 0x18:
        raise Skip(f"{name} is not a language section")
    # The length table ends at the first 0xFF after the encoding word; the
    # strings follow, one after another with no separators, until the end of
    # the sub-entry. The phone looks strings up through that length table, so
    # a name to show can sit before or after the table-run boundary: search
    # the whole strings region for the old bytes.
    table_at = lang_at + 0x14
    strings_at = table_at
    while data[strings_at] != 0xFF:
        strings_at += 1
    strings_at += 1
    end = min(lang_at + length, len(data))
    hits = []
    at = strings_at
    while True:
        found = data.find(old, at, end)
        if found < 0:
            break
        hits.append(found)
        at = found + 1
    if not hits:
        raise Skip(f"{old!r} not in {name}")
    if len(hits) > 1:
        raise Skip(f"{old!r} appears {len(hits)} times in {name}")
    # Special text sections (COMM, and the like) do not follow the string
    # table grammar; they are skipped by the caller, and only a language
    # section with exactly one hit is patched.
    offset = hits[0]
    if len(new) > len(old):
        fail(f"the new string is longer than the old one; a longer string "
             "would shift every following string and resize the chunk, and "
             "in a flash that has nowhere to go, so the change is refused")
    data[offset:offset + len(old)] = new.ljust(len(old), b" ")
    return name, offset


def fix_chunk_sum(data, text_at):
    length = struct.unpack_from(">I", data, text_at + 4)[0]
    total = 0
    for _, word in words(data, text_at + 4, text_at + length):
        total = (total + word) & 0xFFFFFFFF
    struct.pack_into(">I", data, text_at, total)
    return total


def main():
    if len(sys.argv) not in (5, 6):
        sys.exit(__doc__)
    source, target = sys.argv[1:3]
    old, new = (text.encode("latin-1") for text in sys.argv[3:5])
    language = sys.argv[5] if len(sys.argv) == 6 else None
    with open(source, "rb") as file:
        data = bytearray(file.read())
    text_at, lang_at, name, offset = replace(data, old, new, language)
    chunk_sum = fix_chunk_sum(data, text_at)
    try:
        with open(target, "xb") as file:
            file.write(data)
    except FileExistsError:
        fail(f"{target} is there already")
    print(f"TEXT chunk at flash {text_at:#x}")
    print(f"language {name} at {lang_at:#x}")
    print(f"{old.decode('latin-1')!r} -> {new.decode('latin-1')!r} at flash {offset:#x}, "
          f"{len(old)} bytes, padded with {len(old) - len(new)} spaces")
    print(f"TEXT chunk sum now {chunk_sum:#010x}")


if __name__ == "__main__":
    main()
