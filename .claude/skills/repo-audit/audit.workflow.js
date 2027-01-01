export const meta = {
  name: 'repo-audit',
  description: 'Read-only audit of every app and crate: bugs, speed, memory, consistency and suggestions, each finding checked by a verifier',
  phases: [
    { title: 'Review', detail: 'one reviewer per app group, and one across all apps' },
    { title: 'Verify', detail: 'one verifier per entry in PAIRS tries to refute each finding' },
  ],
}

// The audit half of the audit skill (.claude/skills/repo-audit/SKILL.md). Reviewers find, checkers refute; nothing is
// edited. When apps are added or grow, change UNITS and PAIRS below: a reviewer reads 4,000 to 8,000 lines, and
// a checker takes one or two reviewers. args, optional: { extra: { <unit key>: "more for that reviewer" } }, for
// what only this run knows, such as an uncommitted change to look at closely.
const EXTRA = (args && args.extra) || {}

const FINDINGS = {
  type: 'object',
  properties: {
    findings: {
      type: 'array',
      items: {
        type: 'object',
        properties: {
          id: { type: 'string' },
          kind: { type: 'string', enum: ['bug', 'speed', 'memory', 'consistency', 'suggestion'] },
          severity: { type: 'string', enum: ['high', 'medium', 'low'] },
          app: { type: 'string' },
          file: { type: 'string' },
          line: { type: 'integer' },
          title: { type: 'string' },
          detail: { type: 'string' },
          scenario: { type: 'string' },
          fix: { type: 'string' },
          size: { type: 'string', enum: ['small', 'medium', 'large'] },
        },
        required: ['id', 'kind', 'severity', 'app', 'file', 'line', 'title', 'detail', 'scenario', 'fix', 'size'],
      },
    },
    notes: { type: 'string' },
  },
  required: ['findings', 'notes'],
}

const VERDICTS = {
  type: 'object',
  properties: {
    verdicts: {
      type: 'array',
      items: {
        type: 'object',
        properties: {
          id: { type: 'string' },
          verdict: { type: 'string', enum: ['confirmed', 'plausible', 'refuted'] },
          reason: { type: 'string' },
          severity: { type: 'string', enum: ['high', 'medium', 'low'] },
          fix: { type: 'string' },
        },
        required: ['id', 'verdict', 'reason'],
      },
    },
  },
  required: ['verdicts'],
}

const READ_ONLY = `This is a read-only audit. Do not edit, create or delete any file, and do not run cargo (build, test, clippy, run): the main session is already running clippy on the shared target folder, and builds here take minutes. Reading files, grep, ls and git (log, blame, diff, show) are fine.`

const DIMENSIONS = `Look for, most important first:
1. Bugs: wrong behaviour a user would hit. Logic errors; edge cases (empty input, unicode, huge input, missing files or tools, network failure, a process that never answers); panics from unwrap, expect, indexing or slicing on input that can be wrong; races between threads; stale replies that slip past generations; locks held across slow work; threads or child processes that leak or never end; files written non-atomically that a crash or a second copy could leave broken; errors swallowed so a failure looks like success; unsound unsafe code or FFI.
2. Speed: work on the window's thread that can block it (file I/O, processes, network, big decodes), work repeated every frame that could be done once, needless clones or allocations on hot paths, O(n^2) where n can be large, polling more often than needed, processes spawned more than needed, slow start-up.
3. Memory: caches, queues, histories or textures that grow without limit or are never freed, whole files read where a part would do, large values cloned or kept alive longer than needed.
4. Consistency: breaks from CLAUDE.md's rules (for example: file locations only from paths.rs; a config option needs its struct field, its default, a commented entry in the default config and a README row; README tables must match the real keys, flags and options; the footer shows a hint for each key; test names are sentences; tests that touch the real screen or clipboard are ignored), and places in your scope where apps solve the same problem differently for no reason.
5. Suggestions: improvements worth making to each app (features, UX, robustness) that fit its job as a lean replacement for a heavier app on this one PC (Linux, Hyprland, Noctalia shell). At most 5 per app, best first. No bloat, no features for their own sake, no rewrites.`

