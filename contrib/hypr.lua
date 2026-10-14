-- Sticky Pad: Hyprland snippets for a setup without the Omarchy plugin.
--
-- The Omarchy plugin does all of this for you at runtime. Use this file only
-- when you run Hyprland's Lua config without that plugin. Add the lines to your
-- config (on Omarchy: ~/.config/hypr/bindings.lua and autostart.lua), then run
-- `hyprctl reload`.

-- Toggle the pad. SUPER + N is free in Omarchy's default bindings.
o.bind("SUPER + N", "Sticky Pad", "sticky-pad-toggle")

-- Start every pad window hidden on its special workspace. `sticky-pad-toggle`
-- brings it to the current workspace, where it tiles like any other window.
o.window("sticky-pad", {
  workspace = "special:sticky-pad silent",
})

-- Optional on Omarchy: keep the paper fully opaque instead of using the
-- default window opacity.
-- o.window("sticky-pad", { tag = "-default-opacity", opacity = "1 1" })

-- Start the resident process at login, so the first SUPER + N is instant.
-- Without this line the first SUPER + N starts it.
o.launch_on_start("sticky-pad")

-- Without Omarchy's `o.*` helpers, the same three lines in plain Hyprland Lua:
--
-- hl.bind("SUPER + N", hl.dsp.exec_cmd("sticky-pad-toggle"), { description = "Sticky Pad" })
-- hl.window_rule({
--   name = "sticky-pad",
--   match = { class = "^sticky-pad$" },
--   workspace = "special:sticky-pad silent",
-- })
-- hl.on("hyprland.start", function() hl.exec_cmd("sticky-pad") end)
