-- A copy of the end of linux-dotfiles home/.config/hypr/config/leader.lua, for the tests: the heading it
-- shares with binds.lua and the two binds that open the leader.
local function openLeader() close(); open("leader") end

-- 1. Apps
-- (A heading as in binds.lua: the keybind list puts these two in its Apps tab; the keymap writes them on Super, f, j.)
-- A release bind only fires when no other key was pressed while Super was held, so Super combos stay instant.
hl.bind("SUPER + Super_L", openLeader, { description = "Tap Super: leader keys (Space: app launcher)", release = true })
-- kanata sends F19 for f and j pressed together (kanata/config.kbd); XKB renames F13+, so it is bound by keycode.
hl.bind("code:197", openLeader, { description = "f + j together: leader keys" })

-- The submap names ("leader", "leader a", ...): hyprland.lua keeps HyprVim's which-key off them, as
-- WhichKey.qml draws the leader groups itself.
