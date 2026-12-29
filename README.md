# hyprpeek

A fast, lightweight task manager for Linux that groups processes by window. It also shows what is using your microphone, camera, screen and network.

The grouping works on Hyprland, sway, KDE Plasma 6.7 or newer, and X11 desktops. On GNOME with Wayland you get a normal process list. It's made with GTK 4, opens in about 0.1 seconds, and you can change how everything looks with CSS. It started as a Python prototype, and I translated it to Rust with the help of AI.

![hyprpeek with sample data](docs/overview.png)

## Features

- **Windows:** your open windows by workspace, with the CPU and memory of everything they started. Go to one, close it, or force it to end.
- **Privacy:** what is recording you, which programs are online, and what starts when you log in.
- **CPU, memory and GPU** (AMD and NVIDIA)
- **Themes:** 12 included, plus all your btop themes and your own
- **Waybar module** that only shows up when something is recording

## Install

On Fedora:

```bash
sudo dnf copr enable rmihai/hyprpeek
sudo dnf install hyprpeek
```

On Debian 13:

```bash
sudo wget -O /etc/apt/keyrings/hyprpeek.asc https://raw.githubusercontent.com/rszabadi/hyprpeek/main/packaging/hyprpeek.asc
echo "deb [signed-by=/etc/apt/keyrings/hyprpeek.asc] https://github.com/rszabadi/hyprpeek/releases/latest/download/ ./" | sudo tee /etc/apt/sources.list.d/hyprpeek.list
sudo apt update
sudo apt install hyprpeek
```

On Arch Linux, download the package from the [latest release](https://github.com/rszabadi/hyprpeek/releases/latest) until it is in the AUR:

```bash
sudo pacman -U ./hyprpeek-*.pkg.tar.zst
```

### Build it yourself

You need GTK 4.12 and Rust 1.92 or newer.

```bash
# Arch Linux
sudo pacman -S --needed base-devel git gtk4 hwdata rust
# Fedora
sudo dnf install cargo gcc git gtk4-devel hwdata make
# Debian 13, Ubuntu 24.04 or newer (their own Rust is too old)
sudo apt install build-essential git hwdata libgtk-4-dev rustup && rustup default stable

git clone https://github.com/rszabadi/hyprpeek
cd hyprpeek
make
sudo make install
```

`sudo make uninstall` removes it again.

## Keys

| Key | What it does |
| --- | --- |
| Arrows | Move, open and close rows |
| `Enter` or double click | Go to the window |
| `Delete` | End task |
| `/` | Filter |
| `1` to `5` | Hide or show a panel |
| `0` | Hide or show the header |
| `Ctrl+Q` | Quit |

Right click a row for more. **End task** asks the window to close, so you can still save your work. **Force end** kills it right away. On a window that includes everything it started, and the question shows you what that is. On a background process it's only that one.

## Make it yours

The brush button changes the theme. For everything else there is **[the guide](docs/customization.md)**: your own themes, colours from your wallpaper (matugen, pywal, wallust), Hyprland window rules and the waybar module.

![Six of the themes](docs/themes.png)

## Desktops

| Desktop | Groups by window | Tested on |
| --- | --- | --- |
| Hyprland | Yes | 0.55 (Debian 13), 0.57 (Arch, in a test window), CachyOS |
| sway | Yes | 1.10 and 1.12, in a test window |
| KDE Plasma 6.7 or newer | Yes | 6.8, in a test window |
| X11 | Yes | Cinnamon |
| GNOME, older Plasma and others on Wayland | No, just a list of processes | GNOME 51 and KWin 6.3, in a test window |

## Good to know

- Memory looks lower than in other task managers because shared memory is split between the programs that use it (PSS), not counted again for each one.
- On my laptop (Athlon 3050U) it uses 0.15% of one core and 35 MiB of memory.
- NVIDIA cards need `nvidia-smi`. I don't have one, but a friend tested it with an RTX 3070 Ti. Intel cards and nouveau are not supported yet.
- Screen sharing is tested on GNOME and on Hyprland (with Discord), and cameras through PipeWire only on my laptop. Flatpak apps that record are not tested yet.
- The privacy panel believes the name a program gives itself, so a program that lies can hide there. It's for keeping an eye on normal programs, not for finding malware.
- Programs that capture the screen without PipeWire, like grim, only show up if they record sound too.

Found a bug? [Open an issue](https://github.com/rszabadi/hyprpeek/issues).

## License

[GPL-3.0-or-later](LICENSE). You can use, change and share it, but if you share it, it has to stay open source under the same license. The Rust libraries it uses are listed in [THIRD-PARTY.txt](THIRD-PARTY.txt).
