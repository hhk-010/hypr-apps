// The vault: the reading list, search, folders, a note, and the library. Loaded
// before app.js, whose `make` and `$` it uses once something is drawn.

const hash = (part, asked) => `#vault/${part}?${new URLSearchParams(asked)}`;
const feed = (part, asked) => `/api/vault/${part}?${new URLSearchParams(asked)}`;
const noteLink = (path, ...children) => link(hash("note", { path }), ...children);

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
  return make("ul", "rows", ...entries.map(({ note, name, folder, line }) =>
    make("li", "whole", noteLink(note,
      make("strong", "", name),
      folder ? make("span", "muted", folder.replaceAll("/", " / ")) : null,
      line ? plain("span", line) : null))));
}

function folders(some) {
  return make("ul", "rows", ...some.map(({ path, name, notes }) =>
    make("li", "whole", link(hash("folder", { path }), make("strong", "", name), make("span", "muted", `${notes} ${notes === 1 ? "note" : "notes"}`)))));
}

// Arabic runs from the right.
function plain(tag, ...children) {
  const element = make(tag, "", ...children);
  element.dir = "auto";
  return element;
}

const listed = (heading, items) => (items.length
  ? [make("h2", "", heading), make("ul", "rows", ...items.map((item) => plain("li", ...item.map(build))))]
  : []);

function drawHome({ unread, todo, folders: some }) {
  return [
    ...listed("To read", unread),
    ...listed("To do", todo),
    make("h2", "", "Browse"),
    make("ul", "rows", make("li", "whole", link("#vault/library", make("strong", "", "Library"), make("span", "muted", "Covers, by kind and status")))),
    folders(some),
  ];
}

function drawFound({ found, more }) {
  if (!found.length) return [make("h2", "", "No note has all of these words.")];
  return [rows(found), more ? make("p", "muted", "There are more. Another word narrows it down.") : ""];
}

const drawFolder = (path, { folders: some, notes }) => [crumbs(path.split("/").slice(0, -1).join("/")), folders(some), rows(notes)];

function drawNote(path, { name, folder, facts, cover, blocks }) {
  const drawn = [crumbs(folder)];
  if (cover) drawn.push(picture(path, "cover"));
  if (facts.length) {
    drawn.push(make("dl", "", ...facts.flatMap(([key, value]) =>
      [make("dt", "", key.replaceAll("_", " ")), plain("dd", ...value.map(build))])));
  }
  const pieces = blocks.map(build);
  // Most notes open with their name, which the page's heading says already.
  if (pieces[0]?.tagName === "H2" && pieces[0].textContent === name) pieces.shift();
  drawn.push(make("article", "", ...pieces));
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
  const choices = make("div", "choices", ...Object.entries(FILTERS).map(([key, names]) => {
    const select = make("select", "", ...Object.entries(names).map(([value, name]) => new Option(name, value, false, value === (all[key] ?? ""))));
    select.setAttribute("aria-label", key);
    // In place of the last choice, so back leaves the library at once.
    select.addEventListener("change", () => location.replace(with_({ [key]: select.value })));
    return select;
  }));
  // A guest gets the covers, and no notes to open behind them.
  const card = guest ? (_, ...children) => make("div", "", ...children) : noteLink;
  const cards = records.map((record) => make("li", "", card(record.note,
    make("span", "art", make("span", "", record.title), record.cover ? picture(record.note, "") : null),
    make("strong", "", record.title),
    make("span", "muted", about(record)))));
  return [guest ? "" : crumbs(""), choices, make("p", "muted", `${records.length} ${records.length === 1 ? "record" : "records"}`), make("ul", "covers", ...cards)];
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
      if (node.note) return noteLink(node.note, ...inside());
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
    case "table": return make("div", "wide", make("table", "", ...inside()));
    case "pre": return make("pre", "", ...inside());
    case "math": return make("pre", "", ...inside());
    case "callout": return make("blockquote", `callout ${kind}`, ...inside());
    case "title": return make("p", "callout-title", ...inside());
    case "svg": return drawing(children[0]);
    default: return make("span", "", ...inside());
  }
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
