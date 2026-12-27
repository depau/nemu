#!/usr/bin/env bash
# A built-in skin from its drawing: render-skin.sh DRAWING.svg ID MODEL NAME OVERLAY DIR. It is a package
# like those that users add, see android/design/README.md. OVERLAY is the group that lies over the display.
# Needs rsvg-convert and resvg.
set -euo pipefail
svg=$1 id=$2 model=$3 name=$4 overlay=$5 skin=$6/files/skins/$2

mkdir -p "$skin"
rsvg-convert -z 2 "$svg" -o "$skin/idle.png"
# Every key pressed, without the light of the keys.
sed '/id="lit"/!s/ opacity="0"//g' "$svg" | rsvg-convert -z 2 -o "$skin/pressed.png"
resvg -z 2 --export-id "$overlay" "$svg" "$skin/overlay.png"
if grep -q 'id="lit"' "$svg"; then
    sed 's/id="lit" opacity="0"/id="lit"/' "$svg" | resvg -z 2 --export-id lit - "$skin/lit.png"
fi
resvg --query-all "$svg" | awk -F, -v id="$id" -v model="$model" -v name="$name" -v overlay="$overlay" '
    { area[$1] = "[" $2 ", " $3 ", " $4 ", " $5 "]" }
    $1 == "body" { size = "[" $4 ", " $5 "]" }
    # The scroll key is five keys; the group around them is only artwork.
    /^key_/ && $1 != "key_dpad" { keys = keys (keys ? ",\n" : "") "    \"" substr($1, 5) "\": " area[$1] }
    END {
        print "{\n  \"format\": 1,\n  \"id\": \"" id "\",\n  \"version\": \"1.0\","
        print "  \"name\": \"" name "\",\n  \"author\": \"Nemu\",\n  \"license\": \"GPL-3.0-or-later\","
        print "  \"models\": [\"" model "\"],\n  \"size\": " size ",\n  \"screen\": " area["screen"] ","
        print "  \"layers\": {\n    \"idle\": {\"file\": \"idle.png\"}, \"pressed\": {\"file\": \"pressed.png\"},"
        print "    \"overlay\": {\"file\": \"overlay.png\", \"area\": " area[overlay] "}"
        if ("lit" in area) print "    , \"lit\": {\"file\": \"lit.png\", \"area\": " area["lit"] "}"
        print "  },"
        print "  \"keys\": {\n" keys "\n  },\n  \"optional\": []\n}"
    }' > "$skin/skin.json"
