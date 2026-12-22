export const meta = {
  name: 'repo-audit-fix',
  description: 'Fix an audit report: shared crates first, then every app side by side with a reviewer per group, then code shared between apps, then a check of the whole workspace',
  whenToUse: 'From the repo-audit skill (/repo-audit fix), with a plan from plan.py as args',
  phases: [
    { title: 'Crates', detail: 'one agent fixes the shared crates, a commit per crate' },
    { title: 'Apps', detail: 'one agent per app fixes its findings, one commit per app' },
    { title: 'Review', detail: 'a reviewer per group of apps checks those commits and repairs them' },
    { title: 'Shared code', detail: 'moves code copied between apps into crates, one step at a time' },
    { title: 'Check', detail: 'fmt, clippy and every test across the workspace, and a review of the crate and shared-code commits' },
  ],
}

// The fix half of the audit skill (.claude/skills/repo-audit/SKILL.md). args is the plan: { report, branch, base,
// trailer, crates: [id], apps: { app: [id] }, groups: [[app]], shared: [[id]], suggestions: { app: [id] },
// effort?: { crates, fix, review, shared, check } }. The app agents share one working tree and one target folder,
// so each may change, build and commit only its own folder; whatever reaches further waits for a shared step.

const P = args
if (!P || !P.report || !P.base || !P.branch || !P.trailer || !P.groups) {
  throw new Error('args must be the plan from plan.py, with report, base, branch, trailer and groups set')
}
if (!Array.isArray(P.dirty)) {
  throw new Error('plan.dirty must list the files with uncommitted changes (plan.py fills it), even if there are none')
}
if (P.unsorted && P.unsorted.length) {
  throw new Error(`plan.unsorted still holds ${P.unsorted.length} findings: give each to crates, apps or shared first`)
}
const EFFORT = Object.assign({ crates: 'high', fix: 'medium', review: 'high', shared: 'high', check: 'high' }, P.effort || {})
const APPS = P.apps || {}
const SUGGESTIONS = P.suggestions || {}
const SHARED = (P.shared || []).filter(step => step.length)
const CRATES = P.crates || []

const OUTCOMES = {
  type: 'array',
  items: {
    type: 'object',
    properties: {
      id: { type: 'string' },
      outcome: { type: 'string', enum: ['fixed', 'partly_fixed', 'skipped', 'not_real'] },
      note: { type: 'string' },
    },
    required: ['id', 'outcome', 'note'],
  },
}
const FIX = {
  type: 'object',
  properties: {
    results: OUTCOMES,
    commits: { type: 'array', items: { type: 'string' } },
    tests: { type: 'string' },
    needs: { type: 'array', items: { type: 'string' } },
  },
  required: ['results', 'commits', 'tests', 'needs'],
}
const REVIEW = {
  type: 'object',
  properties: {
    problems: {
      type: 'array',
      items: {
        type: 'object',
        properties: {
          app: { type: 'string' },
          id: { type: 'string' },
          problem: { type: 'string' },
          repaired: { type: 'boolean' },
        },
        required: ['app', 'id', 'problem', 'repaired'],
      },
    },
    results: OUTCOMES,
    commits: { type: 'array', items: { type: 'string' } },
    tests: { type: 'string' },
  },
  required: ['problems', 'results', 'commits', 'tests'],
}
const CHECK = {
  type: 'object',
  properties: {
    commands: {
      type: 'array',
      items: {
        type: 'object',
        properties: { command: { type: 'string' }, result: { type: 'string' } },
        required: ['command', 'result'],
      },
    },
    problems: {
      type: 'array',
      items: {
        type: 'object',
        properties: { where: { type: 'string' }, problem: { type: 'string' }, repaired: { type: 'boolean' } },
        required: ['where', 'problem', 'repaired'],
      },
    },
    results: OUTCOMES,
    commits: { type: 'array', items: { type: 'string' } },
    state: { type: 'string' },
  },
  required: ['commands', 'problems', 'results', 'commits', 'state'],
}

