// Asks this page's own server for what the page in view shows, and draws what
// it says. Everything drawn goes in as text, never as HTML: prompts, download
// names and much of what notes quote are other people's words.
//
// The address after the # says what is in view, so the phone's back button
// works: #servers, or #vault/note?path=… for a page with parts (vault.js).

// Someone the PC is shared with gets two of the pages; the PC refuses them the rest.
const guest = "guest" in document.documentElement.dataset;

const ALL = {
  today: TODAY,
  vault: VAULT,
  servers: { title: "Servers", address: "/api/servers", every: 6000, draw: drawServers },
  projects: { title: "Projects", address: "/api/projects", every: 3000, draw: drawProjects },
  pc: { title: "PC", address: "/api/pc", every: 3000, draw: drawPc },
};
const { library } = VAULT.parts;
const PAGES = guest ? { servers: ALL.servers, vault: { parts: { "": library, library } } } : ALL;
const HOME = Object.keys(PAGES)[0];
const SHOWN = 4; // downloads listed before "Show all"
const LONGEST = 15000; // the slowest honest answer: every server timing out

const $ = (id) => document.getElementById(id);
const last = {}; // address -> { data, at }
const places = {}; // address -> how far down it was left
const opened = new Set(); // servers whose every download is listed
let problem = null;
let refused = null; // why the last thing tapped was not done
let holding = false; // a finger is on a slider, which drawing anew would take away
let timer;
let round = 0;

// What is in view: its page, the part of it, and what that part is asked for.
function view() {
  const [path, query] = location.hash.slice(1).split("?");
  const [name, part = ""] = path.split("/");
  const page = PAGES[name] ?? PAGES[HOME];
  const asked = new URLSearchParams(query);
  const parts = page.parts && (page.parts[part] ?? page.parts[""]);
  return { page, name: page === PAGES[HOME] ? HOME : name, part, asked, ...page, ...parts?.(asked) };
}

function make(tag, className, ...children) {
  const element = document.createElement(tag);
  if (className) element.className = className;
  element.append(...children.filter((child) => child !== null && child !== undefined));
  return element;
}

// A menu in the page's own look: an open <select> is drawn by the phone. It has
// a value and tells of a new one as a select does. `options` are [value, name].
function menu(label, options, chosen = options[0]?.[0]) {
  const says = make("span");
  const button = make("button", "", says);
  button.type = "button";
  button.setAttribute("aria-haspopup", "listbox");
  button.setAttribute("aria-expanded", "false");
  const list = make("div", "menu-list", ...options.map(([value, name]) => {
    const option = make("div", "", name);
    option.setAttribute("role", "option");
    option.tabIndex = -1;
    option.addEventListener("click", () => choose(value));
    return option;
  }));
  list.setAttribute("role", "listbox");
  list.setAttribute("aria-label", label);
  list.popover = "auto";
  button.popoverTargetElement = list;
  const whole = make("div", "menu", button, list);
  const rows = [...list.children];
  let value = chosen;
  let held = false;

  function show() {
    const at = Math.max(0, options.findIndex(([one]) => one === value));
    says.textContent = options[at]?.[1] ?? "";
    button.setAttribute("aria-label", `${label}: ${says.textContent}`);
    rows.forEach((row, index) => row.setAttribute("aria-selected", index === at));
    return rows[at];
  }

  function choose(to) {
    const changed = to !== value;
    value = to;
    show();
    list.hidePopover();
    button.focus({ preventScroll: true });
    if (!changed) return;
    for (const name of ["input", "change"]) whole.dispatchEvent(new Event(name, { bubbles: true }));
  }

  // Under the button, or over it where there is more room, and clear of the tabs.
  function place() {
    const { top, bottom, left, right, width } = button.getBoundingClientRect();
    const gap = 6;
    const below = document.querySelector("nav").getBoundingClientRect().top - bottom - 2 * gap;
    const above = top - 2 * gap;
    const up = below < rows.length * button.offsetHeight + gap && above > below;
    const end = left + right > innerWidth;
    Object.assign(list.style, {
      top: up ? "auto" : `${bottom + gap}px`,
      bottom: up ? `${innerHeight - top + gap}px` : "auto",
      left: end ? "auto" : `${left}px`,
      right: end ? `${document.documentElement.clientWidth - right}px` : "auto",
      minWidth: `${width}px`,
      maxHeight: `${Math.max(up ? above : below, 2 * button.offsetHeight)}px`,
    });
  }

  list.addEventListener("beforetoggle", ({ newState }) => {
    const open = newState === "open";
    button.setAttribute("aria-expanded", open);
    // Drawing the page anew would take the open list away.
    if (open) {
      held = holding;
      holding = true;
      place();
    } else {
      holding = held;
    }
    for (const event of ["scroll", "resize"]) {
      if (open) addEventListener(event, place, { passive: true });
      else removeEventListener(event, place);
    }
  });
  list.addEventListener("toggle", ({ newState }) => {
    if (newState === "open") show()?.focus();
  });
  button.addEventListener("keydown", (event) => {
    if (!["ArrowDown", "ArrowUp"].includes(event.key)) return;
    event.preventDefault();
    list.showPopover();
  });
  list.addEventListener("keydown", (event) => {
    const at = rows.indexOf(document.activeElement);
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: rows.length - 1 }[event.key];
    if (to !== undefined) rows[Math.min(Math.max(to, 0), rows.length - 1)].focus();
    else if (event.key === "Enter" || event.key === " ") rows[at]?.click();
    else if (event.key === "Tab") return list.hidePopover();
    else if (event.key.length === 1) {
      const next = [...rows.slice(at + 1), ...rows.slice(0, at + 1)];
      next.find((row) => row.textContent.toLowerCase().startsWith(event.key.toLowerCase()))?.focus();
    } else return;
    event.preventDefault();
  });
  Object.defineProperty(whole, "value", { get: () => value });
  show();
  return whole;
}

