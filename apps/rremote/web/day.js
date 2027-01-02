// The day: habits to tick, money to log, and the ways to the dashboards and
// the recipes. Loaded before app.js, whose helpers it uses once something is
// drawn. What is written goes to the vault's own scripts (keeper.rs), which
// also work out every sum and streak shown here.

const TODAY = {
  title: "Today",
  parts: {
    "": () => ({ address: "/api/vault/today", draw: drawDay }),
    money: (asked) => {
      const month = asked.get("month");
      return { address: month ? `/api/vault/money?${new URLSearchParams({ month })}` : "/api/vault/money", draw: drawMoney, title: "Money" };
    },
    habits: () => ({ address: "/api/vault/habits", draw: drawHabits, title: "Habits" }),
  },
};

const CURRENCIES = { IQD: "IQD", USD: "USD" };
const two = (number) => String(number).padStart(2, "0");
// By this phone's clock: near midnight, UTC has another day.
const isoDay = (date) => `${date.getFullYear()}-${two(date.getMonth() + 1)}-${two(date.getDate())}`;
const ofDay = (day) => new Date(`${day}T12:00`);
const spoken = (day, options = { weekday: "short", day: "numeric", month: "short" }) => ofDay(day).toLocaleDateString([], options);
const counted = (number, word) => `${number} ${word}${number === 1 ? "" : "s"}`;
const capital = (word) => word[0].toUpperCase() + word.slice(1);

// One thing to change, sent once: the number tells a second try of the same from a new one.
const change = (id, what) => tell("/api/vault/change", { id, ...what });

// A button that makes a change, and then the page as it is after it.
function changer(className, says, what) {
  const button = make("button", className, says);
  button.type = "button";
  const id = crypto.randomUUID();
  button.addEventListener("click", async () => {
    button.disabled = true;
    refused = null;
    try {
      await change(id, what);
    } catch (error) {
      refused = `That was not saved: ${error.message}`;
    }
    ask();
  });
  return button;
}

// The same for what is not easily put back: the first tap only asks.
function carefully(className, says, sure, what) {
  const button = make("button", className, says);
  button.type = "button";
  button.addEventListener("click", () => {
    const really = changer(`${className} sure`, sure, what);
    button.replaceWith(really);
    really.focus();
    setTimeout(() => really.disabled || really.replaceWith(button), 4000);
  });
  return button;
}

// Fields by name, and what they make. While something is typed in one, the
// page is not drawn anew, which would empty it.
function form(says, fields, what) {
  const warning = make("p", "warning-line");
  warning.setAttribute("role", "alert");
  const button = make("button", "main", says);
  const all = make("form", "entry", ...Object.values(fields).map(({ whole }) => whole), button, warning);
  const values = () => Object.fromEntries(Object.entries(fields).map(([name, { value }]) => [name, value()]));
  let id = crypto.randomUUID();
  all.addEventListener("input", () => {
    holding = true;
    id = crypto.randomUUID();
  });
  all.addEventListener("submit", async (event) => {
    event.preventDefault();
    button.disabled = true;
    warning.textContent = "";
    try {
      await change(id, what(values()));
    } catch (error) {
      const lost = ["TimeoutError", "TypeError"].includes(error.name);
      // Tapped again unchanged it has the same number, so it is not counted twice.
      warning.textContent = lost ? "Your PC did not answer. Try again: it is saved only once." : error.message;
      button.disabled = false;
      return;
    }
    if (!all.isConnected) return;
    document.activeElement?.blur();
    holding = false;
    ask();
  });
  return all;
}

function field(name, control, className = "") {
  const whole = make("label", className, make("span", "", name), control);
  return { whole, value: () => control.value };
}

function text(name, options = {}, className) {
  const input = make("input");
  Object.assign(input, { type: "text", autocomplete: "off", maxLength: 200, ...options });
  input.dir = "auto";
  return field(name, input, className);
}

// Dinars under these are in thousands, as keeper.rs reads them: 50 spent is
// 50,000, and 20,000 saved is 20 million.
const SHORT = { expense: 1000, savings: 100000 };

