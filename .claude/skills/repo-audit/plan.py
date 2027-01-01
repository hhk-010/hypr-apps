"""Sorts an audit report's findings into a plan for fix.workflow.js, by the folder each finding's file is in.

    python3 -I plan.py audit/<date>.json > plan.json

A finding in apps/<app>/ goes to that app's agent and one in crates/ to the crates agent. Anything else lands in
`unsorted`, which the fix workflow refuses to run with: the cross-app reviewer's findings, a finding whose app
names more than one, and one reported again in another folder. Those need a decision by hand (see SKILL.md),
because the app agents run side by side and may change only their own folder. Suggestions are left out: add the
ones the user picks to `suggestions.<app>`.
"""

import json
import re
import subprocess
import sys

# Apps whose fixes one reviewer checks together, because they are alike.
GROUPS = [["rlauncher"], ["rpdf", "rview"], ["rtasks", "rlibrary"], ["rservers", "rprojects", "rremote"], ["rwalls"],
          ["ragents", "rdictate", "rmatrix", "rtoday"]]


def folder(path):
    m = re.match(r"(apps|crates)/([^/]+)/", path)
    return (m.group(1), m.group(2)) if m else (None, None)


def dirty():
    """The files with uncommitted changes before the run: hhk's work, which no agent may touch or stage."""
    status = subprocess.run(["git", "status", "--porcelain"], capture_output=True, text=True, check=True).stdout
    return [line[3:] for line in status.splitlines() if line[3:]]


def main():
    report = sys.argv[1]
    findings = json.load(open(report))["findings"]
    plan = {"report": report, "branch": "audit-fixes", "base": "", "trailer": "", "crates": [], "apps": {},
            "groups": GROUPS, "shared": [], "suggestions": {}, "unsorted": [], "dirty": dirty()}
    for f in findings:
        if f["kind"] == "suggestion":
            continue
        place = folder(f["file"])
        elsewhere = any(folder(o["file"]) != place for o in f.get("also", []))
        several = f["id"].startswith("cross") or "," in f["app"] or "(" in f["app"]
        if several or elsewhere or place[0] is None:
            plan["unsorted"].append(f"{f['id']}: {f['app']}: {f['file']}: {f['title']}")
        elif place[0] == "crates":
            plan["crates"].append(f["id"])
        else:
            plan["apps"].setdefault(place[1], []).append(f["id"])
    known = {app for group in GROUPS for app in group}
    for app in plan["apps"]:
        if app not in known:
            plan["groups"].append([app])
    json.dump(plan, sys.stdout, indent=1)
    print()


if __name__ == "__main__":
    main()
