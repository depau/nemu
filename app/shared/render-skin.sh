#!/usr/bin/env bash
# A built-in skin from its drawing: render-skin.sh DRAWING.svg ID MODEL NAME OVERLAY [CLOSED.svg] DIR. It is a package
# like those that users add, see docs/design/README.md. OVERLAY is the group that lies over the display.
# CLOSED is the drawing of a slide phone that is closed; then DRAWING is the open one. A group "side" in CLOSED has the keys
# that go with the lower part.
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
    if grep -q 'id="side"' "$svg"; then
        rsvg-convert -z 2 -i side "$svg" -o "$skin/${prefix}side.png"
        sed 's/ opacity="0"//g' "$svg" | rsvg-convert -z 2 -i side -o "$skin/${prefix}side-pressed.png"
        # What is behind them: the front without them, cut to their area.
        local x y width height
        IFS=, read -r _ x y width height < <(resvg --query-all "$svg" | grep '^side,')
        sed 's/<g id="side"/& display="none"/; s/<svg \(.*\) viewBox="[^"]*" width="[^"]*" height="[^"]*"/<svg \1 viewBox="'"$x $y $width $height"'" width="'"$width"'" height="'"$height"'"/' "$svg" |
            rsvg-convert -z 2 -o "$skin/${prefix}behind-side.png"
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
            if ("side" in area) {
                split("side side-pressed behind-side", files, " ")
                for (i = 1; i <= 3; i++) {
                    name = files[i]
                    sub("-", "_", name)
                    print "    , \"" name "\": {\"file\": \"" prefix files[i] ".png\", \"area\": " area["side"] "}"
                }
            }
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