// Drawn once in index.html, in the colour of the words beside it.
function icon(name) {
  const [svg, use] = ["svg", "use"].map((tag) => document.createElementNS("http://www.w3.org/2000/svg", tag));
  svg.setAttribute("class", "icon");
  svg.setAttribute("aria-hidden", "true");
  use.setAttribute("href", `#icon-${name}`);
  svg.append(use);
  return svg;
}

// A few choices all in sight, one of them taken. It has a value and tells of a
// new one as `menu` does, which is for the longer lists.
function pick(label, options, chosen = options[0]?.[0], className = "segments") {
  const name = crypto.randomUUID();
  const whole = make("div", className, ...options.map(([value, says]) => {
    const input = make("input");
    Object.assign(input, { type: "radio", name, value, checked: value === chosen });
    return make("label", "", input, make("span", "", says));
  }));
  whole.setAttribute("role", "radiogroup");
  whole.setAttribute("aria-label", label);
  Object.defineProperty(whole, "value", { get: () => whole.querySelector(":checked")?.value });
  return whole;
}

// Ways to the same page seen otherwise, in a row that scrolls on its own. Each
// takes the place of the last, so back leaves the page at once.
function views(choices) {
  return make("p", "views", ...choices.map(([to, name, current]) => {
    const choice = link(to, name);
    if (current) choice.setAttribute("aria-current", "true");
    choice.addEventListener("click", (event) => {
      event.preventDefault();
      swap(to);
    });
    return choice;
  }));
}

function bar(fraction) {
  const fill = make("i");
  fill.style.width = `${Math.round(fraction * 100)}%`;
  return make("div", "bar", fill);
}

function ago(milliseconds) {
  const minutes = Math.floor(milliseconds / 60000);
  if (minutes < 1) return "now";
  if (minutes < 60) return `${minutes} min`;
  if (minutes < 24 * 60) return `${Math.floor(minutes / 60)} h`;
  return `${Math.floor(minutes / (24 * 60))} d`;
}

// Arabic prompts run from the right.
function prompt(text) {
  const element = make("p", "prompt", text);
  element.dir = "auto";
  return element;
}

// What needs a look comes first, and what only runs takes little room.
const GROUPS = [["Needs a look", ["wrong"]], ["In use", ["busy"]], ["Running", ["on", "asking"]], ["Off", ["off"]]];

function drawServers({ servers }) {
  const here = servers.filter((server) => server.state !== "unwanted");
  if (!here.length) return [make("p", "muted", "This PC runs none of the servers.")];
  return GROUPS.flatMap(([heading, states]) => {
    const some = here.filter(({ state }) => states.includes(state));
    return some.length ? [make("h2", "", heading), make("ul", "panel", ...some.map(drawServer))] : [];
  });
}