const show = ids =>
  `python3 -I -c "import json,sys; ids=set(sys.argv[1:]); [print(json.dumps(f, indent=1, ensure_ascii=False)) for f in json.load(open('${P.report}'))['findings'] if f['id'] in ids]" ${ids.join(' ')}`

const ABOUT = `You are fixing findings from an audit of this Cargo workspace; CLAUDE.md, already in your context, describes the apps and their rules. The findings are in ${P.report}. Each has an id, kind, severity, file, line, title, detail, scenario, a proposed fix, the checker's note (check), a verdict (confirmed or plausible), and sometimes \`also\`: the same issue reported again, perhaps in another file.`

const HOW = `For each finding:
1. Check it yourself before changing anything. The auditors were sometimes wrong, and a plausible finding was never fully established. If it is not real, is already handled, or its fix would cost more than it gains, leave the code alone and say why (outcome not_real or skipped).
2. Fix the cause in the smallest change that does it, in the style of the code around it. The proposed fix is a hint, not an order.
3. For a bug, add a unit test that fails without the fix where that is practical: in the module's #[cfg(test)] mod tests, named as a sentence about behaviour. Nothing that needs the real screen, clipboard, network or a running Hyprland.
4. Keep the docs in step: a changed key, flag, config option or file goes into the app's README tables; a new config option needs its struct field, its default and a commented entry in config.default*.toml; a new key needs its footer hint. Doc comments say why, in plain English.
5. Build nothing beyond what a finding needs.
6. A new function or type gets a doc comment of its own. Never insert it between another item and that item's doc comment: in the first run this took the doc comment off four items.
rlauncher, rpdf, rview and rtasks also build for Windows and must keep doing so. No Windows target is installed here, so check their cfg gates by reading.`

const COMMIT = `Commit messages follow CLAUDE.md: an imperative subject with no prefix that says what changed for the user, and a body in plain English that says why and lists the finding ids it covers. End every message with a blank line and then exactly these lines:
${P.trailer}`

const DIRTY = `These files had uncommitted changes before the run started. They are hhk's work: never edit, stage or commit them: ${P.dirty.length ? P.dirty.join(', ') : 'none'}.`

const ALONE = `Add and commit the files you changed by name (git add <file>..., then git commit -m <message> -- <file>...), never a whole folder or git add -A: hhk's own uncommitted work may sit beside yours. ${DIRTY} Never push.`

const tree = folders => `Other agents are working in this same working tree at the same time, on branch ${P.branch}. So:
- Change files only under ${folders.join(' and ')}. Never touch another app, crates/, the root Cargo.toml, Cargo.lock, CLAUDE.md, the root README.md, .claude/ or audit/. If a fix needs a change outside your folder, a new or changed dependency, or a change to another app, do not make it: mark the finding skipped and put what it needs in \`needs\`.
- Build only your own package: cargo test -p <pkg>, cargo clippy -p <pkg> --all-targets -- -D warnings, cargo fmt -p <pkg>. Never a workspace-wide build or a plain cargo fmt: another agent's half-made edit would break it, and you would reformat their files. Cargo waits for the shared target folder's lock, so make several fixes between builds rather than building after each.
- Commit only the files you changed, by name: git add <file>..., then git commit -m <message> -- <file>.... Never add a whole folder: hhk's own uncommitted work may sit in it. ${DIRTY} If git reports an index.lock, wait a few seconds and try again. Never stash, reset, restore, check out files, rebase or amend: each would take or destroy another agent's work. Never push.`

function cratesPrompt() {
  return `${ABOUT}

You go first, and alone: no other agent is running. Your findings are in the shared crates: ${CRATES.join(', ')}. Print them with:
${show(CRATES)}
Some fixes reach into the apps that call the crate (for example a client that should be made once and kept, not once per call): you may change those call sites too.

${HOW}

The crates are used by several apps, so after your fixes run cargo fmt, cargo clippy --workspace --all-targets -- -D warnings, and cargo test -p for each crate you changed and every app that depends on it. If you changed crates/viewer, also run cargo clippy -p viewer --all-targets --no-default-features, and the same with --features gpui. Fix what fails. Make one commit per crate, with its call sites. Leave CLAUDE.md to the check at the end of the run: put each line of it your change makes wrong, and what it should say, in \`needs\`.

${COMMIT}

${ALONE}`
}

