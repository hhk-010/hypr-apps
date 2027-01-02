// The vault: the reading list, search, folders, a note, and the library. Loaded
// before app.js, whose `make` and `$` it uses once something is drawn.

const hash = (part, asked) => `#vault/${part}?${new URLSearchParams(asked)}`;
const feed = (part, asked) => `/api/vault/${part}?${new URLSearchParams(asked)}`;
// A Base is a page of its own; a link to one may name its view.
const noteHash = (path, view) => (path.endsWith(".base") ? hash("base", view ? { path, view } : { path }) : hash("note", { path }));
const noteLink = (path, ...children) => link(noteHash(path), ...children);

function link(to, ...children) {
  const element = make("a", "", ...children);
  element.href = to;
  return element;
}

const everywhere = (query) => ({
  hint: "Search the notes",
  query,
  to: (words) => (words ? hash("find", { q: words }) : "#vault"),
});

const FILTERS = {
  kind: { "": "All", anime: "Anime", manga: "Manga", book: "Books", game: "Games", movie: "Movies", series: "Series" },
  status: { "": "Any status", current: "Current", planning: "Planning", completed: "Completed", paused: "Paused", dropped: "Dropped", repeating: "Repeating" },
  sort: { "": "By date", score: "By score", title: "By title", year: "By year" },
};

const VAULT = {
  title: "Vault",
  parts: {
    "": () => ({ address: "/api/vault/home", draw: drawHome, search: everywhere("") }),
    find: (asked) => ({ address: feed("find", { q: asked.get("q") ?? "" }), draw: drawFound, search: everywhere(asked.get("q") ?? "") }),
    folder: (asked) => {
      const path = asked.get("path") ?? "";
      return { address: feed("folder", { path }), draw: (data) => drawFolder(path, data), title: path.split("/").at(-1) };
    },
    note: (asked) => {
      const path = asked.get("path") ?? "";
      const name = path.split("/").at(-1).replace(/\.md$/, "");
      return { address: feed("note", { path }), draw: (data) => drawNote(path, data), title: name };
    },
    base: (asked) => {
      const path = asked.get("path") ?? "";
      const name = path.split("/").at(-1).replace(/\.base$/, "");
      return { address: feed("base", { path, view: asked.get("view") ?? "" }), draw: (data) => drawBase(path, data), title: name };
    },
    library: (asked) => {
      const all = Object.fromEntries(asked);
      const with_ = (change) => hash("library", Object.entries({ ...all, ...change }).filter(([, value]) => value));
      return {
        address: feed("library", all),
        draw: (data) => drawLibrary(all, with_, data),
        title: "Library",
        search: { hint: "Search the library", query: all.q ?? "", to: (q) => with_({ q }) },
      };
    },
  },
};

// Where a note or folder is, each part a way there.
function crumbs(folder) {
  const names = folder ? folder.split("/") : [];
  const links = names.map((name, at) => link(hash("folder", { path: names.slice(0, at + 1).join("/") }), name));
  return make("p", "crumbs", link("#vault", "Vault"), ...links);
}

function rows(entries) {
  return entries.length ? make("ul", "panel", ...entries.map(({ note, name, folder, line }) =>
    make("li", "whole", noteLink(note,
      make("strong", "", name),
      folder ? make("span", "muted", folder.replaceAll("/", " / ")) : null,
      line ? plain("span", line) : null)))) : "";
}

function folders(some) {
  return some.length ? make("ul", "tiles ways", ...some.map(({ path, name, notes }) =>
    make("li", "", link(hash("folder", { path }), icon("folder"), make("strong", "", name), make("span", "muted", `${notes} ${notes === 1 ? "note" : "notes"}`))))) : "";
}

// Arabic runs from the right.
function plain(tag, ...children) {
  const element = make(tag, "", ...children);
  element.dir = "auto";
  return element;
}

