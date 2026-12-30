#!/usr/bin/env python3
"""Measure Perry: every benchmarks/<subject>/<case>.ts, found by itself.

  bench.py list [WHAT...]             the cases
  bench.py run [WHAT...]              compile and measure them, beside Node
  bench.py run --history DIR          the same; keeps the result in DIR, writes the page
                                      DIR/README.md and prints only what got slower;
                                      with --publish both go to the branch `benchmarks`
  bench.py page DIR                   write that page again
  bench.py check RESULT.json          compare a result with the limits of baseline.json

WHAT is a subject (strings), a case (strings/concat) or a path; none means all.
benchmarks/README.md says how to add a case and how to read the numbers.
"""
import argparse
import datetime
import functools
import json
import os
import platform
import re
import shutil
import signal
import socket
import statistics
import subprocess
import sys
import tempfile
import threading
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import page  # noqa: E402
ROOT = HERE.parent
BASELINE = HERE / "baseline.json"
BRANCH = "benchmarks"
SKIP_DIRS = {"gates"}
TIMEOUT_S = 300
MAC = sys.platform == "darwin"


def find_cases(what=()):
    every = {f"{p.parent.name}/{p.stem}": p for p in sorted(HERE.glob("*/*.ts")) if p.parent.name not in SKIP_DIRS}
    if not what:
        return every
    chosen = {}
    for name in what:
        key = name.rstrip("/").removeprefix("benchmarks/").removesuffix(".ts")
        hits = {c: p for c, p in every.items() if c == key or c.startswith(key + "/")}
        if not hits:
            sys.exit(f"bench.py: no subject or case '{name}'; see bench.py list")
        chosen.update(hits)
    return chosen


def header(source):
    """The `// name: value` lines at the top of a case."""
    found = {}
    for line in source.read_text(encoding="utf-8").splitlines():
        if not line.startswith("//"):
            break
        if m := re.match(r"// (sizes|peer|operation): (.+)", line):
            found[m[1]] = m[2]
    sizes = [int(n) for n in found.get("sizes", "").split()]
    if sizes and (len(sizes) != 2 or not 0 < sizes[0] < sizes[1]):
        raise ValueError(f"{source}: `// sizes:` takes a small and a larger number")
    if bool(sizes) != ("operation" in found):
        raise ValueError(f"{source}: `// sizes:` and `// operation:` go together")
    return sizes, found.get("peer"), operation(sizes, found["operation"]) if sizes else None


def operation(sizes, text):
    """What one operation is, and how many the difference between the two sizes holds."""
    name, per_unit = re.fullmatch(r"(.+?)(?:, (\d+) per unit)?", text).groups()
    return {"name": name, "count": (sizes[1] - sizes[0]) * int(per_unit or 1)}


# --- one process ---------------------------------------------------------------


@functools.cache
def perf_counts(*perf):
    """Whether perf is there and the kernel lets this user count."""
    return bool(shutil.which(perf[0])) and subprocess.run([*perf, "true"], capture_output=True).returncode == 0


def counted(cmd):
    """The command that also counts instructions, and how to read the count from its stderr."""
    if MAC:
        return ["/usr/bin/time", "-l", *cmd], r"(\d+)\s+instructions retired"
    perf = ["perf", "stat", "-x,", "-e", "instructions:u"]
    if perf_counts(*perf):
        return [*perf, *cmd], r"(?m)^(\d+),[^,]*,instructions"
    return cmd, None


def start(cmd, cwd, env=None):
    """Start a command below a small Python parent that writes its wall time and peak memory to a file."""
    command, pattern = counted(cmd)
    report = tempfile.NamedTemporaryFile(prefix="perry-bench-", delete=False)
    report.close()
    parent = (
        "import resource,subprocess,sys,time;"
        "t=time.perf_counter();c=subprocess.call(sys.argv[2:]);t=time.perf_counter()-t;"
        "open(sys.argv[1],'w').write(f'{t*1000} {resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss}');"
        "sys.exit(c if c>=0 else 128-c)"
    )
    proc = subprocess.Popen(
        [sys.executable, "-I", "-c", parent, report.name, *command], cwd=cwd, env=env,
        stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        encoding="utf-8", errors="backslashreplace", start_new_session=True,
    )
    return proc, pattern, Path(report.name)


