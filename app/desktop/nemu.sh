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

# Java waits for the window manager to put its windows into frames, and until then ignores the sizes they get. On
# Wayland only the relatives of GNOME's Mutter have frames for X11 programs. Where there are some, this must not be
# set: Java would take places inside the frame for places on the screen.
if [ -n "$WAYLAND_DISPLAY" ]; then
  case $XDG_CURRENT_DESKTOP in
    *GNOME* | *Cinnamon* | *Pantheon*) ;;
    *) export _JAVA_AWT_WM_NONREPARENTING=1 ;;
  esac
fi

exec "$dir/lib/runtime/bin/java" \
  -XX:+AutoCreateSharedArchive "-XX:SharedArchiveFile=$cache/classes.jsa" \
  "-Dcompose.application.resources.dir=$dir/lib/app/resources" \
  -Dcompose.application.configure.swing.globals=true \
  -Djpackage.app-version=@VERSION@ -XX:+UseSerialGC -Xms32m -Xmx256m -XX:TieredStopAtLevel=1 \
  "-Dskiko.library.path=$dir/lib/app" \
  -cp "$dir/lib/app/*" @MAIN@ "$@"
