#!/bin/sh
# Packs what `make` has built into a .deb for this system and newer ones: packaging/deb.sh [folder]
set -eu
folder=$(realpath "${1:-.}")
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)-1
arch=$(dpkg --print-architecture)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
root=$work/root

make --no-print-directory install DESTDIR="$root" PREFIX=/usr
strip --strip-unneeded "$root"/usr/bin/*
gzip -9n "$root/usr/share/man/man1/hyprpeek.1"
install -Dm644 /dev/stdin "$root/usr/share/doc/hyprpeek/copyright" <<END
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: hyprpeek
Source: https://github.com/rszabadi/hyprpeek

Files: *
Copyright: 2026 hyprpeek contributors
License: GPL-3+
 hyprpeek is free software: you can redistribute it and/or modify it under the
 terms of the GNU General Public License as published by the Free Software
 Foundation, either version 3 of the License, or (at your option) any later
 version. It comes without any warranty.
 .
 On Debian systems the whole license is in /usr/share/common-licenses/GPL-3.

Files: target/release/*
Copyright: 2026 hyprpeek contributors, and those of the Rust libraries named below
License: GPL-3+ and Expat
$(sed 's/^$/./; s/^/ /' THIRD-PARTY.txt)
END
rm -r "$root/usr/share/licenses" # Debian wants all of it in that one file

# dpkg-shlibdeps finds out which packages have the libraries, and wants to see a source package.
mkdir "$work/debian"
printf 'Source: hyprpeek\n\nPackage: hyprpeek\nArchitecture: any\n' > "$work/debian/control"
libraries=$(cd "$work" && dpkg-shlibdeps -O root/usr/bin/* 2> /dev/null)

mkdir "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<END
Package: hyprpeek
Version: $version
Architecture: $arch
Maintainer: rszabadi <143293985+rszabadi@users.noreply.github.com>
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: ${libraries#shlibs:Depends=}
Recommends: hwdata
Section: utils
Priority: optional
Homepage: https://github.com/rszabadi/hyprpeek
Description: fast, lightweight task manager that groups processes by window
 Shows the processes under the window they belong to, and ends a window with
 everything that it started. Also shows which programs use the microphone, the
 camera and the network, and what starts by itself after the login.
 .
 It knows the windows of Hyprland, sway, KDE Plasma 6.7 or newer, and X11
 desktops, and comes with a module for waybar.
END
(cd "$root" && find usr -type f -print0 | sort -z | xargs -0 md5sum > DEBIAN/md5sums)
dpkg-deb --root-owner-group --build "$root" "$folder/hyprpeek_${version}_$arch.deb"
