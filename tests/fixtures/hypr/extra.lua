-- Required from hyprland.lua; requires it back to check that cycles end.
require("hyprland")

hl.on('hyprland.start', function()
  hl.exec_cmd("dunst")
end)
