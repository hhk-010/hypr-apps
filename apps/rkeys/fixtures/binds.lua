-- A copy of parts of linux-dotfiles home/.config/hypr/config/binds.lua, for the tests: its headings and the
-- bind lines whose descriptions they claim.
local mainMod = "SUPER"
local noctCall = "noctalia msg "
local projects = require("config.projects")

local bind = hl.bind
local function super(key) return mainMod .. " + " .. key end
-- 1. Apps
-- Tap Super alone opens the leader keys (config/leader.lua); Space there is the app launcher.
bind(super("Space"),  launcher, { description = "App launcher" })
-- One app, one letter, and the leader has the same letter (config/leader.lua): leader a for apps in their own
-- window, leader p for the project tools (lazygit, yazi, hunk), popups over the Code window.
-- Only apps used every day get a SUPER key. The rest have just a leader key: a c Chrome, a u Claude usage,
-- a q qBittorrent, a d the rest of the download stack (Sonarr, Radarr, Prowlarr), a k colour picker, p c lazydocker.
-- Descriptions read "What (app, workspace)"; the workspace is where the app opens.
bind(super("Return"), run(TERMINAL),                     { description = "Terminal (Ghostty)" })
bind("code:194",      run(TERMINAL),                     { description = "Double Ctrl: terminal (Ghostty)" })
bind(super("B"),      browser,                           { description = "Browser (Zen, Web)" })
bind("code:192",      browser,                           { description = "Double Left Alt: browser (Zen, Web)" })
bind(super("E"),      projects.tool("files"),            { description = "Files (yazi popup in the current project, Code)" })
bind(super("N"),      editor,                            { description = "Editor (Neovim)" })
bind(super("O"),      obsidian,                          { description = "Notes (Obsidian popup)" })
bind(super("P"),      pdf,                               { description = "PDF (rPDF popup; the last one read if none is open)" })
bind(super("A"),      projects.terminal,                 { description = "Code window (tmux: the project's claude, claude, nvim, Code)" })
bind(super("G"),      projects.tool("git"),              { description = "Git (lazygit popup in the current project, Code)" })
bind(super("D"),      projects.tool("diff"),             { description = "Diff (hunk popup in the current project, Code)" })
bind(super("M"),      music,                             { description = "Music (cliamp popup)" })
bind(super("R"),      resources,                         { description = "Resources (btop popup)" })
bind(super("S"),      whatsapp,                          { description = "WhatsApp (popup)" })
bind(super("SHIFT + S"), whatsappBusiness,               { description = "WhatsApp Business (popup)" })
bind(super("T"),      tasks,                             { description = "Tasks (rTasks popup)" })
bind(super("Y"),      youtube,                           { description = "YouTube (web app, Media)" })
bind("XF86Calculator", calculator,                      { description = "Calculator (rLauncher: type a sum)" })

-- 2. Windows
-- Float / tile, flip split and the scratchpad are leader w t / w o, g s / w s s. Cycle layout (SUPER + Z) is with
-- the workspace binds below.
bind(super("Q"),     closeWindow,    { description = "Close window" })
bind(super("F"),     fullscreen,     { description = "Fullscreen" })
bind(super("Tab"),   windowSwitcher, { description = "Window switcher" })

local dirs = { H = "left", J = "down", K = "up", L = "right" }
local arrows = { Left = "left", Down = "down", Up = "up", Right = "right" }
for _, keys in ipairs({ dirs, arrows }) do
    for key, dir in pairs(keys) do
        bind(super(key),               hl.dsp.focus({ direction = dir }),       { description = "Focus " .. dir })
        bind(super("SHIFT + " .. key), hl.dsp.window.move({ direction = dir }), { description = "Move window " .. dir })
        bind(super("CTRL + " .. key),  resize(dir), { description = "Resize window " .. dir, repeating = true })
    end
end

bind(super("mouse:272"), hl.dsp.window.drag(),   { description = "Drag window" })
bind(super("mouse:273"), hl.dsp.window.resize(), { description = "Resize window with mouse" })
-- 3. Workspaces
for i = 1, NUM_WPM do
    bind(super(digitCode(i)),               hl.dsp.focus({ workspace = i }),       { description = "Go to workspace " .. i })
    bind(super("SHIFT + " .. digitCode(i)), hl.dsp.window.move({ workspace = i }), { description = "Send window to workspace " .. i })