const EVIDENCE = `Every finding needs the file (repo-relative) and line (0 if it has none, as for some suggestions), what happens, a concrete scenario (inputs or state leading to the wrong result; for speed or memory, how often the code runs and what it costs; for a suggestion, what the user gains), and a short proposed fix with its size. Severity: high = a crash, data loss, a secret leaking, or a main feature broken; medium = wrong behaviour in a real but less common case, or a slowdown or leak a user would notice; low = the rest. If you are not sure a bug is real, trace the code until you are, or say so in the detail and mark it low. Skip style nits and anything clippy or rustfmt catches. Report what matters; do not pad the list. In notes, say what you could not cover or check.`

function reviewPrompt(u) {
  return `You are auditing part of this Cargo workspace of small Rust desktop apps; CLAUDE.md, already in your context, describes each app's architecture.

Your scope: ${u.scope}
Read every source file in scope in full, not in excerpts, and each app's README.md, Cargo.toml, install.sh and config.default*.toml. Read code outside your scope (shared crates, callers) only where you need it to judge something inside it; other reviewers cover the rest.
${u.extra}${EXTRA[u.key] ? '\n' + EXTRA[u.key] : ''}

${READ_ONLY}

${DIMENSIONS}

${EVIDENCE}
Give each finding the id "${u.key}-N" (N counting from 1) and set app to the app or crate it is in.`
}

const UNITS = {
  launcherUi: {
    key: 'launcher-ui',
    scope: `rLauncher's window, UI and input. In apps/rlauncher: src/ui/, window.rs and window/, hotkey.rs and hotkey/, main.rs, events.rs, system_theme.rs and system_theme/, icons.rs and icons/, startup.rs, log.rs, and tests/program.rs. Another reviewer has the rest of rLauncher (clipboard, accounts, keywords, search, config, paths and the other services).`,
    extra: `Read apps/rlauncher/README.md first: its file table and window quirks (a resize that arrives a frame late, hiding on the workspace special:rlauncher, the hidden window's logic running only every 250 ms, the clipboard read 150 ms after a change) explain code that looks wrong but is deliberate.`,
  },
  launcherServices: {
    key: 'launcher-services',
    scope: `rLauncher's services and data. In apps/rlauncher: src/clipboard/ (store, watcher, the Wayland side), accounts.rs, keywords.rs, search.rs, item.rs, calculator.rs, config.rs, paths.rs, indexer.rs, files.rs, apps.rs and apps/, command_files.rs, usage.rs, web.rs, battery.rs and battery/, shell.rs, system.rs, plus config.default.toml and noctalia/. Another reviewer has the window, UI and hotkeys.`,
    extra: `Read apps/rlauncher/README.md first. Look hard at secrets: a Bitwarden password or the Todoist token must never reach a web search, the clipboard history, the log or a file, and a copied secret must be cleared as configured. The clipboard history (history.json and images/) is shared between the watcher thread and the window: check its locking, its growth and what a crash mid-write leaves behind.`,
  },
  viewers: {
    key: 'viewers',
    scope: `rPDF (apps/rpdf), rView (apps/rview) and the shared crate crates/viewer.`,
    extra: `crates/viewer is used by every app with a window but rLauncher, so a bug there is a bug in all of those. Check the document and loader threads' queues and generations, the picture and texture caches (are old pages, pictures and SVG redraws ever evicted?), rView's hand-written libmpv FFI (video/mpv.rs) and its GL resources for soundness and leaks, and reloads.`,
  },
  tasks: {
    key: 'tasks',
    scope: `rTasks (apps/rtasks) and the crates crates/todoist, crates/bitwarden and crates/fake-server.`,
    extra: `The Todoist token, which comes from Bitwarden Secrets Manager, must stay in memory only: never in a file, a log, an error message or the cache. crates/bitwarden also holds the vault client that only rLauncher uses, where the same goes for the master password. Check what happens when Todoist, bws or bw serve are slow, missing, down, or answer with errors or unexpected JSON.`,
  },
  serversProjects: {
    key: 'servers-projects',
    scope: `rServers (apps/rservers), rProjects (apps/rprojects) and the crates crates/servers, crates/projects and crates/agents.`,
    extra: `rServers --status must print servers.py's line byte for byte, and rProjects --status repos.py's JSON, since the bar runs them: check their edge cases (a server down, a timeout, odd characters in names). Both run many processes and requests: check time limits, processes that could hang or be left behind, and work done on the window's thread.`,
  },
  walls: {
    key: 'walls',
    scope: `rWalls (apps/rwalls) and the crates crates/picture-cache and crates/settings.`,
    extra: `rWalls downloads from Wallhaven and caches thumbnails: check the cache's growth, partial downloads, the API key's handling, the crop arithmetic in crop.rs (off-by-one, overflow, odd monitor sizes and scales), and the keys held while a preview loads.`,
  },
  libraryRemote: {
    key: 'library-remote',
    scope: `rLibrary (apps/rlibrary), rRemote (apps/rremote) and the crates crates/library and crates/disks.`,
    extra: `rLibrary writes notes in the user's Obsidian vault through crates/library's frontmatter.rs: any way it could corrupt a note, change its body, lose a field or leave a half-written file is high severity. Its AniList token must stay in memory only. Check what happens when AniList is slow, down, or answers with errors or unexpected JSON. rRemote serves private data to a phone through Tailscale Serve: check that no request gets past access.rs, and that nothing in web/ puts text in as HTML.`,
  },
  agentsDictate: {
    key: 'agents-dictate',
    scope: `rAgents (apps/ragents), rDictate (apps/rdictate), rMatrix (apps/rmatrix), rToday (apps/rtoday) and the crates crates/resident and crates/hyprland.`,
    extra: `rAgents --hook and --status-line run on Claude Code's hot path for every hook and status refresh: they must be fast, must never block or fail Claude Code, and must cope with no running copy, a stale socket or a half-started copy. Check the state file is written so readers never see half of it. rDictate types into whatever window has focus and records the microphone: check a stuck recording, a cancelled or overlapping press, a model that fails to load, and audio buffers that could grow without limit. crates/resident and crates/hyprland are shared by several apps, so a bug there is a bug in each. rMatrix and rToday take over the terminal: check that every way out puts it back. rToday shows text from tasks and prompts: check that no control character in it reaches the terminal.`,
  },
}