const listed = (heading, items) => (items.length
  ? [make("h2", "", heading), make("ul", "panel", ...items.map((item) => plain("li", ...item.map(build))))]
  : []);

function drawHome({ unread, todo, folders: some }) {
  return [
    ...listed("To read", unread),
    ...listed("To do", todo),
    make("h2", "", "Browse"),
    make("ul", "ways", make("li", "", link("#vault/library", icon("covers"), make("strong", "", "Library"), make("span", "muted", "Covers, by kind and status")))),
    folders(some),
  ];
}

function drawFound({ found, more }) {
  if (!found.length) return [make("h2", "", "No note has all of these words.")];
  return [rows(found), more ? make("p", "muted", "There are more. Another word narrows it down.") : ""];
}

const drawFolder = (path, { folders: some, notes }) => [crumbs(path.split("/").slice(0, -1).join("/")), folders(some), rows(notes)];

function drawBase(path, { folder, views: names, view, blocks }) {
  const choices = names.length > 1 ? views(names.map((name) => [noteHash(path, name), name, name === view])) : "";
  return [crumbs(folder), choices, make("article", "", ...blocks.map(build))];
}

// What is done while cooking is struck out with a tap, on this phone only.
function forCooking(article) {
  article.classList.add("recipe");
  article.addEventListener("click", ({ target }) => {
    if (!target.closest("a")) target.closest("li")?.classList.toggle("struck");
  });
}

const isRecipe = (data) => data?.facts?.some(([key, [value]]) => key === "type" && value === "recipe");

// A recipe is read with wet hands: the screen stays on while one is in view.
let awake = null;
async function keepAwake(data) {
  const wanted = Boolean(isRecipe(data)) && !document.hidden;
  if (wanted === Boolean(awake)) return;
  if (!wanted) {
    awake.then((lock) => lock?.release());
    awake = null;
    return;
  }
  const mine = navigator.wakeLock?.request("screen").catch(() => null) ?? null;
  awake = mine;
  const lock = await mine;
  // The phone takes it back when the page is out of view.
  lock?.addEventListener("release", () => awake === mine && (awake = null));
}

function drawNote(path, { name, folder, facts, cover, blocks }) {
  const drawn = [crumbs(folder)];
  if (cover) drawn.push(picture(path, "cover"));
  if (facts.length) {
    drawn.push(make("dl", "panel padded", ...facts.flatMap(([key, value]) =>
      [make("dt", "", key.replaceAll("_", " ")), plain("dd", ...value.map(build))])));
  }
  const pieces = blocks.map(build);
  // Most notes open with their name, which the page's heading says already.
  if (pieces[0]?.tagName === "H2" && pieces[0].textContent === name) pieces.shift();
  const article = make("article", "", ...pieces);
  if (isRecipe({ facts })) forCooking(article);
  drawn.push(article);
  return drawn;
}

function picture(path, className) {
  const image = make("img", className);
  image.src = feed("cover", { path });
  image.alt = "";
  image.loading = "lazy";
  image.addEventListener("error", () => image.remove());
  return image;
}

function drawLibrary(all, with_, { records }) {
  const { kind, ...others } = FILTERS;
  const kinds = views(Object.entries(kind).map(([value, name]) => [with_({ kind: value }), name, value === (all.kind ?? "")]));
  const choices = make("div", "choices", ...Object.entries(others).map(([key, names]) => {
    const select = menu(key, Object.entries(names), all[key] ?? "");
    select.addEventListener("change", () => swap(with_({ [key]: select.value })));
    return select;
  }));
  // A guest gets the covers, and no notes to open behind them.
  const card = guest ? (_, ...children) => make("div", "", ...children) : noteLink;
  const cards = records.map((record) => make("li", "", card(record.note,
    make("span", "art", make("span", "", record.title), record.cover ? picture(record.note, "") : null),
    make("strong", "", record.title),
    make("span", "muted", about(record)))));
  return [kinds, choices, make("p", "muted", `${records.length} ${records.length === 1 ? "record" : "records"}`), make("ul", "covers", ...cards)];
}

