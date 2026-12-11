# Configuration

Sticky Pad has no config file. It reads these environment variables:

| Variable | Effect |
|---|---|
| `STICKY_PAD_DIR` | Use this notes directory instead of `~/.local/share/sticky-pad/notes`. |
| `STICKY_PAD_BIN` | The binary that `sticky-pad-toggle` starts, instead of the first `sticky-pad` on `PATH`. |
| `STICKY_PAD_GL=1` | Load the OpenGL driver stack as well as Vulkan. See [Graphics](#graphics-and-sticky_pad_gl). |

On Omarchy, set a variable for the pad with `hl.env` in your Hyprland config,
for example `hl.env("STICKY_PAD_GL", "1")`. Then quit the pad with `Ctrl+Q` and
press `SUPER+N` to start it again.

## The toggle script

`sticky-pad-toggle` takes `show`, `hide`, or `toggle` (the default). It uses the
Lua dispatch form (`hl.dsp.*`), so it needs Hyprland's Lua configuration. A
`hyprland.conf` setup is not supported.

The script needs `jq`. When no pad runs, `show` and `toggle` start one, through
`uwsm-app` if uwsm is installed. `hide` with no pad running does nothing.

The window rule in [`contrib/hypr.lua`](../contrib/hypr.lua) starts the pad
hidden on the `special:sticky-pad` workspace. `sticky-pad-toggle` moves it to
your current workspace, where it tiles like any other window, and hides it
again. Without the autostart line, the first `SUPER+N` starts the pad.

## Graphics and `STICKY_PAD_GL`

gpui opens a Vulkan backend and an OpenGL backend. When it renders with
Vulkan, the OpenGL side still loads each EGL driver on the system, for example
the Mesa GL driver and the NVIDIA EGL stack. These drivers use memory and
threads, but the pad does not use them.

- If a Vulkan driver is installed, the pad tells glvnd to load no EGL driver.
  The window renders through Vulkan.
- If no Vulkan driver is installed, the pad does not change the environment.
  The OpenGL fallback works as usual.
- If a Vulkan driver is installed but cannot open the window, for example in a
  virtual machine, the pad prints the error. Then it starts again once with
  `STICKY_PAD_GL=1`.
- If you set `__EGL_VENDOR_LIBRARY_FILENAMES` or `__EGL_VENDOR_LIBRARY_DIRS`,
  the pad does not change it.

If the pad shows no window or renders incorrectly, start it with
`STICKY_PAD_GL=1`.
