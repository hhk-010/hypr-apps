---
name: work-through-todo
description: Work through this workspace's TODO.md from the top, one open item at a time. For each one, check whether it's already done, show hhk a plan and wait for a yes, do it with its tests, tick it off and commit, then go straight on to the next until none is left. Use when hhk types /work-through-todo or asks to work through TODO.md.
argument-hint: "[words from an item, or an app's name: start there instead of at the top]"
---

# /work-through-todo: work through TODO.md

`TODO.md` is the workspace's plan, one section per app. Only `- [ ]` lines are tasks; an item's wrapped lines are
indented under it. A section's opening paragraph is the why behind its items: read it. "Later:" sections and
"Ideas" are prose with no boxes, not tasks, unless hhk turns one into an item. A ticked item stays until it has
been ticked for a while (the file's own header), so don't delete one unasked.

Start at the first `- [ ]` item from the top. With an argument, start at the first open item that contains its
words, or the first open one in that app's section. For each item:

1. **Say which one.** Quote it with its section, and say how many open items are left.

2. **Check whether it's already done**, before planning anything:
   - `git log --oneline -i --grep '<word>'`, and `git grep -i '<word>' -- apps/<app> crates` plus the app's
     `README.md`.
   - **"Try it on the PC" items** have no trace in git. Ask hhk whether they've tried it, and look at what you can:
     whether the installed copy in `~/.local/bin` is as new as the code (the build date beside the last commit to
     `apps/<app>`), and its logs or state.

   Report what you found, with paths, lines or commits, and call it **done**, **partly done** (say what's missing)
   or **not done**. If the item is unclear, say what you think it means and ask before planning.

3. **Ask hhk** with AskUserQuestion. The dialog can hide your message, so the question names the item and gives the
   gist in a line or two.
   - **Already done:** "Tick it off" (first), "Not done: plan it", "Skip for now", "Drop it".
   - **Code to write:** first write the plan in your message: the modules that change and why (pure modules for the
     logic, `app.rs` as glue, a shared crate only once a second app needs it), the tests to add (sentence names), the
     README rows a key, flag or config option changes, `CLAUDE.md` if the architecture changes, and the commit
     subject. Keys follow vim (`j`/`k`, `gg`/`G`, `Ctrl+d`/`Ctrl+u`, `/`, `n`/`N`, `q`/Esc), through `crates/viewer`'s
     key reader. Then ask: "Go ahead" (first), "Change the plan", "Skip for now", "Drop it".
   - **"Try it on the PC" / clicks:** the plan splits the try in two: what you run on the real desktop (install the
     current build with `./apps/<app>/install.sh`, which restarts the running copy, then the app's real calls,
     read-only against hhk's own data: never close, add or change a real Todoist task or Bitwarden item unasked),
     and the exact steps for hhk to click, in order, with what each should show. Ask: "Go ahead" (first), "Change
     the plan", "Skip for now", "Drop it".
   - **"Change the plan":** take hhk's notes, show the new plan, ask again. Never start on a plan hhk hasn't
     approved.

4. **Do it** the way `CLAUDE.md` says:
   - `cargo fmt`, `cargo test -p <app>`, and `cargo clippy --all-targets -- -D warnings` with no warning. A change in
     a crate runs the tests of every app that uses it (`crates/viewer` also needs its own clippy runs, in
     `CLAUDE.md`). An older app (rLauncher, rPDF, rView, rTasks) must still build for Windows: `cargo clippy -p <app>
     --all-targets --target x86_64-pc-windows-gnu -- -D warnings`.
   - A window: test it under a headless sway of its own, as the app's section in `CLAUDE.md` says, with `grim` and
     one `wtype` per batch of keys. Clicks can't be tested there: they go to hhk.
   - A try on the PC: run your half, then give hhk the steps and wait for what they saw. Each problem found is
     either fixed in this item (if small, after asking) or becomes a new `- [ ]` item under the app; tell hhk.
   - A hotkey, popup size or window rule lives in the dotfiles (`~/linux-dotfiles`), not here. That half is
     committed there, by its own `CLAUDE.md` and commit rules, and the plan says so.

   If the work turns out bigger than the plan, or different, stop and ask before going on.

5. **Tick it off and commit** before the next item starts, so each commit holds one item:
   - Done: change its `- [ ]` to `- [x]` and stage only this item's files and `TODO.md`. A plan hhk approved names
     its commit subject, so approving it asks for that commit: an imperative sentence with no prefix, plain
     English, the why in the body (`CLAUDE.md`'s Conventions). Never push.
   - "Tick it off": tick it and commit `Tick off <item> in TODO.md, already done`.
   - "Drop it": delete the line and its wrapped lines, and commit `Drop <item> from TODO.md`.
   - "Skip for now": change nothing, and don't come back to it in this run.

6. **Next.** Report the item in a few lines (what changed, what was tested, what hhk still has to try), then go
   straight on to the next open item. Don't ask whether to carry on: "Skip", "Drop" and hhk stopping you are the
   brakes.

## When the list is done

When only skipped items are left open, or none, sum up the run: done (with commits), ticked as already done,
dropped, skipped. Then offer to delete items ticked long ago (`git log -L` or `git blame` on `TODO.md` shows when),
in one commit.

## Rules

- One item at a time, top to bottom. Don't plan several at once.
- A new task hhk mentions on the way goes into `TODO.md` under its app's section; tell hhk.
- The working tree often has unrelated uncommitted work: stage only this item's files.