function drawServer(server) {
  const all = opened.has(server.title);
  const items = byInterest(server.items).slice(0, all ? undefined : SHOWN);
  const row = make("li", server.state,
    make("div", "line",
      make("span", "dot"),
      make("strong", "", server.title),
      make("span", "", server.status),
      server.facts.length ? make("p", "muted", server.facts.join(" · ")) : null),
    items.length ? make("ul", "items", ...items.map(drawItem)) : null);
  if (server.items.length > SHOWN) {
    const button = make("button", "more", all ? "Show fewer" : `Show all ${server.items.length}`);
    button.type = "button";
    button.setAttribute("aria-expanded", all);
    button.addEventListener("click", () => {
      if (all) opened.delete(server.title); else opened.add(server.title);
      draw();
    });
    row.append(button);
  }
  return row;
}

// What needs a look, then what is moving, nearest its end first: the servers
// list them oldest first, which can leave the moving ones under a long queue.
function byInterest(items) {
  const rank = (item) => ["wrong", "busy"].indexOf(item.state) >>> 0; // the rest last
  return items.toSorted((a, b) => rank(a) - rank(b) || (b.progress ?? 0) - (a.progress ?? 0));
}

function drawItem(item) {
  return make("li", item.state,
    make("div", "line",
      make("span", "", item.title),
      make("span", "", item.status),
      item.facts.length ? make("p", "muted", item.facts.join(" · ")) : null),
    item.progress === null ? null : bar(item.progress));
}

const STATES = { waiting: "Waiting", working: "Working", done: "Done", idle: "Idle" };

function drawLimits(limits) {
  if (!limits.length) return null;
  return make("section", "limits tiles", ...limits.map((limit) =>
    make("div", `limit ${limit.level}`,
      make("p", "", make("span", "", limit.name === "5h" ? "5 hours" : limit.name), make("strong", "", `${limit.percent}%`)),
      bar(limit.percent / 100),
      make("p", "muted", `Resets ${limit.resets}`))));
}

// Claude Code's sessions. The dots are theirs alone, so one tells at a glance.
function drawSessions(now, sessions, className) {
  if (!sessions.length) return null;
  return make("ul", className, ...sessions.map(({ name, state, at, prompt: asked }) =>
    make("li", state, make("div", "line",
      make("span", "dot"),
      make("strong", "", name),
      make("span", "", [STATES[state], at ? ago(now - at) : ""].filter(Boolean).join(" ")),
      asked && prompt(asked)))));
}

function drawProject(now, { name, branch, changed, unpushed, behind, at, subject, problem: broken, sessions }) {
  const work = [changed && `${changed} changed`, unpushed && `${unpushed} unpushed`].filter(Boolean).join(" · ");
  return make("li", broken ? "project wrong" : work ? "project unsaved" : "project", make("div", "line",
    make("strong", "", name),
    make("span", "", broken ? "Cannot be read" : work || (at ? ago(now - at) : "")),
    make("p", "muted", broken ?? [branch, behind && `${behind} behind`, work && at && `last commit ${ago(now - at)}`].filter(Boolean).join(" · ")),
    subject ? prompt(subject) : null),
  drawSessions(now, sessions, "sessions"));
}

function drawProjects({ now, limits, projects, elsewhere }) {
  const loose = elsewhere.length ? [make("h2", "", "Sessions in no project"), drawSessions(now, elsewhere, "panel")] : [];
  // What nothing happens in is one short list under the others.
  const open = projects.filter((one) => one.sessions.length || one.changed || one.unpushed || one.problem);
  const rest = projects.filter((one) => !open.includes(one));
  const list = (heading, some) => (some.length ? [make("h2", "", heading), make("ul", "panel", ...some.map((one) => drawProject(now, one)))] : []);
  const all = projects.length
    ? [...list("In progress", open), ...list("Committed and pushed", rest)]
    : [make("p", "muted", "No repositories were found.")];
  // One that waits for an answer is not left under every project.
  const asks = elsewhere.some(({ state }) => state === "waiting");
  return [drawLimits(limits), ...(asks ? [...loose, ...all] : [...all, ...loose])].filter(Boolean);
}

