# Make it yours

Everything that hyprpeek draws can be changed with plain GTK CSS. You don't have to restart it: whatever you save shows up right away. If there is a mistake in a file, a message tells you the file and the line.

| File in `~/.config/hyprpeek/` | What it is for |
| --- | --- |
| `themes/NAME.css` | Your own themes. They are in the theme menu, under "Yours" |
| `style.css` | Your changes on top of every theme: a font, a colour, other shapes |
| `theme` | The name of the theme in use. Scripts can write it too |
| `state.json` | Hidden panels, order of the list, window size, refresh rate |

All of them can be links to files in your dotfiles.

![hyprpeek in the default theme, and in Rosé Pine with cards, see-through, without header](customized.png)

- [Your first theme](#your-first-theme)
- [All colours](#all-colours)
- [Recipes for style.css](#recipes-for-stylecss)
- [Names for your own rules](#names-for-your-own-rules)
- [Colours from your wallpaper](#colours-from-your-wallpaper)
- [Switch the theme from a script](#switch-the-theme-from-a-script)
- [Hyprland](#hyprland)
- [Waybar](#waybar)
- [What is saved](#what-is-saved)

## Your first theme

Save this as `~/.config/hyprpeek/themes/nord.css`, then pick "Nord" with the brush button:

```css
@define-color app_bg #2e3440;
@define-color app_raised #3b4252;
@define-color app_line #3b4252;
@define-color app_border #4c566a;
@define-color app_fg #eceff4;
@define-color app_dim #a3aec2;
@define-color app_accent #88c0d0;
@define-color app_accent2 #b48ead;
@define-color app_on_accent #2e3440;
@define-color app_danger #bf616a;

:root { --app-radius: 8px; }
```

These are the ten colours that matter, and how round the corners are. What you leave out comes from Crimson, the default theme.

A theme with the name of one that hyprpeek brings (`gruvbox.css`) takes its place. To start from one of those, copy it from [`src/bin/hyprpeek-window/themes`](../src/bin/hyprpeek-window/themes). `glass` and `phosphor` also use a file with shapes that lies next to them.

btop themes work without doing anything. The ones that come with btop and your own in `~/.config/btop/themes` are in the menu, one level down.

## All colours

A colour can be `#rrggbb`, `rgba(255, 255, 255, 0.1)`, `alpha(@app_fg, 0.5)`, `mix(@app_fg, @app_bg, 0.3)`, or the name of another one with an `@` in front.

| Name | Where you see it |
| --- | --- |
| `app_bg` | Background of the window |
| `app_raised` | Menus, questions and messages |
| `app_line` | Thin lines inside a panel |
| `app_border` | Lines around the panels |
| `app_fg` | Text |
| `app_dim` | Text that matters less |
| `app_accent` | Workspaces, headings, the panel you are in |
| `app_accent2` | A second one, used for the cache in memory |
| `app_on_accent` | Text on a button with the accent colour |
| `app_danger` | Recording, and End task |
| `dimming` | Over the window while it asks something |

These are made from the ones above, so you only need them for something special:

| Name | Where you see it | Normally |
| --- | --- | --- |
| `panel_title` | Name of a panel | `app_fg` |
| `panel_key` | The small number next to it | `app_accent` |
| `box_cpu`, `box_mem`, `box_proc`, `box_privacy` | Lines around that panel | `app_border` |
| `box_gpu` | Lines around the gpu panel | `box_mem` |
| `graph_low`, `graph_mid`, `graph_high` | Graphs and bars, from quiet to busy | `app_accent` to `app_danger` |
| `meter_cache` | The bar of the cache | between `app_dim` and `app_accent2` |
| `row_selected_bg`, `row_selected_fg` | The selected row | `app_accent` at 18%, `app_fg` |

Colours from `~/.config/gtk-4.0/gtk.css` don't change hyprpeek. Many people set the colours of all their GTK apps there, and a theme with half of its colours from somewhere else can't be read.

## Recipes for style.css

These go into `~/.config/hyprpeek/style.css` and work with every theme. Take the ones you like.

Another font. The columns of the list grow with it:

```css
window, popover, tooltip {
  font-family: "JetBrainsMono Nerd Font";
  font-size: 11pt;
}
```

See-through, for the blur of your desktop:

```css
window { background-color: alpha(@app_bg, 0.75); }
headerbar { background: none; }
```

More rows on the screen:

```css
.cell { min-height: 0; padding-top: 2px; padding-bottom: 2px; }
```

No lines around the panels:

```css
.panel .edge, .panel > .panel-body { border-color: transparent; }
```

Panels as cards, with the name on top:

```css
.panel {
  margin: 6px;
  padding-top: 6px;
  border-radius: 14px;
  background-color: alpha(@app_fg, 0.05);
}
.panel .edge, .panel > .panel-body { border-color: transparent; }
```

No hints about the keys at the bottom:

```css
.panel-hints { font-size: 0; padding: 0; }
```

A picture behind everything. Files are looked up next to the stylesheet:

```css
window {
  background-image: linear-gradient(alpha(@app_bg, 0.85), alpha(@app_bg, 0.85)), url("wallpaper.png");
  background-size: cover;
}
headerbar { background: none; }
```

The header can go away completely: press `0`. `/` still brings the filter up, and a right click on a row has the rest. `1` to `5` do the same for the panels.

## Names for your own rules

| Selector | What it is |
| --- | --- |
| `window`, `window.no-blur` | The window. `no-blur` is there on every desktop except Hyprland |
| `headerbar`, `.app-name` | The header, and the name in it |
| `.end-task`, `.refresh-button > button`, `.theme-button > button` | The buttons in the header |
| `headerbar entry` | The filter |
| `.panel` | A panel. One of them: `.panel.cpu`, `.mem`, `.gpu`, `.proc` (windows), `.privacy` |
| `.panel:focus-within` | The panel you are in |
| `.panel .edge`, `.panel > .panel-body` | The pieces of the line around it |
| `.panel-title`, `.panel-key`, `.panel-value`, `.panel-hints` | The texts in that line |
| `.graph`, `.meter`, `.meter.cache` | Graphs and bars. `color` is for what isn't filled |
| `.stats`, `.value` | The line of figures under a graph, and the ones next to a bar |
| `columnview.table`, `listview.tree` | The list of windows, and the one in the privacy panel |
| `row`, `row:hover`, `row:selected` | A row in them |
| `.cell`, `.cell.name`, `.cell.heading` | What is in a row |
| `.heat-1` to `.heat-4` | Behind the figures, from a little busy to very busy |
| `.section`, `.info`, `.dim` | Names of groups, text on the right, less important text |
| `.recording`, `.panel.privacy.alert` | Something is recording |
| `popover`, `tooltip`, `dialog`, `toast`, `banner` | Menus and other things on top |

`GTK_DEBUG=interactive hyprpeek` opens GTK's inspector next to it. There you can click on anything to see its names, and try CSS in the last tab.

What GTK understands: [the CSS properties](https://docs.gtk.org/gtk4/css-properties.html) and [the rest of its CSS](https://docs.gtk.org/gtk4/css-overview.html).

## Colours from your wallpaper

Tools that take colours from your wallpaper can write a theme for hyprpeek. Pick it once in the menu. After that hyprpeek follows every new wallpaper by itself.

### matugen

Save this as `~/.config/matugen/templates/hyprpeek.css`:

```css
@define-color app_bg {{colors.surface.default.hex}};
@define-color app_raised {{colors.surface_container_high.default.hex}};
@define-color app_line {{colors.surface_container_highest.default.hex}};
@define-color app_border {{colors.outline_variant.default.hex}};
@define-color app_fg {{colors.on_surface.default.hex}};
@define-color app_dim {{colors.on_surface_variant.default.hex}};
@define-color app_accent {{colors.primary.default.hex}};
@define-color app_accent2 {{colors.tertiary.default.hex}};
@define-color app_on_accent {{colors.on_primary.default.hex}};
@define-color app_danger {{colors.error.default.hex}};
```

And in `~/.config/matugen/config.toml`:

```toml
[templates.hyprpeek]
input_path = "~/.config/matugen/templates/hyprpeek.css"
output_path = "~/.config/hyprpeek/themes/matugen.css"
```

### pywal

Save this as `~/.config/wal/templates/hyprpeek.css`:

```css
@define-color app_bg {background};
@define-color app_raised mix({background}, {foreground}, 0.08);
@define-color app_line mix({background}, {foreground}, 0.12);
@define-color app_border {color8};
@define-color app_fg {foreground};
@define-color app_dim mix({foreground}, {background}, 0.35);
@define-color app_accent {color4};
@define-color app_accent2 {color5};
@define-color app_on_accent {background};
@define-color app_danger {color1};
```

pywal puts the result into its own folder, so link it once:

```bash
ln -s ~/.cache/wal/hyprpeek.css ~/.config/hyprpeek/themes/pywal.css
```

### wallust

Take the template for pywal, save it as `~/.config/wallust/templates/hyprpeek.css`, and add this to `~/.config/wallust/wallust.toml`:

```toml
[templates]
hyprpeek = { template = "hyprpeek.css", target = "~/.config/hyprpeek/themes/wallust.css", pywal = true }
```

## Switch the theme from a script

Write its name into the `theme` file. The open window follows:

```bash
echo catppuccin-latte > ~/.config/hyprpeek/theme
```

The names: `crimson`, `glass`, `glass-light`, `catppuccin-mocha`, `catppuccin-latte`, `rose-pine`, `rose-pine-dawn`, `tokyo-night`, `gruvbox`, `phosphor`, `amber`, `paper`, the file name of your own themes without `.css`, and `btop:NAME` for one of btop's.

## Hyprland

A floating window in the middle of the screen, in `hyprland.lua`:

```lua
hl.window_rule({
    match  = { class = "io.github.rszabadi.hyprpeek" },
    float  = true,
    size   = { 1000, 700 },
    center = true,
})
```

One key that shows and hides it, like a dropdown terminal. It stays open in the background, so it is there at once, with the graphs of the last two minutes:

```lua
hl.on("workspace.created", function (workspace)
    if workspace.name == "special:hyprpeek" and workspace.is_empty then hl.exec_cmd("hyprpeek") end
end)
hl.bind("CTRL + SHIFT + Escape", hl.dsp.workspace.toggle_special("hyprpeek"))
```

The same with the old `hyprland.conf` (0.53 or newer, but 0.57 doesn't read it any more):

```ini
windowrule = match:class io.github.rszabadi.hyprpeek, float on, size 1000 700, center on
workspace = special:hyprpeek, on-created-empty:hyprpeek
bind = CTRL SHIFT, Escape, togglespecialworkspace, hyprpeek
```

The Glass themes need blur, which is on by default (`decoration:blur`).

## Waybar

`hyprpeek --waybar` shows what is recording, and hides when nothing is. It doesn't open a window or load GTK.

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

In waybar's `style.css` it is `#custom-recording`:

```css
#custom-recording { color: #f38ba8; }
```

It is plain JSON, one line for every change, so other bars can use it too: `text` has the app, `alt` what it records (the names above), `class` is `recording`, and `tooltip` lists everything. When nothing records, `text` is empty.

## What is saved

`state.json` is written when you change something in the window, and read at the start:

```json
{"hidden": ["gpu"], "header": true, "sort": ["cpu", "ascending"], "size": [1100, 760], "interval": 4}
```

| Name | Values |
| --- | --- |
| `hidden` | `cpu`, `memory`, `windows`, `privacy`, `gpu` |
| `header` | `true` or `false` |
| `sort` | `name`, `cpu`, `memory` or `pid`, then `ascending` or `descending`. For `cpu` and `memory`, `ascending` has the busiest first |
| `size` | Width and height in pixels |
| `interval` | Seconds between refreshes: 1, 2 or 4 |
