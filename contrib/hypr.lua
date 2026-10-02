-- Tack sticky pad: operator snippets for Omarchy/Hyprland (Lua config).
--
-- Append the first block to ~/.config/hypr/bindings.lua and the second to
-- ~/.config/hypr/autostart.lua, then run `hyprctl reload`. This file is a
-- reference; the implementer does not edit the live config.

-- bindings.lua
-- SUPER + N is free in Omarchy defaults, so no unbind is needed.
o.bind("SUPER + N", "Sticky pad", "/home/user/.local/bin/tack-toggle")
o.window("tack", {
  tag = "-default-opacity",
  opacity = "1 1",
  float = true,
  center = true,
  size = { 560, 380 },
  workspace = "special:tack silent",
})

-- autostart.lua
o.launch_on_start("/home/user/.local/bin/tack")
