-- Sticky Pad: operator snippets for Omarchy/Hyprland (Lua config).
--
-- Append the first block to ~/.config/hypr/bindings.lua and the second to
-- ~/.config/hypr/autostart.lua, then run `hyprctl reload`. This file is a
-- reference; the implementer does not edit the live config.

-- bindings.lua
-- SUPER + N is free in Omarchy defaults, so no unbind is needed.
--
-- `center = true` only centers the window when it is first mapped (at login or
-- on a cold start). SUPER + N in `sticky-pad-toggle` centers the first show of
-- a fresh window and then leaves it alone, so a position you choose sticks
-- across later hide/show toggles. Move with SUPER + left-drag, resize with
-- SUPER + right-drag (Omarchy's tiling.lua binds SUPER + mouse:272 / mouse:273).
o.bind("SUPER + N", "Sticky pad", "/home/user/.local/bin/sticky-pad-toggle")
o.window("sticky-pad", {
  tag = "-default-opacity",
  opacity = "1 1",
  float = true,
  center = true,
  size = { 560, 420 },
  workspace = "special:sticky-pad silent",
})

-- autostart.lua
o.launch_on_start("/home/user/.local/bin/sticky-pad")