// What an amount will be saved as, in words; nothing while it is not one.
function meant(typed, currency, under) {
  if (!/^\s*([0-9]{1,3}([,\s][0-9]{3})+|[0-9]+)(\.[0-9]+)?\s*$/.test(typed)) return "";
  const number = Number(typed.replace(/[,\s]/g, ""));
  const whole = currency === "IQD" && number < under ? number * 1000 : number;
  return `= ${whole.toLocaleString("en", { maximumFractionDigits: 3 })} ${currency}`;
}

const amount = () => text("Amount", { inputMode: "decimal", required: true, pattern: "\\s*([0-9]{1,3}([,\\s][0-9]{3})+|[0-9]+)(\\.[0-9]+)?\\s*", title: "A number, such as 12,000 or 12.5" });

// Shows under the amount what will be saved, as it is typed.
function spelled(entry, { amount, currency }, under) {
  const says = make("span", "meant");
  says.setAttribute("aria-live", "polite");
  amount.whole.append(says);
  entry.addEventListener("input", () => (says.textContent = meant(amount.value(), currency.value(), under)));
  return entry;
}

function dayField() {
  const input = make("input");
  const today = isoDay(new Date());
  Object.assign(input, { type: "date", value: today, max: today, required: true });
  return field("Day", input);
}

// No label around it: a tap on a choice would count as one on the button too.
function choice(name, options, className = "") {
  const control = menu(name, Object.entries(options));
  return { whole: make("div", `field ${className}`, make("span", "", name), control), value: () => control.value };
}

// The same with every choice in sight, which takes one tap.
function oneOf(name, options, className = "", look) {
  const control = pick(name, Object.entries(options), undefined, look);
  return { whole: make("div", `field ${className}`, make("span", "", name), control), value: () => control.value };
}

const named = (names) => Object.fromEntries(names.map((name) => [name, capital(name)]));

function expenseForm(categories) {
  const fields = {
    amount: amount(),
    currency: oneOf("Currency", CURRENCIES),
    category: oneOf("Category", named(categories), "across", "chips"),
    day: dayField(),
    note: text("Note"),
  };
  return spelled(form("Add expense", fields, (values) => ({ change: "expense", ...values })), fields, SHORT.expense);
}

function savingsForm(who) {
  const fields = {
    amount: amount(),
    currency: oneOf("Currency", CURRENCIES),
    kind: oneOf("This is", { added: "Added", taken: "Taken out", counted: "Whole balance" }, "across"),
    who: oneOf("Whose", Object.fromEntries(who.map((name) => [name, name])), "across"),
    day: dayField(),
    note: text("Note"),
  };
  return spelled(form("Save", fields, (values) => ({ change: "savings", ...values })), fields, SHORT.savings);
}

// One closed until it is wanted, which a new drawing leaves as it was.
const unfolded = new Set();
function fold(says, ...inside) {
  const whole = make("details", "", make("summary", "", says), ...inside);
  whole.open = unfolded.has(says);
  whole.addEventListener("toggle", () => (whole.open ? unfolded.add(says) : unfolded.delete(says)));
  return whole;
}

const way = (to, name, says) => make("li", "whole", link(to, make("strong", "", name), says ? make("span", "muted", says) : null));
const sums = ({ total }) => Object.entries(total).filter(([currency, sum]) => sum !== "0" || currency === "IQD").map(([currency, sum]) => `${sum} ${currency}`);

// Each one's savings in a column of their own, with what they are made of.
// Without a rate someone has a sum for each currency.
function apart(balances) {
  const whose = [...new Set(balances.map(({ who }) => who))];
  return whose.length ? make("div", "apart tiles", ...whose.map((name) => make("div", "",
    make("p", "muted", name),
    ...balances.filter(({ who }) => who === name).flatMap(({ shown, currency, was }) => [
      make("strong", "", `${shown} ${currency}`),
      was ? make("p", "muted", ...was.split(" + ").map((part) => make("span", "", part))) : null,
    ])))) : null;
}

