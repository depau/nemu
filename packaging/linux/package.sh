#!/bin/sh
# Packs what `./gradlew :desktop:createDistributable` has built:
#
#   package.sh tree FOLDER          the files as they are installed
#   package.sh deb|rpm FOLDER       a package in this folder; needs binutils, and dpkg-deb or rpmbuild
#
# To run on other systems, the app must be built on an old one, and with a JDK that brings its own libraries,
# such as Temurin. .github/workflows/packages.yml does that.
set -eu
kind=$1
mkdir -p "$2"
to=$(cd "$2" && pwd)
root=$(cd "$(dirname "$0")/../.." && pwd)
app=$root/app/desktop/build/compose/binaries/main/app/nemu
version=$(sed -n 's/.*versionName = "\(.*\)".*/\1/p' "$root/app/android/build.gradle.kts")
about="Emulator of old Nokia phones"
# The firmware is not ours to give away.
[ ! -d "$app/lib/app/resources/firmware" ] || version=$version+private

tree() {
    mkdir -p "$1/opt" "$1/usr/bin"
    cp -r "$app" "$1/opt/nemu"
    ln -s /opt/nemu/bin/nemu "$1/usr/bin/nemu"
    install -Dm644 "$root/packaging/linux/nemu.desktop" "$1/usr/share/applications/nemu.desktop"
    install -Dm644 "$root/packaging/nemu.svg" "$1/usr/share/icons/hicolor/scalable/apps/nemu.svg"
    install -Dm644 "$root/LICENSE" "$1/usr/share/licenses/nemu/LICENSE"
}

[ "$kind" != tree ] || { tree "$to"; exit; }
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/tree"
tree "$work/tree"
# That of the system it was built on.
glibc=$(objdump -T "$app/lib/app/resources/libnemu_jni.so" | grep -o 'GLIBC_[0-9.]*' | sort -V | tail -1)
case $kind in
deb)
    mkdir "$work/tree/DEBIAN"
    cat > "$work/tree/DEBIAN/control" <<END
Package: nemu
Version: $version
Architecture: $(dpkg --print-architecture)
Maintainer: Davide Depau <davide@depau.eu>
Installed-Size: $(du -sk "$work/tree" | cut -f1)
Section: games
Priority: optional
Homepage: https://github.com/depau/nemu
Depends: libc6 (>= ${glibc#GLIBC_}), libstdc++6, zlib1g, libasound2t64 | libasound2, libudev1, libfontconfig1, libgl1, libx11-6, libxext6, libxi6, libxrender1, libxtst6
Description: $about
END
    dpkg-deb --root-owner-group --build "$work/tree" "$to"
    ;;
rpm)
    # The libraries inside are nobody else's business, so these are written by hand.
    cat > "$work/nemu.spec" <<END
Name: nemu
Version: $version
Release: 1
Summary: $about
License: GPL-3.0-or-later
URL: https://github.com/depau/nemu
AutoReqProv: no
Requires: libc.so.6($glibc)(64bit), libasound.so.2()(64bit), libudev.so.1()(64bit), libfontconfig.so.1()(64bit), libGL.so.1()(64bit), libstdc++.so.6()(64bit), libz.so.1()(64bit)
Requires: libX11.so.6()(64bit), libXext.so.6()(64bit), libXi.so.6()(64bit), libXrender.so.1()(64bit), libXtst.so.6()(64bit)
%description
$about.
%files
/opt/nemu
/usr/bin/nemu
/usr/share/applications/nemu.desktop
/usr/share/icons/hicolor/scalable/apps/nemu.svg
/usr/share/licenses/nemu
END
    rpmbuild -bb --quiet --buildroot "$work/tree" --define "_topdir $work" --define "_rpmdir $to" \
        --define "_rpmfilename %{NAME}-%{VERSION}-%{RELEASE}.%{ARCH}.rpm" --define "__os_install_post %{nil}" \
        --define "_build_id_links none" --noclean "$work/nemu.spec"
    ;;
esac