const CROSS = {
  key: 'cross',
  scope: `the whole workspace, comparing apps with each other`,
  prompt: `You are auditing this Cargo workspace of small Rust apps and the crates they share; CLAUDE.md, already in your context, describes them. The other reviewers are reading the apps in depth for bugs. Your job is what none of them can see: how the apps compare with each other, and the shared crates.

Read every crate under crates/ in full, its config.default.toml included, the root Cargo.toml and README.md, and every app's README.md, Cargo.toml, install.sh and config.default*.toml. Then read each app's main.rs and the modules that do the same job across apps: one copy per home, the *_HOME variable and paths, worker threads with their Request/Reply and generations, config loading and fallback, footers and keys, caches, logging. Use grep to find the same thing done in several places.

Look for:
1. Code duplicated in two or more apps that CLAUDE.md's rule ("Code shared by two apps goes into a crate under crates/ once a second app needs it") says belongs in a crate. Name every copy and what the crate would hold.
2. The same problem solved differently for no reason: one copy per home, *_HOME isolation, config that never stops the program (compiled-in default, a test that it matches Default, a broken file falling back with a message), how errors and missing tools are shown, how keys and hints are built, install.sh steps, desktop entries, cache and log locations.
3. An app that falls behind the others: a robustness feature most apps have and one lacks, a test the others have and it lacks, a README table out of step with its code.
4. Bugs in the shared crates, since they hit every app that uses them.
5. Workspace-level speed and size: the release profile, two versions of the same dependency, heavy features turned on but unused, build-time costs.
6. Suggestions that would improve several apps at once. At most 8, best first.
${EXTRA.cross || ''}

${READ_ONLY}

${EVIDENCE}
Give each finding the id "cross-N" (N counting from 1) and set app to "workspace", the crate, or the apps it concerns.`,
}

