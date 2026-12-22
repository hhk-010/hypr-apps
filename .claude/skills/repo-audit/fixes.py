"""Writes the fix run's report: each finding's last outcome, what the reviewers repaired, and what is left.

    python3 -I fixes.py <result.json> <plan.json> <out.md> [--intro file.md]

<result.json> is fix.workflow.js's return value. A finding's outcome is the last one given, in run order: crates,
app agents, reviewers, shared steps, check. So a reviewer or a later step that settled a finding overrides the
first agent's word, except that a later skip never hides an earlier fix. --intro is what the main session found when it checked the branch itself.
"""

import argparse
import collections
import json


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("result")
    parser.add_argument("plan")
    parser.add_argument("out_md")
    parser.add_argument("--intro")
    a = parser.parse_args()
    r = json.load(open(a.result))
    plan = json.load(open(a.plan))
    findings = {f["id"]: f for f in json.load(open(plan["report"]))["findings"]}

    final = {}

    def take(results, who):
        # A later step that skips a finding, or finds it not real, usually means an earlier one already fixed it
        # ("already done before this step"), so it adds its note rather than hiding the fix. A reviewer that finds
        # a fix incomplete still turns fixed into partly fixed.
        for x in results or []:
            earlier = final.get(x["id"])
            if earlier and earlier["outcome"] in ("fixed", "partly_fixed") and x["outcome"] in ("skipped", "not_real"):
                earlier["note"] += f" Then {who}: {x['note']}"
            else:
                final[x["id"]] = dict(x, by=who)

    take((r.get("crates") or {}).get("results"), "crates")
    groups = [g for g in r.get("groups") or [] if g]
    for g in groups:
        for f in g["fixes"]:
            take(f["results"], f["app"])
    for g in groups:
        take((g.get("review") or {}).get("results"), "review of " + " and ".join(g["group"]))
    for i, s in enumerate(r.get("shared") or []):
        take((s or {}).get("results"), f"shared step {i + 1}")
    take((r.get("check") or {}).get("results"), "check")

    wanted = list(plan["crates"]) + [i for ids in plan["apps"].values() for i in ids] + [i for s in plan["shared"] for i in s]
    wanted += [i for ids in plan.get("suggestions", {}).values() for i in ids]
    missing = sorted(set(wanted) - set(final))
    counts = collections.Counter(v["outcome"] for v in final.values())

    lines = [f"# Fixes for {plan['report']}\n"]
    lines.append(f"Branch `{plan['branch']}`, from `{plan['base'][:7]}`. Outcomes: "
                 + ", ".join(f"{n} {k.replace('_', ' ')}" for k, n in counts.most_common())
                 + (f"; **{len(missing)} without one**: {', '.join(missing)}" if missing else "") + ".\n")
    if a.intro:
        lines.append(open(a.intro).read().strip() + "\n")
    check = r.get("check") or {}
    if check:
        lines.append("## The check's verdict\n")
        lines.append(check.get("state", "") + "\n")
        lines += [f"- `{c['command']}`: {c['result']}" for c in check.get("commands", [])]
        lines.append("")

    lines.append("## Not fixed, or only in part\n")
    lines.append("| Finding | Outcome | By | Why |")
    lines.append("|---|---|---|---|")
    for k in sorted(final, key=lambda k: (final[k]["outcome"], k)):
        v = final[k]
        if v["outcome"] != "fixed":
            title = findings.get(k, {}).get("title", "")
            lines.append(f"| **{k}** {cell(title)} | {v['outcome'].replace('_', ' ')} | {v['by']} | {cell(v['note'])} |")
    lines.append("")

    left = list(r.get("needs") or [])
    for i, s in enumerate(r.get("shared") or []):
        left += [f"shared step {i + 1}: {n}" for n in (s or {}).get("needs", [])]
    if left:
        lines.append("## Left over\n")
        lines.append("What agents could not do inside their folder, or chose to leave. Later steps took some of "
                     "these: check each against the table above.\n")
        lines += [f"- {cell(n)}" for n in left]
        lines.append("")

    lines.append("## Problems the reviewers and the check found in the fixes\n")
    for g in groups:
        for p in (g.get("review") or {}).get("problems", []):
            mark = "repaired" if p["repaired"] else "**not repaired**"
            lines.append(f"- {p['app']}, {p['id']} ({mark}): {cell(p['problem'])}")
    for p in check.get("problems", []):
        mark = "repaired" if p["repaired"] else "**not repaired**"
        lines.append(f"- {p['where']} ({mark}): {cell(p['problem'])}")
    lines.append("")

    lines.append("## Every finding\n")
    lines.append("| Finding | Outcome | By | Note |")
    lines.append("|---|---|---|---|")
    for k in sorted(final):
        v = final[k]
        lines.append(f"| **{k}** {cell(findings.get(k, {}).get('title', ''))} | {v['outcome'].replace('_', ' ')} | "
                     f"{v['by']} | {cell(v['note'])} |")
    open(a.out_md, "w").write("\n".join(lines) + "\n")
    print(dict(counts), "missing:", missing)


def cell(text):
    return text.replace("|", "\\|").replace("\n", " ")


if __name__ == "__main__":
    main()