function about({ status, score, progress, total, year }) {
  const far = status === "current" && progress !== null ? `${progress}${total ? `/${total}` : ""}` : null;
  return [score === null ? null : `★ ${score}`, far, year].filter((fact) => fact !== null).join(" · ");
}

// A note's pieces (markdown.rs). A tag not named here is only its words.
const AS_THEY_ARE = new Set(["p", "h2", "h3", "h4", "h5", "h6", "ul", "li", "blockquote", "tr", "td", "th", "em", "strong", "s", "code", "mark", "br", "hr"]);
const FROM_ITS_SIDE = new Set(["p", "h2", "h3", "h4", "h5", "h6", "li", "td", "th", "blockquote"]);

function build(node) {
  if (typeof node === "string") return node;
  const { tag, children = [], kind } = node;
  const inside = () => children.map(build);
  if (AS_THEY_ARE.has(tag)) {
    const element = make(tag, "", ...inside());
    if (FROM_ITS_SIDE.has(tag)) element.dir = "auto";
    if (kind) element.className = kind;
    return element;
  }
  switch (tag) {
    case "a": {
      if (node.note) return link(noteHash(node.note, kind), ...inside());
      const element = link(node.href, ...inside());
      element.target = "_blank";
      element.rel = "noopener";
      return element;
    }
    case "missing": return make("span", "missing", ...inside());
    case "embed": return node.note ? noteLink(node.note, ...inside()) : make("span", "missing", ...inside(), " (on the PC)");
    case "ol": {
      const list = make("ol", "", ...inside());
      list.start = Number(kind);
      return list;
    }
    case "check": {
      const box = make("input");
      Object.assign(box, { type: "checkbox", checked: kind === "done", disabled: true });
      return box;
    }
    // Wide ones scroll on their own, not the page.
    case "table": {
      const wide = make("div", "wide", make("table", "", ...inside()));
      // Its first column stays; a line tells it from what slides under it.
      wide.addEventListener("scroll", () => wide.classList.toggle("slid", wide.scrollLeft > 0), { passive: true });
      return wide;
    }
    case "pre": return code(inside());
    case "c": return make("span", `code-${kind}`, ...inside());
    case "count": return make("p", "muted", ...inside());
    case "maths": return maths(children[0]);
    // At its own size, as a wide one shrunk to a phone cannot be read.
    case "diagram": return make("div", "wide diagram", drawing(children[0]));
    case "bars": return bars(children.map(({ children: [name], kind: value }) => ({ name, value: Number(value), says: Number(value).toLocaleString() })), kind);
    case "embedded": return make("div", "embedded", ...inside());
    case "here": {
      const button = make("button", "here", ...inside());
      button.type = "button";
      button.addEventListener("click", () => {
        const headings = [...document.querySelectorAll("article :is(h2, h3, h4, h5, h6)")];
        headings.find((heading) => heading.textContent.trim().toLowerCase() === kind.toLowerCase())?.scrollIntoView({ behavior: "smooth" });
      });
      return button;
    }
    case "cards": return make("ul", "covers", ...children.map(({ note, kind: cover, children: [name, about] }) =>
      make("li", "", noteLink(note,
        make("span", "art", make("span", "", name), cover ? picture(note, "") : null),
        make("strong", "", name),
        make("span", "muted", about)))));
    case "callout": return make("blockquote", `callout ${kind}`, ...inside());
    case "title": return make("p", "callout-title", ...inside());
    case "svg": return drawing(children[0]);
    default: return make("span", "", ...inside());
  }
}

// Code scrolls sideways or has its long lines wrapped, as this phone last chose.
const WRAP = "wrap";
const wraps = () => document.documentElement.classList.contains(WRAP);
document.documentElement.classList.toggle(WRAP, localStorage.getItem(WRAP) === "on");