def finish(proc, pattern, report):
    try:
        out, err = proc.communicate(timeout=TIMEOUT_S)
        numbers = report.read_text().split()
    except subprocess.TimeoutExpired:
        os.killpg(proc.pid, 9)
        proc.communicate()
        return {"exit": "timeout", "out": "", "err": ""}
    except BaseException:
        # Interrupted: the program is in a session of its own and gets no Ctrl-C.
        os.killpg(proc.pid, 9)
        proc.communicate()
        raise
    finally:
        report.unlink()
    if not numbers:
        return {"exit": "killed", "out": out, "err": err}
    ms, rss = map(float, numbers)
    count = re.search(pattern, err) if pattern else None
    # A virtual machine without counters reports 0.
    return {"exit": proc.returncode, "out": out, "err": err, "ms": ms, "rss_kb": round(rss / 1024 if MAC else rss),
            "instructions": int(count[1]) or None if count else None}


def measure(cmd, cwd, env=None):
    return finish(*start(cmd, cwd, env))


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return str(s.getsockname()[1])


def once(cmd, size, peer, cwd):
    """One run of a case, with a temporary folder of its own: some cases write gigabytes there."""
    with tempfile.TemporaryDirectory(prefix="perry-bench-") as temp:
        return run_program(cmd, size, peer, cwd, {**os.environ, "TMPDIR": temp, "TEMP": temp, "TMP": temp})


def run_program(cmd, size, peer, cwd, env):
    """A `peer` is the other side of the connection: Node, and not measured."""
    args = [str(size)] if size else []
    if not peer:
        return measure([*cmd, *args], cwd, env)
    port = free_port()
    node_peer = ["node", str(HERE / "http/peer.mjs"), peer, port, str(size)]
    if peer == "serve":
        server = subprocess.Popen(node_peer, stdout=subprocess.PIPE, text=True)
        server.stdout.readline()
        try:
            return measure([*cmd, *args, port], cwd, env)
        finally:
            server.kill()
            server.communicate()
    proc, pattern, report = start([*cmd, *args, port], cwd, env)
    watchdog = threading.Timer(TIMEOUT_S, os.killpg, (proc.pid, 9))
    watchdog.start()
    first = proc.stdout.readline()
    watchdog.cancel()
    client = None
    try:
        if first:
            client = subprocess.run(node_peer, capture_output=True, text=True, timeout=TIMEOUT_S)
    except subprocess.TimeoutExpired:
        os.killpg(proc.pid, 9)
    sample = finish(proc, pattern, report)
    sample["out"] = first + sample["out"] + (client.stdout if client else "")
    return sample


# --- one case ------------------------------------------------------------------


def one_run(cmd, sizes, peer, cwd):
    """A case with two sizes costs the difference, so neither start nor warm-up is in it."""
    large = once(cmd, sizes[1] if sizes else None, peer, cwd)
    if large["exit"] != 0:
        return large
    own = re.search(r"(?m)^ms:(\d+)$", large["out"])
    large["out"] = re.sub(r"(?m)^ms:\d+\n", "", large["out"])
    if own:
        large["ms"] = int(own[1])
    if sizes:
        small = once(cmd, sizes[0], peer, cwd)
        if small["exit"] != 0:
            return small
        large["ms"] -= small["ms"]
        if large["instructions"] and small["instructions"]:
            large["instructions"] -= small["instructions"]
    return large


def summary(samples):
    """Median and spread. Spread is (highest - lowest) / median, in percent."""
    out = {}
    for key in ("instructions", "ms", "rss_kb"):
        values = [s[key] for s in samples if s.get(key) is not None]
        if len(values) < len(samples):
            continue
        middle = statistics.median(values)
        out[key] = round(middle, 1) if key == "ms" else round(middle)
        out[key + "_spread_pct"] = round((max(values) - min(values)) / middle * 100, 2) if middle else 0
    mad = statistics.median(abs(s["ms"] - statistics.median(x["ms"] for x in samples)) for s in samples)
    out["ms_mad"] = round(mad, 1)
    return out


def compile_case(perry, source, exe):
    # The archives beside each compiler: an older one must not link the runtime under test.
    env = {**os.environ, "PERRY_RUNTIME_DIR": str(Path(perry).parent)}
    sample = measure([perry, "compile", str(source), "-o", str(exe), "--no-cache"], source.parent, env)
    if sample["exit"] != 0 or not exe.exists():
        return None, f"compile failed ({sample['exit']}): {(sample['err'] or sample['out'])[-600:]}"
    return {
        "compile_ms": round(sample["ms"]), "compile_instructions": sample["instructions"],
        "compile_rss_kb": sample["rss_kb"], "size_bytes": exe.stat().st_size,
    }, None


def compile_only(source, perry, work):
    exe = work / "compile-only"
    built, problem = compile_case(perry, source, exe)
    exe.unlink(missing_ok=True)
    return {"status": "failed", "why": problem} if problem else {"status": "ok", "perry": built}


