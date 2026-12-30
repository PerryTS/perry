"""The page of bench.py: what got slower, by which commits, and every number with its trend.

A history is a folder with one result of `bench.py run` per file. A result is compared with the
last earlier one of the same machine and the same build profile that measured the case.
"""
import json
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# What is compared: (name, key, the least change in percent, the least change in units). The
# spread of the runs raises the percentage. Time stands in where instructions were not counted.
RUN = ("instructions", "instructions", 3, 2e6), ("time", "ms", 10, 2)
COMPILE = ("compile instructions", "compile_instructions", 5, 1e9), ("compile time", "compile_ms", 25, 1000)
OTHER = (("memory", "rss_kb", 20, 4096), ("compile memory", "compile_rss_kb", 15, 65536), ("size", "size_bytes", 1, 16384))
CREEP_PCT, CREEP_RESULTS = 5, 30
COMPILE_CASES = "language/startup", "packages/zod", "compile/bundle"
BARS = "▁▂▃▄▅▆▇█"


def load(folder):
    results = [json.loads(p.read_text(encoding="utf-8")) for p in sorted(Path(folder).glob("*.json"))]
    return sorted((r for r in results if r.get("schema") == 1), key=lambda r: r["date"])


def ok(result, name):
    case = result["cases"].get(name)
    return case["perry"] if case and case["status"] == "ok" else None


def like(results, now):
    """The results before `now` that can be compared with it."""
    return [r for r in results if (r["machine"], r["build"]) == (now["machine"], now["build"]) and r["date"] < now["date"]]


def changes(old, new):
    """[(what, key, before, now, change in percent)] beyond the noise, worse and better."""
    kinds = list(OTHER)
    for counted, clock in (RUN, COMPILE):
        kinds.insert(0, counted if old.get(counted[1]) and new.get(counted[1]) else clock)
    found = []
    for what, key, percent, units in kinds:
        before, after = old.get(key), new.get(key)
        if not before or after is None:
            continue
        change = (after / before - 1) * 100
        noise = max(percent, old.get(key + "_spread_pct", 0), new.get(key + "_spread_pct", 0))
        if abs(change) > noise and abs(after - before) >= units:
            found.append((what, key, before, after, change))
    return found


def compare(earlier, now):
    """{case: (the commit it is compared with, its changes)}; a case that broke has the change None."""
    found = {}
    for name, case in now["cases"].items():
        last = next((r for r in reversed(earlier) if ok(r, name)), None)
        if last is None or case["status"] == "skipped":
            continue
        moved = changes(ok(last, name), case["perry"]) if case["status"] == "ok" else None
        if moved is None or moved:
            found[name] = (last["commit"], moved)
    return found


def worse(found):
    return {n: (c, m if m is None else [x for x in m if x[4] > 0]) for n, (c, m) in found.items() if m is None or any(x[4] > 0 for x in m)}


def creeping(earlier, now, known):
    """Cases that lost a little at a time: above their best of the last results, and in no list yet."""
    found = []
    for name in now["cases"]:
        new = ok(now, name)
        if name in known or not new or not new.get("instructions"):
            continue
        past = [(p["instructions"], r["commit"]) for r in earlier[-CREEP_RESULTS:] if (p := ok(r, name)) and p.get("instructions")]
        if not past:
            continue
        best, commit = min(past)
        change = (new["instructions"] / best - 1) * 100
        if change > max(CREEP_PCT, new["instructions_spread_pct"]) and new["instructions"] - best >= RUN[0][3]:
            found.append((name, commit, ("instructions", "instructions", best, new["instructions"], change)))
    return found


def show(key, value):
    if value is None:
        return "-"
    if key.endswith("instructions"):
        return f"{value / 1e9:,.1f} G" if value >= 1e10 else f"{value / 1e6:,.0f} M"
    if key.endswith("ms"):
        return f"{value / 1000:,.1f} s" if value >= 1e4 or key == "compile_ms" else f"{value:,.0f} ms"
    kb = value if key.endswith("kb") else value / 1024
    return f"{kb / 1024:,.1f} MB" if kb >= 1024 else f"{kb:,.0f} KB"