end
bind(super("bracketleft"),  hl.dsp.focus({ workspace = "e-1" }), { description = "Previous workspace" })
bind(super("bracketright"), hl.dsp.focus({ workspace = "e+1" }), { description = "Next workspace" })
bind(super("SHIFT + bracketleft"),  hl.dsp.window.move({ workspace = "e-1" }), { description = "Send window to the previous workspace" })
bind(super("SHIFT + bracketright"), hl.dsp.window.move({ workspace = "e+1" }), { description = "Send window to the next workspace" })
bind(super("mouse_down"),   hl.dsp.focus({ workspace = "e+1" }), { description = "Next workspace" })
bind(super("mouse_up"),     hl.dsp.focus({ workspace = "e-1" }), { description = "Previous workspace" })
-- 4. Voice typing: rDictate (~/projects/personal-apps, apps/rdictate) keeps Whisper's model in memory
bind("code:196", script("rDictate --start"), { description = "Hold Right Alt: talk (push-to-talk)" })
bind("code:196", script("rDictate --stop"),  { description = "Release Right Alt: type what you said", release = true })

-- 5. Clipboard and tools
-- Ctrl+Insert / Shift+Insert copy and paste in both GUI apps and terminals; Shift+Delete cuts in GUI apps and does
-- nothing harmful in a terminal (Ctrl+X would: it starts Claude Code's Ctrl+X chords)
bind(super("C"),         hl.dsp.send_shortcut({ mods = "CTRL",  key = "Insert" }), { description = "Copy" })
bind(super("V"),         hl.dsp.send_shortcut({ mods = "SHIFT", key = "Insert" }), { description = "Paste" })
bind(super("X"),         hl.dsp.send_shortcut({ mods = "SHIFT", key = "Delete" }), { description = "Cut" })
bind("code:193",         clipboard,                                               { description = "Double Shift: clipboard history" })
bind(super("period"),    noct("panel-toggle launcher /emo"),                       { description = "Emoji picker" })
bind("Print",                noct("screenshot-region"),                            { description = "Screenshot region" })
bind(super("Print"),         noct("screenshot-fullscreen"),                        { description = "Screenshot fullscreen" })
bind(super("SHIFT + Print"), noct("plugin noctalia/screen_recorder:service all toggle"), { description = "Start / stop screen recording" })

-- 6. Desktop
bind(super("slash"),        keymap,        { description = "Keymap (every bind on the keyboard)" })
bind(super("I"),            notifications, { description = "Notifications" })
-- 7. Media and hardware keys
bind("XF86AudioRaiseVolume",  noct("volume-up"),       { description = "Volume up",       locked = true, repeating = true })
bind("XF86AudioLowerVolume",  noct("volume-down"),     { description = "Volume down",     locked = true, repeating = true })
bind("XF86AudioMute",         noct("volume-mute"),     { description = "Mute audio",      locked = true })
bind("XF86AudioMicMute",      noct("mic-mute"),        { description = "Mute microphone", locked = true })
bind("XF86AudioPlay",         noct("media toggle"),    { description = "Play / pause",    locked = true })
bind("XF86AudioPause",        noct("media toggle"),    { description = "Play / pause",    locked = true })
bind("XF86AudioNext",         noct("media next"),      { description = "Next track",      locked = true })
bind("XF86AudioPrev",         noct("media previous"),  { description = "Previous track",  locked = true })
-- The same three for keyboards without media keys (the laptop's): SHIFT + M, the music key, and < > beside it
-- (M , . in a row), mpv's previous / next. Noctalia controls one player, the one in the bar's media widget
-- (cliamp, YouTube, any MPRIS player); leader x m [ ] switches to another.
bind(super("SHIFT + M"),      noct("media toggle"),    { description = "Play / pause",    locked = true })
bind(super("SHIFT + comma"),  noct("media previous"),  { description = "Previous track",  locked = true })
bind(super("SHIFT + period"), noct("media next"),      { description = "Next track",      locked = true })
bind("XF86MonBrightnessUp",   noct("brightness-up"),   { description = "Brightness up",   locked = true, repeating = true })
bind("XF86MonBrightnessDown", noct("brightness-down"), { description = "Brightness down", locked = true, repeating = true })
