-- qamus keybindings for Hyprland (Lua config, Omarchy 4.6).
--
-- Load it from ~/.config/hypr/bindings.lua with the block in README.md, or
-- paste the two o.bind lines there. Check a key is free first:
--   omarchy menu keybindings --print | grep -i 'CTRL + Q'
--
--   SUPER + CTRL + Q          toggle the dictionary
--   SUPER + SHIFT + CTRL + Q  open it prefilled with the highlighted text
--                             (the primary selection, no copy needed)

local id = "io.github.korex-f.qamus"

-- Directory of this file, so the selection script is found wherever the
-- plugin is installed (~/.config/omarchy/plugins/<id>/ by default).
local here = debug.getinfo(1, "S").source:match("^@(.*)/hypr/[^/]+$")
  or ((os.getenv("HOME") or "") .. "/.config/omarchy/plugins/" .. id .. "/integrations/omarchy")

o.bind("SUPER + CTRL + Q", "Dictionary (qamus)", "omarchy-shell shell toggle " .. id)
o.bind("SUPER + SHIFT + CTRL + Q", "Dictionary: look up selection", here .. "/bin/qamus-lookup-selection")

return true