def lower(first, second):
    """Two measurements of one case: the lower number of each kind, because noise only adds."""
    if first["status"] != "ok" or second["status"] != "ok":
        return second
    perry = {k: v if second["perry"].get(k) is None else min(v, second["perry"][k]) for k, v in first["perry"].items() if v is not None}
    return {**first, "perry": perry}


def run_case(source, engines, runs, work):
    try:
        sizes, peer, one = header(source)
    except ValueError as e:
        return {"status": "failed", "why": str(e)}
    if source.parent.name == "packages" and not (source.parent / "node_modules").is_dir():
        return {"status": "skipped", "why": "run `npm ci --ignore-scripts` in benchmarks/packages"}
    result, commands = {"status": "ok", **({"operation": one} if one else {})}, {}
    for name, binary in engines.items():
        if name in ("node", "bun"):
            commands[name] = [binary, *(["--experimental-strip-types", "--no-warnings"] if name == "node" else []), str(source)]
            result[name] = {}
            continue
        exe = work / f"{name}-{source.stem}"
        result[name], problem = compile_case(binary, source, exe)
        if problem:
            return {"status": "failed", "why": f"{name}: {problem}"}
        commands[name] = [str(exe)]
    samples = {name: [] for name in commands}
    # The first start of a new executable is dearer: the system loads and checks it.
    for cmd in commands.values():
        once(cmd, sizes[0] if sizes else None, peer, source.parent)
    # Every engine once per round: a busy moment hits all of them.
    for _ in range(runs):
        for name, cmd in commands.items():
            sample = one_run(cmd, sizes, peer, source.parent)
            if sample["exit"] != 0:
                return {"status": "failed", "why": f"{name}: exit {sample['exit']}: {(sample['err'] or sample['out'])[-600:]}"}
            samples[name].append(sample)
    outputs = {s["out"] for taken in samples.values() for s in taken}
    if len(outputs) > 1:
        shown = {name: taken[0]["out"][:300] for name, taken in samples.items()}
        return {"status": "wrong output", "why": json.dumps(shown)}
    for name, taken in samples.items():
        result[name].update(summary(taken))
    for name in engines:
        (work / f"{name}-{source.stem}").unlink(missing_ok=True)
    return result


# --- commands ------------------------------------------------------------------


def text_of(*cmd):
    try:
        return subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return None


def machine():
    cpu = text_of("sysctl", "-n", "machdep.cpu.brand_string") if MAC else None
    if not cpu and Path("/proc/cpuinfo").exists():
        m = re.search(r"model name\s*: (.+)", Path("/proc/cpuinfo").read_text(encoding="utf-8"))
        cpu = m and m[1]
    return f"{cpu or platform.machine()}, {os.cpu_count()} cores, {platform.system()} {platform.release()}"


def cost(entry):
    """What a case costs: instructions where they were counted, else time."""
    return ("instructions", entry["instructions"]) if entry.get("instructions") else ("ms", entry["ms"])


def row(name, case, others):
    if case["status"] != "ok":
        return f"| {name} | {case['status']} |" + " |" * (4 + len(others))
    perry = case["perry"]
    if "ms" not in perry:
        return f"| {name} | - | - | - | - | {perry['compile_ms'] / 1000:.1f} s |" + " - |" * len(others)
    cells = [f"{perry['instructions'] / 1e6:,.0f} M" if perry.get("instructions") else "-",
             f"{perry['ms']:,.0f} ms", f"{max(perry.get('instructions_spread_pct', 0), 0) if perry.get('instructions') else perry['ms_spread_pct']:.1f} %",
             f"{perry['rss_kb'] / 1024:,.0f} MB", f"{perry['compile_ms'] / 1000:.1f} s"]
    for other in others:
        key, mine = cost(perry)
        theirs = case[other].get(key)
        cells.append(f"{mine / theirs:.2f}" if theirs and theirs > 0 else "-")
    return f"| {name} | " + " | ".join(cells) + " |"


def table_head(others):
    names = ["Case", "Instructions", "Time", "Spread", "Memory", "Compile", *(f"Perry / {o}" for o in others)]
    return "| " + " | ".join(names) + " |\n" + "|---" + "|---:" * (len(names) - 1) + "|"


