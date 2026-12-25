# hyprpeek

A task manager that groups your processes by the window they belong to. It also shows what is using your microphone, camera and network.

I made it for Hyprland, but it works on sway and X11 desktops too. It uses GTK 4, opens in about 0.1 seconds, and every part of it can be changed with CSS. It started as a Python prototype, and I translated it to Rust with the help of AI.

![The hyprpeek window in the Crimson theme, with sample data](docs/overview.png)

## What it shows

Everything is on one screen, in five panels.

**CPU.** The last two minutes as a graph, every core, load average, uptime, clock speed and temperature.

**Memory.** The last two minutes as a graph, plus used memory, cache and swap.

**GPU.** Load, video memory, temperature and power draw of AMD and NVIDIA cards. The panel is hidden if you have neither.

**Windows.** Your open windows by workspace, with the CPU and memory of everything they started. You can open a window to see its process tree, jump to it, close it, or force it to end. Processes without a window are listed below.

**Privacy.** What is recording your microphone, camera, screen or desktop audio, which programs have network connections or open ports, and what starts by itself when you log in.

## Supported desktops

| Desktop | Grouped by window | Tested |
| --- | --- | --- |
| Hyprland | Yes | 0.55 on Debian 13, and 0.57 on Arch Linux in a test window |
| sway | Yes | Only in a test window (1.10 and 1.12), not in daily use |
| X11 (Cinnamon, XFCE, MATE...) | Yes | Only Cinnamon on Debian 13 |
| GNOME, KDE and others on Wayland | No, you get a plain process list | Only GNOME 51 and KDE's KWin 6.8, in a test window |

The other panels don't depend on the desktop.

## Install

You need GTK 4.12 and Rust 1.92, or newer ones. Most systems have them:

```bash
# Arch Linux
sudo pacman -S --needed base-devel git gtk4 hwdata rust

# Debian 13, Ubuntu 24.04, Linux Mint 22 or newer. Their own Rust is too old, rustup gets the current one
sudo apt install build-essential git hwdata libgtk-4-dev rustup && rustup default stable

# Fedora
sudo dnf install cargo gcc git gtk4-devel hwdata make
```

Then build and install it:

```bash
git clone https://github.com/rszabadi/hyprpeek
cd hyprpeek
make
sudo make install
```

`make install PREFIX=$HOME/.local` installs it only for you, without sudo (`~/.local/bin` has to be in your `PATH`). `make uninstall` with the same `PREFIX` removes it again.

On Debian and Ubuntu, `packaging/deb.sh` turns what `make` has built into a package that apt can install and remove. For Arch there are two PKGBUILDs in `packaging/`, for Fedora a spec file.

## Usage

| Key | What it does |
| --- | --- |
| `Up` `Down` | Select a row |
| `Right` `Left` | Open or close a row |
| `Enter` or double click | Go to the window |
| `Delete` | End task |
| `/` | Filter by name, command or pid (`Esc` clears it) |
| `1` to `5` | Hide or show a panel |
| `0` | Hide or show the header |
| `Ctrl+Q` or `Ctrl+W` | Quit |

Right click a row to go to its window, end it, or copy its PID or command. Click a program in the privacy panel to find it in the windows panel.

**End task** on a window asks it to close, like its close button, so it can still ask you about unsaved work. **Force end** kills it and everything it started. On a plain process, End asks it to quit.

The busiest apps come first. Click a column header to sort by something else. While the mouse is over the list the rows stay where they are, so nothing moves right before you click.

The clock button sets how often everything refreshes: every 4, 2 or 1 seconds. While the window is minimized or on another workspace, only the graphs keep going (on X11 only while it is minimized).

`man hyprpeek` has all of this too.

## Make it yours

The brush button changes the theme:

- Dark: Crimson (the default), Glass, Catppuccin Mocha, Rosé Pine, Tokyo Night, Gruvbox, Phosphor, Amber
- Light: Glass light, Catppuccin Latte, Rosé Pine Dawn, Paper
- Every btop theme you have, including your own
- Your own, one file in `~/.config/hyprpeek/themes/` for each

