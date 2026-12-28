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
exec "$dir/lib/runtime/bin/java" \
  "-Dcompose.application.resources.dir=$dir/lib/app/resources" \
  -Dcompose.application.configure.swing.globals=true \
  -XX:+UseSerialGC -Xmx256m -XX:TieredStopAtLevel=1 \
  "-Dskiko.library.path=$dir/lib/app" \
  -cp "$dir/lib/app/*" eu.depau.nemu.MainKt "$@"