function drawDay({ habits, money, dashboards, recipes }) {
  const drawn = [];
  const active = habits?.habits.filter((habit) => habit.status === "active") ?? [];
  if (habits) {
    drawn.push(make("h2", "", "Habits"));
    drawn.push(active.length
      ? make("ul", "panel", ...active.map((habit) => drawTick(habit)), way("#today/habits", "All habits"))
      : make("ul", "panel", way("#today/habits", "Add a habit")));
  }
  if (money) {
    drawn.push(
      make("h2", "", "Money"),
      make("section", "panel padded",
        make("p", "sum", ...sums(money).map((sum) => make("strong", "", sum)), make("span", "muted", "spent this month")),
        expenseForm(money.categories)),
      ...(money.balances.length ? [make("h2", "", "Savings"), apart(money.balances)] : []),
      make("ul", "panel", way("#today/money", "Spending and savings")));
  }
  const ways = dashboards.map(({ note, name }) => make("li", "whole", noteLink(note, make("strong", "", name), make("span", "muted", "Dashboard"))));
  if (recipes) ways.push(make("li", "whole", noteLink(recipes, make("strong", "", "Recipes"))));
  if (ways.length) drawn.push(make("h2", "", "Open"), make("ul", "panel", ...ways));
  return drawn;
}

// How it goes, in words: streaks are days, or weeks for one with so many a week.
function going({ kind, unit, streak, best, times, week, month, of, total }) {
  if (kind === "quit") return [`${counted(streak, "day")} without`, `best ${best}`, total ? counted(total, "slip") : null];
  const now = streak ? `${counted(streak, unit)} in a row` : null;
  return [times ? `${week} of ${times} this week` : null, now, best > streak ? `best ${best}` : null, of >= 7 ? `${month} of the last ${of} days` : null];
}

const says = (habit) => going(habit).filter(Boolean).join(" · ");

function drawTick(habit) {
  const today = isoDay(new Date());
  const on = habit.days.includes(today);
  const quit = habit.kind === "quit";
  const what = { change: "mark", name: habit.name, day: today, on: !on };
  const button = quit
    ? on ? changer("plain", "Undo slip", what) : carefully("plain", "I slipped", "Log a slip?", what)
    : changer("tick", "", what);
  if (!quit) {
    button.setAttribute("aria-pressed", on);
    button.setAttribute("aria-label", `${habit.name} done today`);
  }
  return make("li", "habit", make("div", "", plain("strong", habit.name), make("p", "muted", says(habit)), week(habit)), button);
}

// The last seven days at a glance, today at the end.
function week({ days, kind }) {
  const done = new Set(days);
  const marks = Array.from({ length: 7 }, (_, at) => {
    const date = new Date();
    date.setDate(date.getDate() - 6 + at);
    return make("i", done.has(isoDay(date)) ? "on" : "");
  });
  const whole = make("div", `week ${kind}`, ...marks);
  whole.setAttribute("aria-hidden", "true"); // the line above says it in words
  return whole;
}

const WEEKS = 5;

// The last weeks, from Saturday as the vault's are, each day a button.
function calendar(habit) {
  const now = ofDay(isoDay(new Date()));
  const start = new Date(now);
  start.setDate(now.getDate() - ((now.getDay() + 1) % 7) - 7 * (WEEKS - 1));
  const days = new Set(habit.days);
  const cells = Array.from({ length: 7 * WEEKS }, (_, at) => {
    const date = new Date(start);
    date.setDate(start.getDate() + at);
    const day = isoDay(date);
    if (date > now) return make("span");
    const on = days.has(day);
    const cell = changer(on ? "on" : "", String(date.getDate()), { change: "mark", name: habit.name, day, on: !on });
    cell.setAttribute("aria-pressed", on);
    cell.setAttribute("aria-label", `${spoken(day)}, ${habit.kind === "quit" ? "slipped" : "done"}`);
    return cell;
  });
  const names = Array.from({ length: 7 }, (_, at) => {
    const date = new Date(start);
    date.setDate(start.getDate() + at);
    return make("span", "muted", date.toLocaleDateString([], { weekday: "narrow" }));
  });
  return make("div", `calendar ${habit.kind}`, ...names, ...cells);
}