![Six of the themes, with sample data](docs/themes.png)

Colours, fonts, shapes and transparency are plain CSS, and what you save shows up right away. **[The guide](docs/customization.md)** has all the names, recipes to copy, templates for matugen, pywal and wallust, and the window rules for Hyprland.

The Glass themes are see-through on Hyprland, with its blur. On other desktops they are almost solid, because without blur you couldn't read the text.

## Waybar

`hyprpeek --waybar` shows in waybar what is recording, and hides when nothing is. It doesn't open a window or load GTK, and it needs less than 1 MiB of memory.

```jsonc
"custom/recording": {
    "exec": "hyprpeek --waybar",
    "return-type": "json",
    "escape": true,
    "format": "{icon} {}",
    "format-icons": {
        "microphone": "mic",
        "camera": "cam",
        "screen": "screen",
        "desktop-audio": "audio"
    },
    "on-click": "hyprpeek"
}
```

The tooltip lists every app and what it uses. The CSS class is `recording`. Waybar has its own `privacy` module, but that one only sees PipeWire. This one also sees programs that open the camera or microphone directly.

## Questions

**Why does it show less memory than other task managers?** Programs share a lot of memory, mostly libraries. Many task managers count it again for every process (RSS), so a browser with 20 processes looks much bigger than it is: Firefox had 1443 MiB there, and 974 MiB in reality. hyprpeek divides shared memory between the processes that use it (PSS), so you can add the numbers up. The kernel doesn't tell this about processes of other users, those are an estimate.

**How much does it use itself?** On my laptop, an Athlon 3050U with 2 cores: 0.15% of one core at 4 seconds, 0.28% at 2 and 0.54% at 1, and 35 MiB of memory. Out of view it is 0.01%.

**NVIDIA?** It needs `nvidia-smi`, which comes with NVIDIA's driver (`nvidia-utils` on Arch). A laptop's second card is left asleep: asking it would wake it up. I don't have an NVIDIA card myself, so tell me if something is wrong.

**Can it use the graphics card?** It draws without it, because it starts faster like that and needs 50 MiB less. If scrolling feels slow on a very big screen, start it with `GSK_RENDERER=ngl`.

## Known limits

- Screen share is only tested on GNOME. Flatpak apps that record and apps that use the camera through PipeWire are not tested yet, and neither are old X11 apps on sway.
- Programs that record the screen directly (gpu-screen-recorder, grim) only show up if they record sound too.
- CPU is a share of the whole processor, like in btop. One busy core out of 16 shows as 6.2%.
- There is no gpu panel for Intel cards, nor for NVIDIA cards with the free nouveau driver.
- Without root, connections from other users can't be linked to a process.
- For Hyprland's autostart only `hyprland.lua` is read, not the old `hyprland.conf`.
- CPU temperature only works with the `k10temp`, `coretemp`, `zenpower` and `cpu_thermal` sensors.
- VPN and Docker traffic is not counted separately, because it goes through your network card anyway.

## Planned

- Packages for the AUR, apt and dnf
- Window grouping on niri, and later KDE Plasma on Wayland

## Development

`src/data/` reads the system and never uses GTK. `src/view/` turns that into rows, and `src/bin/hyprpeek-window/` is the interface. The tests cover the first two:

```bash
cargo test
cargo clippy --all-targets -- -D warnings
```

GitHub builds the packages for Arch, Fedora and Debian after every change, runs the tests there, installs them and starts the program.

There are two programs: `hyprpeek` is the command and the waybar module, `hyprpeek-window` the window that it opens. They have to be in the same folder.

## License

Copyright (C) 2026 hyprpeek contributors

[GPL-3.0-or-later](LICENSE): you may use, change and share hyprpeek. If you share a version of it, changed or not, it has to keep this license and come with its source code.