function fixPrompt(app) {
  const ids = APPS[app] || []
  const extra = SUGGESTIONS[app] || []
  return `${ABOUT}

Your app: apps/${app} (package ${app}). Your findings: ${ids.join(', ') || 'none'}. Print them with:
${show(ids.concat(extra))}
Some of them concern several apps (their app field names more than one): fix only ${app}'s part; the other apps have agents of their own.
${extra.length ? `Also build these suggestions, which the user chose, each with its README rows and footer hints: ${extra.join(', ')}.` : 'Suggestions are not part of this run.'}

${HOW}

When every finding is done, run cargo fmt -p ${app}, cargo clippy -p ${app} --all-targets -- -D warnings and cargo test -p ${app}, and fix what fails.${app === 'rpdf' ? ' The document tests need PDFium in apps/rpdf/pdfium; if it is missing, say so in tests rather than fetching it.' : ''} Then make one commit for the app.

${COMMIT}

${tree([`apps/${app}`])}`
}

function reviewPrompt(group, fixes) {
  const apps = fixes.map(f => f.app)
  const folders = apps.map(a => `apps/${a}`)
  const ids = apps.flatMap(a => (APPS[a] || []).concat(SUGGESTIONS[a] || []))
  return `${ABOUT}

The fixes for ${apps.join(' and ')} have just been committed on ${P.branch}. See them with git log --stat ${P.base}..HEAD -- ${folders.join(' ')} and git diff ${P.base}..HEAD -- ${folders.join(' ')}. Print their findings with:
${show(ids)}
The fixers' own account of what they did:
${JSON.stringify(fixes, null, 1)}

Review the commits as a careful reviewer would:
- Does each fix really fix its finding, without breaking anything else? Look for regressions, new panics or deadlocks, behaviour changed beyond what the finding needed, and tests that do not test what their names claim.
- Was a finding marked not_real or skipped wrongly? If you disagree and the fix fits inside these folders, make it, and give its new outcome in results.
- CLAUDE.md's conventions: README tables in step with keys, flags and options; config options complete; test names as sentences; doc comments that say why.
Then run cargo fmt -p, cargo clippy -p <pkg> --all-targets -- -D warnings and cargo test -p for each app. Repair what is wrong in one follow-up commit per app. If everything holds, change nothing. In results, list only the findings whose outcome you changed.

${COMMIT}

${tree(folders)}`
}

function sharedPrompt(ids, index, needs) {
  return `${ABOUT}

Every app's fixes are in, and you are the only agent running. Yours is step ${index + 1} of ${SHARED.length}: findings ${ids.join(', ')}, mostly code copied between apps that CLAUDE.md's rule says belongs in a crate ("Code shared by two apps goes into a crate under crates/ once a second app needs it"), or fixes that reach across several apps. Print them with:
${show(ids)}
${needs.length ? `The app agents also left these, which needed a change outside their own folder. Do them too, or say why not, with the id each names:\n${needs.map(n => `- ${n}`).join('\n')}\n` : ''}
Check each finding first, as the app agents did: where the copies differ for a reason, or merging them would cost more than it saves, say so and leave them. When you move code into a crate:
- use an existing crate where one fits, or make one under crates/ laid out like the others, with a description in its Cargo.toml naming every app that uses it;
- keep each app's behaviour as it was, except where the finding says one copy is wrong; where the copies differed, say in the commit which way you went and why;
- keep the Windows builds of rlauncher, rpdf, rview and rtasks compiling (cfg gates; no Windows target is installed, so check by reading);
- update each affected app's README file table and the root README. Leave CLAUDE.md to the check that runs after you: put each line of CLAUDE.md your change makes wrong, and what it should say, in \`needs\`.
Work one piece at a time: change it, run cargo fmt, cargo clippy --workspace --all-targets -- -D warnings and cargo test -p for every package it touches, commit it, then go on to the next.

${COMMIT}

${ALONE}`
}

