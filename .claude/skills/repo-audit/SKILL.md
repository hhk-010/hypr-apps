---
name: repo-audit
description: Audit every app and shared crate in this workspace for bugs, speed, memory, consistency and suggestions with a workflow of reviewers and checkers, then fix the findings with a second workflow. Only when the user types /repo-audit or /repo-audit fix.
argument-hint: "[fix [audit/<date>.json]]"
disable-model-invocation: true
---

# Audit the workspace, then fix what it finds

Two workflows, each costing a few million tokens, so they run only when asked. `/repo-audit` reads the whole workspace
and writes a report. `/repo-audit fix` fixes the findings the user picks. They are kept apart so the user reads the
report and decides before anything changes. The scripts are beside this file; `<skill>` below is
`.claude/skills/repo-audit` under the repository root, and scriptPath wants it as an absolute path.

## /repo-audit

1. **Scout.** Run `git status`, and count the lines of Rust per app and crate:
   `for d in apps/* crates/*; do echo "$d $(find $d -name '*.rs' | xargs cat | wc -l)"; done`.
   An uncommitted change is fine. Name it to the reviewer of its app through `args.extra` (below), so they look
   at it closely.
2. **Fit the groups.** `audit.workflow.js` has one reviewer per group of apps in `UNITS`, and pairs reviewers for
   the checkers in `PAIRS`. A reviewer should read 4,000 to 8,000 lines, so split an app over about 10,000:
   rLauncher is split into its window and its services. Put a new app in a group of its kind, with an `extra`
   that names what is risky in it (secrets, files it writes, processes it starts). Keep the `cross` reviewer, which
   compares the apps with each other and reviews the shared crates.
3. **Baseline.** Start `cargo clippy --workspace --all-targets -- -D warnings` in the background. The reviewers
   are told not to run cargo.
4. **Run** `Workflow({scriptPath: "<skill>/audit.workflow.js", args: {extra: {"<unit key>": "..."}}})`. The
   reviewers and checkers run at high effort. The first run, in December 2026, took 12 agents, 2.5 million
   tokens and 16 minutes.
5. **Report.** The result is in the task's output file, as JSON under `result`. Save it to the scratchpad as
   `result.json`. Look through the titles for one issue that two reviewers both reported, then run
   `python3 -I <skill>/report.py result.json audit/<date>.md audit/<date>.json --merge a,b --merge c,d,e --intro intro.md --patterns patterns.md`.
   The first id of each merge is the one kept. `intro.md` is what only this run knows (the clippy baseline, the
   uncommitted change). `patterns.md` is a short list of problems that recur across apps, written from the
   findings. Check every high finding against the code yourself before telling the user about it.
6. **Tell the user** the counts, a short table of what to fix first, the patterns, and where the report is. Then
   ask what to fix.

## /repo-audit fix

1. **Ask**, in one AskUserQuestion, what the report cannot decide:
   - which suggestions to build (default none, since they are features);
   - whether moving copied code into crates happens in this run's last step or in a later run;
   - where the commits go (default: a branch `audit-fixes` off main, one commit per app). Never push.
2. **Plan.** `python3 -I <skill>/plan.py audit/<date>.json > plan.json` sorts findings by the folder their file is
   in. The workflow refuses to run while anything is left in `unsorted`, so edit `plan.json` by hand:
   - a finding that concerns several apps goes to each of them, under `apps.<app>`, and each fixes its own part;
   - a finding whose fix adds or changes a dependency, touches a crate and its users at once, or moves code between
     apps goes to a `shared` step. The app agents run side by side in one working tree and may change only their
     own folder. Make two steps if the list is long: one for paths, config and one copy per home, one for the rest;
   - suggestions the user picked go under `suggestions.<app>`.
   `plan.py` also lists in `dirty` the files with uncommitted changes, from `git status`. Those are the user's
   work, which no agent touches, so agents commit the files they changed by name, never a whole folder.
3. **Branch.** Run `git switch -c audit-fixes`. In `plan.json`, set `base` to the output of `git rev-parse HEAD`,
   `branch` to the branch name, and `trailer` to the commit attribution lines from the session's reminder. Leave
   the report and the skill uncommitted. The agents add files only by name or folder, so they never sweep them in.
4. **Run** `Workflow({scriptPath: "<skill>/fix.workflow.js", args: <plan.json>})`. It works in this order:
   - the shared crates first, with one agent, since every app builds on them;
   - then every app at once, one agent each, with a reviewer per group who checks the group's commits and repairs
     them;
   - then the `shared` steps, one at a time;
   - last, one agent runs fmt, clippy and every test across the workspace, and reviews the crate and shared-code
     commits.
   App agents run at medium effort. Everything else runs at high, which `effort` in the plan can change. The first
   run, in December 2026, took 21 agents, 2.8 million tokens and 77 minutes, for 124 findings.
5. **Check it yourself.** On the branch, run `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`
   and `cargo test --workspace --no-fail-fast`. Look at `git log` for CLAUDE.md: the agents may refuse to edit it.
6. **Report.** Save the result's JSON (under `result` in the task's output file) as `audit/<date>-fixes.json`, then
   run `python3 -I <skill>/fixes.py audit/<date>-fixes.json audit/<date>-plan.json audit/<date>-fixes.md --intro intro.md`.
   `intro.md` holds what you found in step 5, and what the user must do or decide before merging. Tell the user
   the check's verdict, what is left, and what to try in the real windows.

## Why it is built this way

- Reviewers only find and checkers only refute. A checker that tries to disprove each finding keeps false ones out
  of the report. Checkers are still lenient (3 refusals in 187 the first time), so the fixers check each finding
  again before they change any code.
- The app agents share one working tree and one `target/` folder, not a worktree each. Eleven worktrees would each
  build GPUI and whisper.cpp from nothing. So each agent changes, builds, formats and commits only its own folder
  (`git commit -- apps/<app>`), and never changes dependencies, because `Cargo.lock` is shared.
- Code shared between apps moves last, one step at a time, once no app agent is running.
- Every stage after the fixers earns its place. In the first run, the reviewers found 19 problems in the fixes and
  repaired 18, and the check found 4 regressions from the shared-code steps that no reviewer had seen. One was `g` in rProjects
  running the key after it, and one was a crash in the egui status line.
- What the first run could not do here: check the Windows builds, since this machine has no Windows target, so the
  user runs clippy on the Windows PC before merging. Tests that start processes or servers in parallel can flake
  in a full run (two were fixed, and rWalls' "Text file busy" test is still there): run a failing test on its own
  before blaming a fix.
