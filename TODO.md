# TODO

Ideas and planned work. Tick a task when it lands; delete it once it has been ticked for a while, since git keeps
the history.
`/work-through-todo` works through it from the top, one item at a time.

From December 2026 the work below is for Linux only, under Hyprland with Noctalia: new apps get no `install.ps1`,
and new features in the older apps need not work on Windows.

## Later: system updates in a window

`system-update` runs yay, then lists the `.pacnew` files and says whether to reboot. A window could show what will
be updated before it runs, but sudo and yay's questions make it fiddly, so it may stay a script. Not decided
yet.

## Ideas

- GPUI (Zed's UI framework) was first tried on rTasks (gpui 0.3, December 2026). It needs Rust 1.100 and a GPU
  (Vulkan). It looks more finished without styling work (crisp text, soft shadows, rounded corners), and it animates
  elements inside the window with a duration and an easing curve, where egui eases only single values. Hyprland's
  own animations, the slides and fades of every window, are the compositor's and come whatever the toolkit.
- So the popups after it (rServers, rProjects, rKeys, rWalls) are written in GPUI too, perhaps with the bezier curves of
  the Hyprland config so the two feel alike. rAgents and rShelf, being small, could follow. rPDF and rView stay on
  egui, which suits drawing pages and pictures and is lighter; rLauncher moves last if at all, since it has the
  most window workarounds.
