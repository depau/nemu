#!/usr/bin/env bash
# A built-in skin from its drawing: render-skin.sh DRAWING.svg ID MODEL NAME OVERLAY [CLOSED.svg] DIR. It is a package
# like those that users add, see docs/design/README.md. OVERLAY is the group that lies over the display.
# CLOSED is the drawing of a slide phone that is closed; then DRAWING is the open one.
# Needs rsvg-convert and resvg.
set -euo pipefail
id=$2 model=$3 name=$4 overlay=$5 skin=${!#}/files/skins/$2
mkdir -p "$skin"

# The pictures of a drawing, with this before their names, and what the manifest says about them.
state() {
    local svg=$1 prefix=$2
    rsvg-convert -z 2 "$svg" -o "$skin/${prefix}idle.png"
    # Every key pressed, without the light of the keys.
    sed '/id="lit"/!s/ opacity="0"//g' "$svg" | rsvg-convert -z 2 -o "$skin/${prefix}pressed.png"
    resvg -z 2 --export-id "$overlay" "$svg" "$skin/${prefix}overlay.png"
    if grep -q 'id="lit"' "$svg"; then
        sed 's/id="lit" opacity="0"/id="lit"/' "$svg" | resvg -z 2 --export-id lit - "$skin/${prefix}lit.png"
    fi
    resvg --query-all "$svg" | awk -F, -v prefix="$prefix" -v overlay="$overlay" '
        { area[$1] = "[" $2 ", " $3 ", " $4 ", " $5 "]" }
        $1 == "body" { size = "[" $4 ", " $5 "]" }
        # The scroll key is five keys; the group around them is only artwork.
        /^key_/ && $1 != "key_dpad" { keys = keys (keys ? ",\n" : "") "    \"" substr($1, 5) "\": " area[$1] }
        END {
            print "  \"size\": " size ",\n  \"screen\": " area["screen"] ","
            print "  \"layers\": {\n    \"idle\": {\"file\": \"" prefix "idle.png\"}, \"pressed\": {\"file\": \"" prefix "pressed.png\"},"
            print "    \"overlay\": {\"file\": \"" prefix "overlay.png\", \"area\": " area[overlay] "}"
            if ("lit" in area) print "    , \"lit\": {\"file\": \"" prefix "lit.png\", \"area\": " area["lit"] "}"
            print "  },"
            print "  \"keys\": {\n" keys "\n  }"
        }'
}

{
    printf '{\n  "format": %s,\n  "id": "%s",\n  "version": "1.0",\n' $(($# > 6 ? 2 : 1)) "$id"
    printf '  "name": "%s",\n  "author": "Nemu",\n  "license": "GPL-3.0-or-later",\n  "models": ["%s"],\n' "$name" "$model"
    if (($# > 6)); then
        printf '  "states": {\n  "open": {\n'
        state "$1" open-
        printf '  },\n  "closed": {\n'
        state "$6" closed-
        printf '  }},\n'
    else
        state "$1" ""
        printf ','
    fi
    printf '  "optional": []\n}\n'
} > "$skin/skin.json"
