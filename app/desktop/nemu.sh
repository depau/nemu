#!/bin/sh
# Starts Nemu on Linux, see build.gradle.kts, which fills in the words between @. The options are
# those of jpackage's nemu.cfg.
self=$0
while [ -L "$self" ]; do
  link=$(readlink "$self")
  case $link in
    /*) self=$link ;;
    *) self=$(dirname "$self")/$link ;;
  esac
done
dir=$(cd "$(dirname "$self")/.." && pwd) || exit 1

# Java keeps an archive of the loaded classes there, and makes a new one if it does not fit: with it Nemu starts
# in half the time. One from a start that ended at once, as with --help, is small and of no use.
cache=${XDG_CACHE_HOME:-$HOME/.cache}/@NAME@
mkdir -p -m 700 "$cache" 2>/dev/null
find "$cache/classes.jsa" -size -20M -delete 2>/dev/null

# Wayland finds the icon of a window by the name of the desktop file, which a Flatpak has to call after its ID. There
# the compositor says the scale of each window; without uiScale, Nucleus takes one for all from GNOME's settings.
exec "$dir/lib/runtime/bin/java" \
  -XX:+AutoCreateSharedArchive "-XX:SharedArchiveFile=$cache/classes.jsa" \
  "-Dcompose.application.resources.dir=$dir/lib/app/resources" \
  -Dnucleus.app.linux.desktop.entry.id="${FLATPAK_ID:-@NAME@}" ${WAYLAND_DISPLAY:+-Dsun.java2d.uiScale=1} \
  -Djpackage.app-version=@VERSION@ -XX:+UseSerialGC -Xms32m -Xmx256m -XX:TieredStopAtLevel=1 \
  "-Dskiko.library.path=$dir/lib/app" "-Dnucleus.native.libraryPath=$dir/lib/app" \
  -cp "$dir/lib/app/*" eu.depau.nemu.MainKt "$@"