// Sessions that wait for an answer, in a project or not.
const waiting = ({ projects, elsewhere }) =>
  [...projects.flatMap(({ sessions }) => sessions), ...elsewhere].filter(({ state }) => state === "waiting").length;

function badge(id, count) {
  if (!$(id)) return; // on a tab that guests do not have
  $(id).hidden = !count;
  $(id).textContent = count || "";
}

function draw() {
  if (holding) return;
  const { name, part, address, draw: drawn, title, search } = view();
  const seen = last[address];
  $("title").textContent = typeof title === "function" ? title(seen?.data) : title;
  $("back").hidden = !part || guest; // a guest's pages have no others behind them
  $("back").href = `#${name}`;
  showSearch(search);
  for (const link of document.querySelectorAll("nav a")) {
    if (link.hash === `#${name}`) link.setAttribute("aria-current", "page");
    else link.removeAttribute("aria-current");
  }
  keepAwake(seen?.data);
  $("view").replaceChildren(...(seen ? drawn(seen.data) : problem ? [] : [make("p", "muted", "Asking your PC…")]));
  // The one in view is not left past the edge of its row.
  const current = document.querySelector(".views [aria-current]");
  if (current) current.parentElement.scrollLeft = current.offsetLeft - current.parentElement.clientWidth / 3;
  $("fresh").textContent = seen && problem ? `As of ${seen.at.toLocaleTimeString([], { timeStyle: "short" })}` : "";
  const says = refused ?? problem ?? seen?.data.problem;
  $("trouble").hidden = !says;
  $("trouble").textContent = says ?? "";
  const work = last[ALL.projects.address]?.data;
  badge("waiting", work && waiting(work));
  badge("wrong", last[ALL.servers.address]?.data.servers.filter((server) => server.state === "wrong").length);
}

// One round at a time: a newer one (another tab, back in view) replaces the old.
async function ask() {
  clearTimeout(timer);
  const mine = ++round;
  const { address, every } = view();
  let failed = null;
  try {
    const answer = await fetch(address, { signal: AbortSignal.timeout(LONGEST) });
    if (answer.ok) last[address] = { data: await answer.json(), at: new Date() };
    else failed = [403, 404].includes(answer.status) ? await answer.text() : `rRemote answered with an error (${answer.status}).`;
    // Tailscale answers for a PC that is on while rRemote is not running.
    if (answer.status === 502) failed = "Your PC is on, but rRemote is not running there.";
  } catch {
    failed = "Your PC does not answer. Is it awake, and is Tailscale on here?";
  }
  if (mine !== round) return;
  problem = failed;
  const first = !shown.has(address);
  draw();
  // What was read before is drawn at once and scrolled then; this is the first time.
  if (first && last[address]) scrollTo(0, places[address] ?? 0);
  shown = new Set([address]);
  // A note does not change under the reader as sessions do.
  if (!document.hidden && every) timer = setTimeout(ask, every);
}

let shown = new Set();

function turn() {
  problem = refused = null;
  holding = false;
  draw();
  const { address } = view();
  shown = new Set(last[address] ? [address] : []);
  scrollTo(0, places[address] ?? 0);
  ask();
}

// Back leads to where one was; a tap starts at the top.
let left = view().address;
history.scrollRestoration = "manual";
addEventListener("scroll", () => (places[left] = scrollY), { passive: true });
addEventListener("click", ({ target }) => {
  const hash = target.closest?.("a")?.hash;
  if (hash && hash !== location.hash) tapped = true;
});
let tapped = false;
// Marks what was come to from another page of rRemote, which the back button
// returns to. Installed on a phone, the page has no other button for it.
const INSIDE = { inside: true };
$("back").addEventListener("click", (event) => {
  if (!history.state?.inside) return; // opened right here: its link goes up
  event.preventDefault();
  event.stopPropagation();
  history.back();
});

// Another address in place of this one.
function swap(to) {
  history.replaceState(history.state, "", to);
  left = view().address;
  delete places[left];
  turn();
}
addEventListener("hashchange", () => {
  left = view().address;
  if (tapped) {
    delete places[left];
    history.replaceState(INSIDE, "");
  }
  tapped = false;
  turn();
});