def trend(results, name, key):
    """One bar per result. The scale spans at least 20 %, so that noise looks flat."""
    values = [p[key] for r in results if (p := ok(r, name)) and p.get(key)][-14:]
    if len(values) < 2:
        return ""
    low = min(values)
    span = max(max(values) - low, low * 0.2)
    return "".join(BARS[round((v - low) / span * 7)] for v in values)


def commits(old, new):
    log = subprocess.run(
        ["git", "log", "--format=- %h %s", f"{old}..{new}", "--", "crates", "Cargo.toml", "Cargo.lock"],
        cwd=ROOT, capture_output=True, text=True,
    )
    if log.returncode != 0:
        return "- unknown: git does not have both commits"
    lines = log.stdout.splitlines()
    if len(lines) > 25:
        lines[25:] = [f"- and {len(lines) - 25} more: `git log --oneline {old[:10]}..{new[:10]} -- crates`"]
    return "\n".join(lines)


def table(*rows):
    head, *body = rows
    lines = [head, ["---"] + ["---:"] * (len(head) - 1), *body]
    return "\n".join("| " + " | ".join(map(str, line)) + " |" for line in lines)


def change_rows(found):
    rows = [("Case", "What", "Before", "Now", "Change")]
    for name, (_, moved) in found.items():
        if moved is None:
            rows.append((name, "does not work any more", "", "", ""))
        rows += [(name, what, show(key, a), show(key, b), f"{change:+.1f} %") for what, key, a, b, change in moved or ()]
    return rows


def top(results):
    """The part that says what got worse since the last run."""
    now, earlier = results[-1], like(results, results[-1])
    if not earlier:
        return "## Slower since the last run\n\nNothing to compare with: the first result of this machine and build."
    found = compare(earlier, now)
    slow = worse(found)
    parts = ["## Slower since the last run", table(*change_rows(slow)) if slow else "Nothing."]
    for old in dict.fromkeys(commit for commit, _ in slow.values()):
        between = commits(old, now["commit"])
        parts += [f"Commits between `{old[:10]}` and `{now['commit'][:10]}` that touch the code of Perry:", between or "None: the same code."]
    slowly = creeping(earlier, now, slow)
    if slowly:
        parts += [f"## Slower little by little\n\nMore than {CREEP_PCT} % above the best of the last {CREEP_RESULTS} results.",
                  table(("Case", "Best", "Now", "Change", "Best at"),
                        *((n, show(k, a), show(k, b), f"{c:+.1f} %", commit[:10]) for n, commit, (_, k, a, b, c) in slowly))]
    return "\n\n".join(parts)


def small(key, value):
    """The cost of one operation, with three digits."""
    if value is None:
        return "-"
    steps = ((1e9, " G"), (1e6, " M"), (1e3, " k"), (1, "")) if key == "instructions" else ((1e3, " s"), (1, " ms"), (1e-3, " µs"), (1e-6, " ns"))
    size, unit = next((s for s in steps if value >= s[0]), steps[-1])
    value /= size
    return f"{value:,.{max(0, 2 - (value >= 10) - (value >= 100))}f}{unit}"