function checkPrompt(needs) {
  return `${ABOUT}

Every fix is in on ${P.branch}, made since ${P.base}. You are the last agent and the only one running.
1. Run cargo fmt --check, cargo clippy --workspace --all-targets -- -D warnings, cargo clippy -p viewer --all-targets --no-default-features, the same with --features gpui, and cargo test --workspace. Fix what fails, in commits that say what broke.
2. Review the commits no reviewer has seen yet, those that touch crates/, the root Cargo.toml or CLAUDE.md (git log --stat ${P.base}..HEAD -- crates Cargo.toml CLAUDE.md, then git show each), as a careful reviewer would: regressions, an app's behaviour changed without a finding asking for it, tests that test nothing, docs out of step. Repair what is wrong, each in its own commit.
3. Keep CLAUDE.md, the root README and each app's README describing the code: the crates and who uses them, file tables, flags, keys, config options. CLAUDE.md is yours to edit (the user asked for this run, and CLAUDE.md asks to be kept in step); the earlier agents were told to leave it to you.
${needs.length ? `4. Earlier agents left these, because they needed a change outside their folder or to CLAUDE.md. Do them, or say why not:\n${needs.map(n => `- ${n}`).join('\n')}\n` : ''}
In state, say in two or three sentences whether the branch is ready to merge, and what the user should look at first. In results, list only findings whose outcome you settled or changed.

${COMMIT}

${ALONE}`
}

let crates = null
if (CRATES.length) {
  phase('Crates')
  crates = await agent(cratesPrompt(), { label: 'fix:crates', phase: 'Crates', schema: FIX, effort: EFFORT.crates })
  log(crates ? `crates: ${crates.commits.length} commits` : 'crates: the agent returned nothing')
}

const groups = await pipeline(
  P.groups,
  group => parallel(group.filter(app => (APPS[app] || []).length || (SUGGESTIONS[app] || []).length).map(app => () =>
    agent(fixPrompt(app), { label: `fix:${app}`, phase: 'Apps', schema: FIX, effort: EFFORT.fix })
      .then(r => r && { app, ...r }))),
  (fixes, group) => {
    const done = (fixes || []).filter(Boolean)
    const lost = group.filter(app => (APPS[app] || []).length && !done.some(f => f.app === app))
    if (lost.length) log(`no result from the fixer of ${lost.join(', ')}`)
    if (!done.length) return { group, fixes: done, review: null, lost }
    return agent(reviewPrompt(group, done), {
      label: `review:${group.join('+')}`, phase: 'Review', schema: REVIEW, effort: EFFORT.review,
    }).then(
      review => ({ group, fixes: done, review, lost }),
      e => ({ group, fixes: done, review: null, lost, error: String(e) }),
    )
  },
)

const needs = []
for (const g of groups.filter(Boolean)) {
  for (const f of g.fixes) for (const n of f.needs || []) needs.push(`${f.app}: ${n}`)
}
for (const n of (crates && crates.needs) || []) needs.push(`crates: ${n}`)
log(`apps done; ${needs.length} changes left for later steps`)

const shared = []
for (let i = 0; i < SHARED.length; i++) {
  const last = i === SHARED.length - 1
  shared.push(await agent(sharedPrompt(SHARED[i], i, last ? needs : []), {
    label: `shared:${i + 1}`, phase: 'Shared code', schema: FIX, effort: EFFORT.shared,
  }))
}

const later = shared.flatMap((s, i) => ((s && s.needs) || []).map(n => `shared step ${i + 1}: ${n}`))
const check = await agent(checkPrompt((SHARED.length ? [] : needs).concat(later)), {
  label: 'check', phase: 'Check', schema: CHECK, effort: EFFORT.check,
})

return { crates, groups, shared, check, needs }