function drawHabits({ habits }) {
  const way = { active: [["Pause", "paused"], ["Drop", "dropped"]], paused: [["Resume", "active"], ["Drop", "dropped"]], dropped: [["Resume", "active"]] };
  const drawn = habits.map((habit) => make("section", `panel padded habit-card ${habit.status}`,
    make("h3", "", noteLink(habit.note, habit.name), habit.status === "active" ? null : make("span", "muted", capital(habit.status))),
    make("p", "muted", says(habit)),
    habit.status === "active" ? calendar(habit) : null,
    make("p", "pair", ...(way[habit.status] ?? []).map(([name, status]) => changer("", name, { change: "habit_status", name: habit.name, status })))));
  // Not plain numbers, which an object puts before its other keys.
  const often = { daily: "Every day", ...Object.fromEntries([1, 2, 3, 4, 5, 6].map((times) => [`week-${times}`, `${counted(times, "day")} a week`])), quit: "Never: I am stopping it" };
  const fields = { name: text("Habit", { required: true, maxLength: 60 }, "across"), often: choice("How often", often, "across") };
  const add = form("Add habit", fields, ({ name, often }) => ({
    change: "new_habit", name, quit: often === "quit", times: Number(often.split("-")[1]) || null,
  }));
  return [
    habits.some((habit) => habit.kind === "quit") ? make("p", "muted", "For one you are stopping, mark only the days you slipped.") : null,
    ...drawn,
    make("h2", "", "New habit"),
    make("section", "panel padded", add),
  ].filter(Boolean);
}

// One series, each bar with its name and its value: nothing is left to guess from a length.
function bars(rows, unit) {
  const most = Math.max(...rows.map(({ value }) => value ?? 0), 0);
  return make("figure", "bars",
    unit ? make("figcaption", "muted", unit) : null,
    ...rows.map(({ name, value, says }) =>
      make("div", "", make("p", "", make("span", "", name), make("strong", "", says)), bar(most ? (value ?? 0) / most : 0))));
}

function drawMoney({ month, months, by, days, errors, categories, who, balances, worth, rate, savings, history, total }) {
  const all = [...new Set([...months, isoDay(new Date()).slice(0, 7), month])].sort().reverse();
  const select = menu("Month", all.map((name) => [name, spoken(`${name}-01`, { month: "long", year: "numeric" })]), month);
  select.addEventListener("change", () => swap(`#today/money?${new URLSearchParams({ month: select.value })}`));
  const line = (day, { line: written, amount, currency, was, category, note }) => make("li", "spent",
    make("div", "", plain("strong", note || capital(category)), make("p", "muted", [note ? capital(category) : "", was].filter(Boolean).join(" · "))),
    make("span", "", `${amount} ${currency}`),
    carefully("plain", "Remove", "Really?", { change: "remove_expense", day, line: written }));
  const past = (key, rows) => rows.map((row) => ({ name: row.label, value: row[key], says: row[`${key}_shown`] || "–" }));
  return [
    select,
    errors.length ? make("p", "warning-line", `These lines cannot be read, and are in no sum: ${errors.join("; ")}`) : null,
    make("p", "sum", ...sums({ total }).map((sum) => make("strong", "", sum)), make("span", "muted", rate ? `spent, dollars at ${rate.shown} IQD` : "spent")),
    make("div", "panel", fold("Add an expense", expenseForm(categories))),
    ...Object.keys(CURRENCIES).flatMap((currency) => {
      const some = by.filter((one) => one.currency === currency).toSorted((a, b) => b.amount - a.amount);
      return some.length ? [make("h2", "", `By category, ${currency}`), make("section", "panel padded", bars(some.map(({ category, amount, shown: says }) => ({ name: capital(category), value: amount, says }))))] : [];
    }),
    ...(days.length ? [make("h2", "", "Day by day")] : []),
    ...days.map(({ day, lines }) => make("section", "", make("h3", "day", spoken(day)), make("ul", "panel", ...lines.map((one) => line(day, one))))),
    make("h2", "", "Savings"),
    apart(balances),
    worth ? make("p", "muted", `${worth} IQD together, at ${rate.shown} IQD for a dollar (${spoken(rate.day)})`) : null,
    make("div", "panel", fold("Change the savings", savingsForm(who)), savings.length ? fold("Every change", make("ul", "", ...savings.map((row) => make("li", "spent",
      make("div", "", make("strong", "", `${row.who}, ${row.kind}`), plain("p", [spoken(row.day), row.was, row.note].filter(Boolean).join(" · "))),
      make("span", "", `${row.change || row.balance} ${row.currency}`))))) : null),
    make("h2", "", "Over time, in IQD, up to today"),
    make("div", "panel",
      fold("Savings by month", bars(past("saved", history.month))),
      fold("Savings by week", bars(past("saved", history.week))),
      fold("Spending by month", bars(past("spent", history.month))),
      fold("Spending by week", bars(past("spent", history.week)))),
  ].filter(Boolean);
}