def command_run(args):
    cases = find_cases(args.what)
    perry = args.perry or os.environ.get("PERRY_BIN") or str(ROOT / "target/release/perry")
    engines = {"perry": perry}
    for other in filter(None, args.against.split(",")):
        engines[other if other in ("node", "bun") else "old"] = other
    for name, binary in engines.items():
        found = shutil.which(binary)
        if not found:
            sys.exit(f"bench.py: no {name} at '{binary}'" + ("; build it, or set PERRY_BIN" if name == "perry" else ""))
        engines[name] = found if name in ("node", "bun") else str(Path(found).resolve())
    others = [n for n in engines if n != "perry"]
    extra = {}
    for item in args.compile:
        name, _, path = item.partition("=")
        if not Path(path).is_file():
            sys.exit(f"bench.py: --compile takes NAME=FILE; no file '{path}'")
        extra[f"compile/{name}"] = Path(path).resolve()
    result = {
        "schema": 1, "date": datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds"),
        "commit": args.commit or text_of("git", "rev-parse", "HEAD"), "machine": machine(), "runs": args.runs,
        "build": Path(engines["perry"]).parent.name,
        "engines": {n: text_of(b, "--version") for n, b in engines.items()},
        # A run that stops half way leaves these, and `check` refuses them.
        "cases": {n: {"status": "failed", "why": "not measured"} for n in [*cases, *extra]},
    }
    out = args.out
    if args.history:
        out = args.history / f"{result['date'][:16].replace(':', '')}-{(result['commit'] or 'unknown')[:10]}.json"
    out.parent.mkdir(parents=True, exist_ok=True)

    def keep(name, case):
        result["cases"][name] = case
        out.write_text(json.dumps(result, indent=1) + "\n", encoding="utf-8")

    with tempfile.TemporaryDirectory(prefix="perry-bench-") as folder:
        work = Path(folder)
        steps = {n: lambda s=s: run_case(s, engines, args.runs, work) for n, s in cases.items()}
        steps |= {n: lambda s=s: compile_only(s, engines["perry"], work) for n, s in extra.items()}
        if not args.history:
            print(table_head(others), flush=True)
        for name, step in steps.items():
            keep(name, step())
            if not args.history:
                print(row(name, result["cases"][name], others), flush=True)
        if args.history:
            # A second measurement decides: only what is slower twice is slower.
            earlier = page.like(page.load(args.history), result)
            for name in page.worse(page.compare(earlier, result)):
                keep(name, lower(result["cases"][name], steps[name]()))
            summary_text, where = page.write(args.history)
            print(f"{summary_text}\n\nThe page: {where}")
        elif operations := page.operations(result):
            print(f"\n{operations}")
    bad = {n: c for n, c in result["cases"].items() if c["status"] != "ok"}
    for name, case in bad.items():
        print(f"\n{name}: {case['status']}: {case['why']}")
    print(f"\n{len(steps) - len(bad)} of {len(steps)} cases measured; {out}")
    if args.publish and bad:
        print("Nothing published: the run is not complete")
        return 1
    if args.publish:
        publish(args.history, out)
    return 1 if any(c["status"] != "skipped" for c in bad.values()) else 0


def publish(folder, result):
    """Add the page and one result to the branch `benchmarks`, without a checkout of it."""
    with tempfile.TemporaryDirectory(prefix="perry-bench-") as tmp:
        def git(*cmd):
            done = subprocess.run(["git", *cmd], cwd=ROOT, env={**os.environ, "GIT_INDEX_FILE": f"{tmp}/index"}, capture_output=True, text=True)
            if done.returncode:
                sys.exit(f"bench.py: nothing published; git {cmd[0]}: {done.stderr.strip()[-600:]}")
            return done.stdout.strip()

        git("fetch", "--quiet", "--no-tags", "origin", f"refs/heads/{BRANCH}")
        tip = git("rev-parse", "FETCH_HEAD")
        git("read-tree", tip)
        for path in (folder / "README.md", result):
            blob = git("hash-object", "-w", str(path.resolve()))
            git("update-index", "--add", "--cacheinfo", f"100644,{blob},{path.name}")
        # The branch is public: the commit does not carry the name of who measured.
        who = ("-c", "user.name=perry-benchmarks", "-c", "user.email=perry-benchmarks@localhost")
        commit = git(*who, "commit-tree", git("write-tree"), "-p", tip, "-m", f"Benchmarks {result.stem}")
        git("push", "--quiet", "origin", f"{commit}:refs/heads/{BRANCH}")
    print(f"Published in the branch {BRANCH}")


