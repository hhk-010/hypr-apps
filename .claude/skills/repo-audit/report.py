"""Turns the audit workflow's result into the report the user reads and the data the fix workflow reads.

    python3 -I report.py <result.json> <out.md> <out.json> [--merge a,b,c ...] [--intro file.md] [--patterns file.md]

<result.json> is the workflow's return value ({kept, refuted, notes, missing}). Each --merge names findings that
are one issue reported by several reviewers: the first is kept and the others go into its `also`. --intro adds
what only this run knows (the clippy baseline, an uncommitted change) after the counts, and --patterns is the
section on problems that recur across apps, written by the main session from the findings.
"""

import argparse
import collections
import datetime
import json

SEVERITY = {"high": 0, "medium": 1, "low": 2}
KIND = {"bug": 0, "memory": 1, "speed": 2, "consistency": 3, "suggestion": 4}
APPS = {
    "ragents": "rAgents", "rdictate": "rDictate", "rlauncher": "rLauncher", "rpdf": "rPDF",
    "rprojects": "rProjects", "rservers": "rServers", "rlibrary": "rLibrary", "rtasks": "rTasks", "rview": "rView",
    "rwalls": "rWalls", "rremote": "rRemote", "rmatrix": "rMatrix", "rtoday": "rToday",
}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("result")
    parser.add_argument("out_md")
    parser.add_argument("out_json")
    parser.add_argument("--merge", action="append", default=[])
    parser.add_argument("--intro")
    parser.add_argument("--patterns")
    parser.add_argument("--date", default=datetime.date.today().strftime("%-d %B %Y"))
    a = parser.parse_args()

    result = json.load(open(a.result))
    found = len(result["kept"]) + len(result["refuted"])
    by_id = {f["id"]: f for f in result["kept"]}
    for group in a.merge:
        first, *others = group.split(",")
        main_finding = by_id[first]
        main_finding.setdefault("also", [])
        for other in others:
            o = by_id.pop(other)
            main_finding["also"].append({k: o[k] for k in ("id", "file", "line", "title", "detail", "scenario", "fix")})
            if SEVERITY[o["severity"]] < SEVERITY[main_finding["severity"]]:
                main_finding["severity"] = o["severity"]
    items = sorted(by_id.values(), key=lambda f: (SEVERITY[f["severity"]], f["id"]))
    json.dump({"findings": items, "refuted": result["refuted"], "notes": result["notes"]}, open(a.out_json, "w"),
              indent=1, ensure_ascii=False)

    severities = collections.Counter(f["severity"] for f in items)
    verdicts = collections.Counter(f["verdict"] for f in items)
    merged = len(result["kept"]) - len(items)
    lines = [f"# Audit of hypr-apps, {a.date}\n"]
    lines.append(
        f"{found} findings came back. The checkers refuted {len(result['refuted'])} (listed at the end), and {merged} "
        f"repeated an issue another reviewer had also found and are merged here, which leaves **{len(items)}**: "
        f"{severities['high']} high, {severities['medium']} medium and {severities['low']} low. Of these, "
        f"{verdicts['confirmed']} are *confirmed* (the checker traced the code and it holds) and "
        f"{verdicts['plausible']} are *plausible* (likely, not fully established)"
        + (f"; {verdicts['unverified']} were never checked" if verdicts["unverified"] else "")
        + ". Checkers are lenient, so treat *plausible* findings, and suggestions especially, as worth a look rather "
        "than settled.\n"
    )
    if result.get("missing"):
        lines.append(f"**Reviewers that returned nothing:** {', '.join(result['missing'])}. Their scope is not covered.\n")
    if a.intro:
        lines.append(open(a.intro).read().strip() + "\n")
    lines.append(f"The same findings as data, for the fix pass: `{a.out_json}`.\n")

    apps = collections.defaultdict(collections.Counter)
    for f in items:
        apps[group_of(f)][f["kind"]] += 1
        apps[group_of(f)][f["severity"]] += 1
    order = sorted(apps, key=lambda g: (g.startswith("Across"), g.startswith("crates"), g.lower()))
    lines.append("## By app\n")
    lines.append("| App | High | Medium | Low | Bugs | Speed | Memory | Consistency | Suggestions |")
    lines.append("|---|---|---|---|---|---|---|---|---|")
    for g in order:
        c = apps[g]
        cells = [c[k] or "" for k in ("high", "medium", "low", "bug", "speed", "memory", "consistency", "suggestion")]
        lines.append(f"| {g} | " + " | ".join(str(x) for x in cells) + " |")
    lines.append("")
    if a.patterns:
        lines.append("## Patterns that cross apps\n")
        lines.append(open(a.patterns).read().strip() + "\n")

    lines.append("## Fix first: high and medium bugs\n")
    lines += [block(f) for f in items if f["severity"] != "low" and f["kind"] == "bug"]
    lines.append("## High and medium: speed, memory and consistency\n")
    lines += [block(f) for f in items if f["severity"] != "low" and f["kind"] in ("speed", "memory", "consistency")]
    lines.append("## High and medium: suggestions\n")
    lines += [block(f) for f in items if f["severity"] != "low" and f["kind"] == "suggestion"]
    lines.append("## Low, by app\n\nClick a finding to open it.\n")
    for g in order:
        low = sorted((f for f in items if f["severity"] == "low" and group_of(f) == g),
                     key=lambda f: (KIND[f["kind"]], f["id"]))
        if low:
            lines.append(f"### {g}\n")
            lines += [block(f, folded=True) for f in low]
    lines.append("## Refuted\n")
    lines += [f"- **{r['id']}**: {r['title']}. {r['reason']}" for r in result["refuted"]]
    lines.append("\n## What the reviewers could not cover\n")
    lines += [f"- **{n['unit']}**: {n['notes']}" for n in result["notes"]]
    open(a.out_md, "w").write("\n".join(lines) + "\n")
    print(len(items), dict(severities), dict(verdicts))


def group_of(f):
    app = f["app"].lower()
    if f["id"].startswith("cross") or "," in app or "(" in app or app == "workspace":
        return "Across apps and shared crates"
    return APPS.get(app, f"crates/{app}")


def where(f):
    return f"`{f['file']}:{f['line']}`" if f["line"] else f"`{f['file']}`"


def block(f, folded=False):
    head = f"#### {f['id']}: {f['title']}\n\n{where(f)} · {f['kind']} · {f['severity']} · {f['verdict']} · fix size {f['size']}"
    if f.get("reviewer_severity") and f["reviewer_severity"] != f["severity"] and not f.get("also"):
        head += f" (reviewer said {f['reviewer_severity']})"
    body = [head, "", f["detail"], "", f"**Scenario.** {f['scenario']}", "", f"**Fix.** {f['fix']}", "",
            f"**Check.** {f['check']}"]
    for o in f.get("also", []):
        body += ["", f"**Also reported as {o['id']}** ({where(o)}): {o['title']}. {o['detail']}"]
    text = "\n".join(body)
    if not folded:
        return text + "\n"
    return (f"<details><summary><b>{f['id']}</b> {f['title']} ({f['kind']}, {f['verdict']}, {f['size']})</summary>\n\n"
            f"{text}\n\n</details>\n")


if __name__ == "__main__":
    main()