function verifyPrompt(pair, findings) {
  return `You are checking audit findings for this Cargo workspace of small Rust desktop apps; CLAUDE.md, already in your context, describes each app. The findings below come from reviewers who covered: ${pair.map(u => u.scope).join(' | ')}. No one has checked them, and some will be wrong: your job is to try to refute each one by reading the code yourself.

For each finding, by kind:
- bug: read the cited code and its callers and trace whether the scenario can really happen. Look for guards elsewhere, invariants that rule the input out, and tests that already cover it.
- speed or memory: check the code really runs where and as often as claimed, and that the cost or growth is real (is the cache really unbounded, or is it capped or cleared somewhere?).
- consistency: check the rule really is in CLAUDE.md, or the convention really is followed elsewhere, and that this code breaks it.
- suggestion: check it is not already implemented or configurable, that it fits the app's job as a lean replacement for a heavier app, and that the proposed fix would work with the code as it is.

Verdicts: confirmed (you checked and it holds), plausible (likely real, but you could not fully establish it), refuted (wrong, already handled, or not worth doing; say why). Give a corrected severity or fix only when the reviewer's is wrong; leave those fields out otherwise. Return exactly one verdict for every id below; skip none.

${READ_ONLY}

Findings (${findings.length}):
${JSON.stringify(findings, null, 1)}`
}

const PAIRS = [
  [UNITS.launcherUi, UNITS.launcherServices],
  [UNITS.viewers, UNITS.tasks],
  [UNITS.serversProjects, UNITS.walls],
  [UNITS.libraryRemote, UNITS.agentsDictate],
  [CROSS],
]

const results = await pipeline(
  PAIRS,
  pair => parallel(pair.map(u => () =>
    agent(u.prompt || reviewPrompt(u), { label: `review:${u.key}`, phase: 'Review', schema: FINDINGS, effort: 'high' })
      .then(r => r && { unit: u.key, notes: r.notes, findings: r.findings }))),
  (reviews, pair) => {
    const done = (reviews || []).filter(Boolean)
    const missing = pair.filter(u => !done.some(r => r.unit === u.key)).map(u => u.key)
    const findings = done.flatMap(r => r.findings)
    log(`${pair.map(u => u.key).join(' + ')}: ${findings.length} findings to verify`)
    if (!findings.length) return { reviews: done, missing, findings, verdicts: [] }
    return agent(verifyPrompt(pair, findings), {
      label: `verify:${pair.map(u => u.key).join('+')}`, phase: 'Verify', schema: VERDICTS, effort: 'high',
    }).then(
      v => ({ reviews: done, missing, findings, verdicts: v ? v.verdicts : null }),
      e => ({ reviews: done, missing, findings, verdicts: null, error: String(e) }),
    )
  },
)

const SEV = { high: 0, medium: 1, low: 2 }
const KIND = { bug: 0, memory: 1, speed: 2, consistency: 3, suggestion: 4 }
const kept = [], refuted = [], notes = [], missing = []
let unverified = 0
results.forEach((r, i) => {
  if (!r) { missing.push(...PAIRS[i].map(u => u.key)); return }
  missing.push(...r.missing)
  for (const rev of r.reviews) notes.push({ unit: rev.unit, notes: rev.notes })
  const byId = new Map((r.verdicts || []).map(v => [v.id, v]))
  for (const f of r.findings) {
    const v = byId.get(f.id)
    if (v && v.verdict === 'refuted') { refuted.push({ id: f.id, title: f.title, reason: v.reason }); continue }
    if (!v) unverified++
    kept.push({
      ...f,
      verdict: v ? v.verdict : 'unverified',
      check: v ? v.reason : (r.error || 'no verdict returned'),
      severity: (v && v.severity) || f.severity,
      reviewer_severity: f.severity,
      fix: (v && v.fix) || f.fix,
    })
  }
})
kept.sort((a, b) => SEV[a.severity] - SEV[b.severity] || KIND[a.kind] - KIND[b.kind] || a.id.localeCompare(b.id))
log(`kept ${kept.length} (${unverified} unverified), refuted ${refuted.length}${missing.length ? `, reviewers missing: ${missing.join(', ')}` : ''}`)
return { kept, refuted, notes, missing }