def operations(result):
    """What one operation costs in Perry and in Node: a table per subject, the worst on top."""
    subjects = {}
    for name in result["cases"]:
        one = result["cases"][name].get("operation")
        if not one or not (perry := ok(result, name)):
            continue
        node = result["cases"][name].get("node", {})
        cells, ratios = [], []
        for key in ("ms", "instructions"):
            # Runs that differ by more than their median say nothing about one operation.
            mine, theirs = (side[key] if (side.get(key) or 0) > 0 and side.get(key + "_spread_pct", 0) <= 100 else None for side in (perry, node))
            ratios.append(mine / theirs if mine and theirs else None)
            cells += [small(key, v and v / one["count"]) for v in (mine, theirs)] + [f"{ratios[-1]:.2f}" if ratios[-1] else "-"]
        subject, case = name.split("/")
        subjects.setdefault(subject, []).append((ratios[1] or ratios[0] or 0, (f"{one['name']} (`{case}`)", *cells)))
    if not subjects:
        return ""
    parts = ["## What one operation costs\n\nWithout the start of the program. Perry / Node below 1: Perry needs less. The worst is on top, by "
             "instructions; time also moves with the load of the machine, and in `http` with the other side of the connection. A dash: the runs differed too much."]
    for subject, rows in sorted(subjects.items(), key=lambda s: -max(r[0] for r in s[1])):
        rows.sort(key=lambda r: -r[0])
        head = ("One operation", "Perry", "Node", "Perry / Node", "Perry, instructions", "Node, instructions", "Perry / Node")
        parts.append(f"### {subject}\n\n" + table(head, *(cells for _, cells in rows)))
    return "\n\n".join(parts)


def page(results):
    now, earlier = results[-1], like(results, results[-1])
    known = [*earlier, now]
    parts = ["# Perry benchmarks",
             f"{now['date'][:16].replace('T', ' ')} UTC, commit `{now['commit'][:10]}`, {now['build']} build, {now['machine']}, "
             f"Node {(now['engines'].get('node') or '-').lstrip('v')}. {len(now['cases'])} cases, median of {now['runs']} runs."]
    if now["build"] != "release":
        parts.append(f"A development build on one {'Mac' if 'Darwin' in now['machine'] else 'machine'}: the times are not those of a release.")
    parts.append(top(results))
    fast = {n: (c, better) for n, (c, m) in compare(earlier, now).items() if m and (better := [x for x in m if x[4] < 0])}
    if fast:
        parts += ["## Faster since the last run", table(*change_rows(fast))]
    broken = [(n, c["status"], c["why"].replace("\n", " ").replace("|", "\\|")[:200]) for n, c in now["cases"].items() if c["status"] != "ok"]
    if broken:
        parts += ["## Not measured", table(("Case", "Status", "Why"), *broken)]
    rows = [(n, *(show(k, p.get(k)) for k in ("compile_ms", "compile_instructions")), trend(known, n, "compile_instructions"),
             show("compile_rss_kb", p.get("compile_rss_kb")), trend(known, n, "compile_rss_kb"), show("size_bytes", p.get("size_bytes")))
            for n in COMPILE_CASES if (p := ok(now, n))]
    if rows:
        parts += ["## Compiling", table(("Program", "Time", "Instructions", "Trend", "Peak memory", "Trend", "Program size"), *rows)]
    if costs := operations(now):
        parts.append(costs)
    subjects = {}
    for name in now["cases"]:
        if (p := ok(now, name)) and "ms" in p:
            node = now["cases"][name].get("node", {})
            key = "instructions" if p.get("instructions") else "ms"
            subjects.setdefault(name.split("/")[0], []).append((
                name.split("/")[1], show("instructions", p.get("instructions")), trend(known, name, key), show("ms", p["ms"]),
                show("rss_kb", p["rss_kb"]), f"{p[key] / node[key]:.2f}" if node.get(key) else "-"))
    parts.append("## All cases\n\nPerry / Node below 1: Perry needs less. The trend is the cost, low is good, newest at the right.")
    parts += [f"### {s}\n\n" + table(("Case", "Instructions", "Trend", "Time", "Memory", "Perry / Node"), *rows) for s, rows in subjects.items()]
    return "\n\n".join(parts) + "\n"


def write(folder):
    results = load(folder)
    if not results:
        raise SystemExit(f"bench.py: no result in {folder}")
    out = Path(folder) / "README.md"
    out.write_text(page(results), encoding="utf-8")
    return top(results), out
