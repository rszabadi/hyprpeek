# For Fedora and its COPR. It builds without the internet, from Fedora's own packages of the Rust libraries.

Name:           hyprpeek
Version:        0.1.1
Release:        %autorelease
Summary:        Fast, lightweight task manager that groups processes by window

SourceLicense:  GPL-3.0-or-later
# The others are for the Rust libraries inside, from %%cargo_license_summary.
# LICENSE.dependencies has the whole list.
License:        %{shrink:
    GPL-3.0-or-later AND
    MIT AND
    (Apache-2.0 OR MIT) AND
    (Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT) AND
    (Unlicense OR MIT)
}
URL:            https://github.com/rszabadi/hyprpeek
Source:         %{url}/archive/v%{version}/%{name}-%{version}.tar.gz

# https://fedoraproject.org/wiki/Changes/EncourageI686LeafRemoval
ExcludeArch:    %{ix86}

BuildRequires:  cargo-rpm-macros
BuildRequires:  desktop-file-utils
BuildRequires:  libappstream-glib
BuildRequires:  make
BuildRequires:  pkgconfig(gtk4) >= 4.12
Requires:       hicolor-icon-theme
# The names of graphics cards.
Recommends:     hwdata

%description
Shows the processes under the window they belong to, and ends a window with
everything that it started. Also shows which programs use the microphone, the
camera and the network, and what starts by itself after the login.

It knows the windows of Hyprland, sway, KDE Plasma 6.7 or newer, and X11
desktops, and comes with a module for waybar.

%prep
%autosetup -p1
%cargo_prep

%generate_buildrequires
%cargo_generate_buildrequires -t

%build
%cargo_build
%{cargo_license_summary}
%{cargo_license} > LICENSE.dependencies

%install
%make_install PREFIX=%{_prefix}

%check
desktop-file-validate %{buildroot}%{_datadir}/applications/io.github.rszabadi.hyprpeek.desktop
appstream-util validate-relax --nonet %{buildroot}%{_metainfodir}/io.github.rszabadi.hyprpeek.metainfo.xml
%cargo_test

%files
%license LICENSE THIRD-PARTY.txt LICENSE.dependencies
%doc README.md docs/customization.md
%{_bindir}/hyprpeek
%{_bindir}/hyprpeek-window
%{_datadir}/applications/io.github.rszabadi.hyprpeek.desktop
%{_datadir}/icons/hicolor/scalable/apps/io.github.rszabadi.hyprpeek.svg
%{_metainfodir}/io.github.rszabadi.hyprpeek.metainfo.xml
%{_mandir}/man1/hyprpeek.1*

%changelog
%autochangelog
