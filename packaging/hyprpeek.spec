# For Fedora and its COPR. Cargo downloads the crates, so the build needs the internet: in COPR that is
# "Enable internet access during builds".

# Cargo leaves nothing to put into Fedora's debug packages, and an empty one is an error.
%global debug_package %{nil}

Name:           hyprpeek
Version:        0.1.1
Release:        1%{?dist}
Summary:        Fast, lightweight task manager that groups processes by window
# The second part is for the Rust libraries inside, see THIRD-PARTY.txt.
License:        GPL-3.0-or-later AND MIT
URL:            https://github.com/rszabadi/hyprpeek
Source:         %{url}/archive/refs/tags/v%{version}.tar.gz

BuildRequires:  cargo >= 1.92
BuildRequires:  gcc
BuildRequires:  make
BuildRequires:  pkgconfig(gtk4) >= 4.12
Requires:       hicolor-icon-theme
Recommends:     hwdata

%description
Shows the processes under the window they belong to, and ends a window with
everything that it started. Also shows which programs use the microphone, the
camera and the network, and what starts by itself after the login.

It knows the windows of Hyprland, sway, KDE Plasma 6.7 or newer, and X11
desktops, and comes with a module for waybar.

%prep
%autosetup

%build
%make_build

%check
cargo test --release --locked

%install
%make_install PREFIX=%{_prefix}

%files
%license LICENSE THIRD-PARTY.txt
%doc README.md docs/customization.md
%{_bindir}/hyprpeek
%{_bindir}/hyprpeek-window
%{_datadir}/applications/io.github.rszabadi.hyprpeek.desktop
%{_datadir}/icons/hicolor/scalable/apps/io.github.rszabadi.hyprpeek.svg
%{_datadir}/metainfo/io.github.rszabadi.hyprpeek.metainfo.xml
%{_mandir}/man1/hyprpeek.1*