// The search box stays while what it finds is drawn anew, so typing goes on.
const box = $("query");
let typing;

function showSearch(search) {
  $("search").hidden = !search;
  if (!search) return;
  box.placeholder = search.hint;
  if (document.activeElement !== box) box.value = search.query;
}

function find() {
  clearTimeout(typing);
  const to = view().search?.to(box.value.trim());
  if (!to || to === location.hash) return;
  // One step back leaves the search, not one for each letter.
  if (!view().search.query) history.pushState(INSIDE, "", to);
  swap(to);
}

box.addEventListener("input", () => {
  clearTimeout(typing);
  typing = setTimeout(find, 250);
});
addEventListener("popstate", () => clearTimeout(typing));
$("search").addEventListener("submit", (event) => {
  event.preventDefault();
  find();
  box.blur(); // puts the keyboard away
});
// Nothing is asked while the page is out of view, to spare the battery.
document.addEventListener("visibilitychange", () => (document.hidden ? clearTimeout(timer) : ask()));

// The bell: whether this phone gets notifications. The browser keeps the
// subscription; the PC keeps a copy, to know where to send.

const bytes = (text) => Uint8Array.from(atob(text.replaceAll("-", "+").replaceAll("_", "/")), (c) => c.charCodeAt(0));

async function tell(address, what) {
  const answer = await fetch(address, {
    method: "POST",
    body: JSON.stringify(what),
    signal: AbortSignal.timeout(LONGEST),
  });
  if (!answer.ok) throw new Error(await answer.text());
}

async function turnOn(worker) {
  if ((await Notification.requestPermission()) !== "granted") {
    throw new Error("Notifications are blocked for this page. Allow them in the browser's settings for it.");
  }
  const { key } = await (await fetch("/api/push", { signal: AbortSignal.timeout(LONGEST) })).json();
  const options = { userVisibleOnly: true, applicationServerKey: bytes(key) };
  const subscription = await worker.pushManager.subscribe(options);
  try {
    await tell("/api/push", subscription);
  } catch (error) {
    await subscription.unsubscribe();
    throw error;
  }
}

async function turnOff(subscription) {
  // Here first: with the PC asleep it must still go quiet. The PC forgets the
  // phone at the next message, which its push service then refuses.
  await subscription.unsubscribe();
  await tell("/api/push/off", subscription).catch(() => {});
}

async function setUpBell() {
  if (!("serviceWorker" in navigator)) return;
  await navigator.serviceWorker.register("/worker.js");
  if (guest) return;
  const worker = await navigator.serviceWorker.ready;
  if (!worker.pushManager || !("Notification" in window)) return;
  const bell = $("bell");
  const show = async () => bell.setAttribute("aria-pressed", Boolean(await worker.pushManager.getSubscription()));
  bell.addEventListener("click", async () => {
    bell.disabled = true;
    refused = null;
    try {
      const subscription = await worker.pushManager.getSubscription();
      await (subscription ? turnOff(subscription) : turnOn(worker));
    } catch (error) {
      refused = `Notifications could not be changed: ${error.message}`;
    }
    await show();
    bell.disabled = false;
    draw();
  });
  await show();
  bell.hidden = false;
  await renew(worker);
  await show();
}

// The PC may have lost its list, and with it the key this phone subscribed
// with; then the old subscription is worth nothing and a new one takes its place.
async function renew(worker) {
  const subscription = await worker.pushManager.getSubscription();
  if (!subscription) return;
  try {
    const { key } = await (await fetch("/api/push", { signal: AbortSignal.timeout(LONGEST) })).json();
    const mine = new Uint8Array(subscription.options.applicationServerKey);
    if (bytes(key).every((byte, at) => byte === mine[at])) return await tell("/api/push", subscription);
    await subscription.unsubscribe();
    await turnOn(worker);
  } catch {
    // The PC does not answer, which the page says already: the next opening tries again.
  }
}

navigator.serviceWorker?.addEventListener("message", ({ data }) => (location.hash = data.page));

if (guest) {
  for (const link of document.querySelectorAll("nav a")) {
    if (!(link.hash.slice(1) in PAGES)) link.remove();
    else if (link.hash === "#vault") link.querySelector("span").textContent = "Library";
  }
}

draw();
ask();
setUpBell();