// Each line of code in an element of its own, so that one which is wrapped can
// be told from two. A coloured piece may run over several lines.
function lines(pieces) {
  const all = [[]];
  for (const piece of pieces) {
    const coloured = typeof piece !== "string";
    (coloured ? piece.textContent : piece).split("\n").forEach((text, at) => {
      if (at) all.push([]);
      if (text) all.at(-1).push(coloured ? make("span", piece.className, text) : text);
    });
  }
  if (!all.at(-1).length) all.pop();
  return all.map((line) => {
    const row = make("span", "row", ...(line.length ? line : [make("br")]));
    const [indent] = row.textContent.match(/^[ \t]*/);
    row.style.setProperty("--indent", `${indent.replaceAll("\t", "    ").length + 2}ch`);
    return row;
  });
}

const wrapWords = () => (wraps() ? "Unwrap lines" : "Wrap lines");

function code(pieces) {
  const pre = make("pre", "", ...lines(pieces));
  const button = make("button", "wrapper", wrapWords());
  button.type = "button";
  button.hidden = true;
  button.addEventListener("click", () => {
    const top = button.getBoundingClientRect().top;
    const on = document.documentElement.classList.toggle(WRAP);
    localStorage.setItem(WRAP, on ? "on" : "off");
    for (const one of document.querySelectorAll(".wrapper")) one.textContent = wrapWords();
    // The blocks above have changed their height too: this one stays under the finger.
    scrollBy(0, button.getBoundingClientRect().top - top);
  });
  // Only what is too long for the screen has the button, however it is shown now.
  new ResizeObserver(() => {
    pre.classList.add("straight");
    button.hidden = pre.scrollWidth <= pre.clientWidth;
    pre.classList.remove("straight");
  }).observe(pre);
  return make("div", "code", button, pre);
}

// MathML made anew from the names it may have, so nothing else comes with it.
const MATHS = new Set("math mrow mi mn mo mtext mspace msup msub msubsup mfrac msqrt mroot munder mover munderover mtable mtr mtd mstyle mpadded mphantom menclose merror".split(" "));
const ITS = new Set("display displaystyle scriptlevel stretchy symmetric fence separator form lspace rspace width height depth voffset linethickness accent accentunder mathvariant minsize maxsize movablelimits largeop columnspan rowspan dir".split(" "));

function maths(source) {
  const copy = (from) => {
    if (from.nodeType === Node.TEXT_NODE) return from.data;
    if (!MATHS.has(from.localName)) return from.textContent;
    const to = document.createElementNS("http://www.w3.org/1998/Math/MathML", from.localName);
    for (const { name, value } of from.attributes) if (ITS.has(name)) to.setAttribute(name, value);
    to.append(...[...from.childNodes].map(copy));
    return to;
  };
  const found = new DOMParser().parseFromString(source, "text/html").querySelector("math");
  if (!found) return source;
  return found.getAttribute("display") === "block" ? make("div", "wide maths", copy(found)) : copy(found);
}

// As a picture, a drawing runs no script and asks for nothing. It then stands
// alone, so it needs its namespace and the text colour it would have inherited.
function drawing(source) {
  const svg = new DOMParser().parseFromString(source, "text/html").querySelector("svg");
  if (!svg) return "";
  if (!svg.style.color) svg.style.color = getComputedStyle(document.body).color;
  const file = new Blob([new XMLSerializer().serializeToString(svg)], { type: "image/svg+xml" });
  const image = make("img", "drawing");
  image.alt = svg.getAttribute("aria-label") ?? "";
  // Its height is known before it loads, so going back finds the same place.
  const [, , width, height] = (svg.getAttribute("viewBox") ?? "").split(/[\s,]+/).map(Number);
  if (width && height) Object.assign(image, { width, height });
  image.src = URL.createObjectURL(file);
  image.addEventListener("load", () => URL.revokeObjectURL(image.src));
  return image;
}