def judge(base, now, limits, base_node, now_node):
    """(status, time change in %, memory change in %) of one case against the baseline."""
    old, new = base["perry"], now["perry"]
    ms, rss = (((new[k] / old[k]) - 1) * 100 for k in ("ms", "rss_kb"))
    # Whole milliseconds are the finest step of a program's own clock; above that, three sigma of the samples.
    noise = max(1.0, 3 * 1.4826 * max(old.get("ms_mad", 0), new.get("ms_mad", 0)))
    slower = ms > limits["ms_pct"] and new["ms"] - old["ms"] >= noise
    if slower and base_node and base_node == now_node and base.get("node") and now.get("node"):
        # The same Node lost as much: the machine is slower, not Perry.
        against = (new["ms"] / now["node"]["ms"]) / (old["ms"] / base["node"]["ms"])
        slower = (against - 1) * 100 > limits["ms_pct"] / 2
    bigger = rss > limits["rss_pct"] and new["rss_kb"] - old["rss_kb"] >= 4096
    if slower or bigger:
        return "regression", ms, rss
    faster = ms < -limits["ms_pct"] and old["ms"] - new["ms"] >= noise
    smaller = rss < -limits["rss_pct"] and old["rss_kb"] - new["rss_kb"] >= 4096
    return ("improved" if faster or smaller else "ok"), ms, rss


def command_check(args):
    now = json.loads(args.result.read_text(encoding="utf-8"))
    base = json.loads(args.baseline.read_text(encoding="utf-8"))
    limits, seen = base["limits"], set()
    print(f"Limits: time +{limits['ms_pct']} %, memory +{limits['rss_pct']} %, against {base['commit']}\n")
    print("| Case | Time | Memory | Verdict |\n|---|---:|---:|---|")
    for name, old in base["cases"].items():
        case = now["cases"].get(name)
        if case is None or case["status"] != "ok":
            verdict = "invalid"
            print(f"| {name} | - | - | {case['status'] if case else 'not measured'} |")
        else:
            verdict, ms, rss = judge(old, case, limits, base["engines"].get("node"), now["engines"].get("node"))
            print(f"| {name} | {ms:+.0f} % | {rss:+.0f} % | {verdict} |")
        seen.add(verdict)
    if any(c["status"] in ("failed", "wrong output") for c in now["cases"].values()):
        seen.add("invalid")
    status = next((s for s in ("invalid", "regression", "improved") if s in seen), "ok")
    print(f"\nstatus: {status}")
    if args.update and status in ("ok", "improved"):
        kept = {n: now["cases"][n] for n in base["cases"]}
        args.baseline.write_text(json.dumps({**now, "limits": limits, "cases": kept}, indent=1) + "\n", encoding="utf-8")
    return 0 if status in ("ok", "improved") or (args.warn_only and status == "regression") else 1


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    p = commands.add_parser("list", help="the cases")
    p.add_argument("what", nargs="*")
    p = commands.add_parser("run", help="compile and measure")
    p.add_argument("what", nargs="*", help="subjects, cases or paths; none means all")
    p.add_argument("--perry", help="the compiler, its archives beside it (default: $PERRY_BIN, then target/release/perry)")
    p.add_argument("--against", default="node", help="node, bun, or the path of an older perry; several with commas (default: node)")
    p.add_argument("--runs", type=int, default=3, help="runs per case; the median counts (default: 3)")
    p.add_argument("--commit", help="the commit of that perry (default: HEAD)")
    p.add_argument("--out", type=Path, default=ROOT / ".bench-results/latest.json")
    p.add_argument("--history", type=Path, metavar="DIR", help="keep the result there, write the page and print only what got slower")
    p.add_argument("--publish", action="store_true", help="with --history: push the page and the result of a complete run to the public branch benchmarks")
    p.add_argument("--compile", action="append", default=[], metavar="NAME=FILE", help="also compile a program from anywhere, without running it")
    p = commands.add_parser("page", help="write the page of a history again")
    p.add_argument("history", type=Path)
    p = commands.add_parser("check", help="compare a result with the limits of baseline.json")
    p.add_argument("result", type=Path)
    p.add_argument("--baseline", type=Path, default=BASELINE)
    p.add_argument("--warn-only", action="store_true", help="exit 0 on a regression")
    p.add_argument("--update", action="store_true", help="take the measured numbers as the new baseline")
    args = parser.parse_args()
    if args.command == "run" and args.publish and (args.what or not args.history):
        parser.error("--publish needs --history and a run of all cases")
    if args.command == "list":
        print("\n".join(find_cases(args.what)))
        return 0
    if args.command == "page":
        print(page.write(args.history)[1])
        return 0
    return command_run(args) if args.command == "run" else command_check(args)


if __name__ == "__main__":
    # Ends like Ctrl-C, which deletes the temporary folders.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    sys.exit(main())
