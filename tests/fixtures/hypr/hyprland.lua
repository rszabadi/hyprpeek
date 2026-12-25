-- Test fixture shaped like Hyprland's example/hyprland.lua (0.57).

local terminal    = "kitty"
local fileManager = 'dolphin'

require("extra")
require "conf.bar"

-- A commented-out handler must be ignored:
-- hl.on("hyprland.start", function ()
--   hl.exec_cmd("never-started")
-- end)
--[[ hl.on("hyprland.start", function() hl.exec_cmd("also-never") end) ]]

hl.on("hyprland.start", function ()
  hl.exec_cmd(terminal)
  hl.exec_cmd("nm-applet")  -- trailing comment with a "quote and a (paren
  hl.exec_cmd("waybar & hyprpaper & firefox")
  hl.exec_cmd('wl-paste --type text --watch cliphist store')
  hl.exec_cmd("kitty --class scratch", { workspace = "special:magic silent" })
  hl.exec_cmd("notify-send 'ready :)' \"now\"")
  hl.exec_cmd(terminal .. " -e btop")
end)

hl.bind("SUPER + Q", hl.dsp.exec_cmd(terminal))
hl.bind("SUPER + F24", function() hl.exec_cmd("only-on-keypress") end)
hl.on("workspace.created", function(ws) hl.exec_cmd("not-autostart") end)
