#!/bin/sh
# Starts Nemu on Linux, see build.gradle.kts. The options are those of jpackage's nemu.cfg.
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
cache=${XDG_CACHE_HOME:-$HOME/.cache}/nemu
mkdir -p -m 700 "$cache" 2>/dev/null
find "$cache/classes.jsa" -size -20M -delete 2>/dev/null

exec "$dir/lib/runtime/bin/java" \
  -XX:+AutoCreateSharedArchive "-XX:SharedArchiveFile=$cache/classes.jsa" \
  "-Dcompose.application.resources.dir=$dir/lib/app/resources" \
  -Dcompose.application.configure.swing.globals=true \
  -XX:+UseSerialGC -Xms32m -Xmx256m -XX:TieredStopAtLevel=1 \
  "-Dskiko.library.path=$dir/lib/app" \
  -cp "$dir/lib/app/*" eu.depau.nemu.MainKt "$@"
