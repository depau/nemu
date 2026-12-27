#!/usr/bin/env bash
# The built-in skin from its drawing: render-skin.sh rm561.svg DIR. It is a package like those that
# users add, see android/design/README.md. Needs rsvg-convert and resvg.
set -euo pipefail
svg=$1 id=eu.depau.nemu.rm561-onyx skin=$2/files/skins/eu.depau.nemu.rm561-onyx

mkdir -p "$skin"
rsvg-convert -z 2 "$svg" -o "$skin/idle.png"
sed 's/ opacity="0"//g' "$svg" | rsvg-convert -z 2 -o "$skin/pressed.png"
resvg -z 2 --export-id screen_glare "$svg" "$skin/glare.png"
resvg --query-all "$svg" | awk -F, -v id="$id" '
    { area[$1] = "[" $2 ", " $3 ", " $4 ", " $5 "]" }
    $1 == "body" { size = "[" $4 ", " $5 "]" }
    # The scroll key is five keys; the group around them is only artwork.
    /^key_/ && $1 != "key_dpad" { keys = keys (keys ? ",\n" : "") "    \"" substr($1, 5) "\": " area[$1] }
    END {
        print "{\n  \"format\": 1,\n  \"id\": \"" id "\",\n  \"version\": \"1.0\","
        print "  \"name\": \"2700 classic Onyx Black\",\n  \"author\": \"Nemu\",\n  \"license\": \"GPL-3.0-or-later\","
        print "  \"models\": [\"RM-561\"],\n  \"size\": " size ",\n  \"screen\": " area["screen"] ","
        print "  \"layers\": {\n    \"idle\": {\"file\": \"idle.png\"},\n    \"pressed\": {\"file\": \"pressed.png\"},"
        print "    \"overlay\": {\"file\": \"glare.png\", \"area\": " area["screen_glare"] "}\n  },"
        print "  \"keys\": {\n" keys "\n  },\n  \"optional\": []\n}"
    }' > "$skin/skin.json"
