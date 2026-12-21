#!/usr/bin/env python3
"""Native gate runner: C and TypeScript kernels K1-K9, instructions and time per op.

Builds kernels.c with clang (Homebrew llvm@22 if present, else cc) and kernels.ts
with Perry, runs each kernel at two iteration counts and takes the difference,
so startup and setup cancel. Instructions retired is the blocking metric; the
best-of-9 wall time is secondary.

  run_gate.py                         measure every kernel, write results.json
  run_gate.py --kernels k2_seq_u32    measure a subset
  run_gate.py --gate [--max-ratio R]  also exit 1 if any kernel's instruction ratio exceeds R
  run_gate.py --self-test             check that a slowed C kernel fails the gate
                                      and an unmodified kernel passes against itself

Standard library only. Instruction counts come from `/usr/bin/time -l` on macOS
and `perf stat` on Linux.
"""
import argparse
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))
C_SRC = os.path.join(HERE, "kernels.c")
TS_SRC = os.path.join(HERE, "kernels.ts")
HOMEBREW_CLANG = "/opt/homebrew/opt/llvm@22/bin/clang"
REPS = 9
# The C side repeats this many times more iterations for kernels it finishes in
# well under a millisecond; otherwise process start-up noise swamps the time.
C_SCALE = {"k1_private": 4, "k1_shared": 4, "k2_seq_u32": 20, "k3_fnv64": 500,
           "k4_atomic_load": 100, "k5_row_field": 20, "k6_crc32c_page": 10, "k7_filter_sum": 20}

# name, iteration count n1 (the run uses n1 and 2*n1), and whether a
# TypeScript version exists. K8 needs n <= 2^20 and a multiple of 8.
KERNELS = [
    ("k1_private", 1000000, True),
    ("k1_shared", 1000000, True),
    ("k2_seq_u32", 5000000, True),
    ("k3_fnv64", 100000, True),
    ("k4_atomic_load", 500000, True),
    ("k5_row_field", 2000000, True),
    ("k6_crc32c_page", 2000, True),
    ("k7_filter_sum", 20000, True),
    ("k8_log_append", 200000, False),
    ("k9_btree", 200000, True),
]
UNSUPPORTED_TS = {
    "k8_log_append": (
        "Perry's Atomics.add is not atomic across parallelMap threads: summing the "
        "returned indexes of 8 x 125 calls gave 499500 (expected) in only 2 of 6 runs "
        "(others 497048, 399806, 476051, 497249), so the reserved slots collide"
    ),
}


def run(cmd, **kw):
    return subprocess.run(cmd, capture_output=True, text=True, check=False, **kw)


def find_cc():
    if os.path.exists(HOMEBREW_CLANG):
        return HOMEBREW_CLANG
    return shutil.which("cc")


def cpu_name():
    if platform.system() == "Darwin":
        out = run(["sysctl", "-n", "machdep.cpu.brand_string"]).stdout.strip()
        return out or platform.machine()
    try:
        with open("/proc/cpuinfo") as f:
            for line in f:
                if line.startswith("model name"):
                    return line.split(":", 1)[1].strip()
    except OSError:
        pass
    return platform.machine()


def c_flags():
    flags = ["-O2", "-pthread"]
    if platform.machine() in ("x86_64", "AMD64"):
        flags.append("-msse4.2")
    return flags


def build_c(out_path, extra=()):
    cc = find_cc()
    if cc is None:
        sys.exit("no C compiler found (need llvm@22 clang or cc)")
    cmd = [cc, *c_flags(), *extra, "-o", out_path, C_SRC]
    r = run(cmd)
    if r.returncode != 0:
        sys.exit("C build failed:\n" + r.stderr)
    return cmd


def perry_bin():
    env = os.environ.get("PERRY_BIN")
    if env:
        return env
    return os.path.join(REPO, "target", "perry-dev", "perry")


def build_ts(out_path):
    perry = perry_bin()
    if not os.path.exists(perry):
        sys.exit(f"perry not found at {perry}; set PERRY_BIN")
    cmd = [perry, "compile", TS_SRC, "-o", out_path]
    # Pin the runtime archives to the build being measured, next to perry.
    env = dict(os.environ, PERRY_RUNTIME_DIR=os.path.dirname(os.path.abspath(perry)))
    r = run(cmd, cwd=os.path.dirname(out_path), env=env)
    if r.returncode != 0 or not os.path.exists(out_path):
        sys.exit("Perry build failed:\n" + r.stdout[-2000:] + r.stderr[-2000:])


def perry_version():
    r = run([perry_bin(), "--version"])
    text = (r.stdout or r.stderr).strip()
    return text.splitlines()[0] if text else "unknown"


def measure_instructions(cmd):
    """Run cmd once and return (checksum_line, instructions retired)."""
    if platform.system() == "Darwin":
        r = run(["/usr/bin/time", "-l", *cmd])
        m = re.search(r"(\d+)\s+instructions retired", r.stderr)
    else:
        r = run(["perf", "stat", "-x,", "-e", "instructions", "--", *cmd])
        m = re.search(r"^(\d+),,instructions", r.stderr, re.M)
    if r.returncode != 0:
        sys.exit(f"{cmd[0]} failed ({r.returncode}): {r.stderr[-500:]}")
    if not m:
        sys.exit("no instruction count in output; is /usr/bin/time or perf available?")
    return r.stdout.strip(), int(m.group(1))


def best_time(cmd):
    best = float("inf")
    out = None
    for _ in range(REPS):
        t0 = time.perf_counter()
        r = run(cmd)
        dt = time.perf_counter() - t0
        if r.returncode != 0:
            sys.exit(f"{cmd[0]} failed: {r.stderr[-500:]}")
        out = r.stdout.strip()
        best = min(best, dt)
    return out, best


def measure_side(cmd_base, kernel, n1):
    """Per-op instructions and time for one implementation, by the two-count difference."""
    n2 = 2 * n1
    c1, i1 = measure_instructions(cmd_base + [kernel, str(n1)])
    c2, i2 = measure_instructions(cmd_base + [kernel, str(n2)])
    _, t1 = best_time(cmd_base + [kernel, str(n1)])
    _, t2 = best_time(cmd_base + [kernel, str(n2)])
    ops = n2 - n1
    if t2 <= t1:
        sys.exit(f"{kernel}: {ops} more iterations took no more time; raise its iteration count")
    return {
        "checksum_n1": c1,
        "checksum_n2": c2,
        "instructions_per_op": (i2 - i1) / ops,
        "ns_per_op": (t2 - t1) / ops * 1e9,
        "instructions_n1": i1,
        "instructions_n2": i2,
    }


def check_pair(kernel, c_cmd, ts, n1):
    """Both sides must print the same checksum at the TypeScript iteration counts."""
    for key, n in (("checksum_n1", n1), ("checksum_n2", 2 * n1)):
        c = run([*c_cmd, kernel, str(n)]).stdout.strip()
        if c != ts[key]:
            sys.exit(f"{kernel}: checksum mismatch: C {c!r} vs TS {ts[key]!r}")


def ratio(a, b):
    return a / b if b else float("inf")


def measure(args):
    work = tempfile.mkdtemp(prefix="native-gate-")
    c_bin = os.path.join(work, "kernels_c")
    c_cmd = build_c(c_bin)
    ts_bin = os.path.join(work, "kernels_ts")
    if any(ts for _, _, ts in KERNELS if ts):
        build_ts(ts_bin)
    results = {}
    for name, n1, ts_ok in KERNELS:
        if args.kernels and name not in args.kernels:
            continue
        c_n1 = n1 * C_SCALE.get(name, 1)
        c = measure_side([c_bin], name, c_n1)
        entry = {"n1": n1, "n2": 2 * n1, "c_n1": c_n1, "c_n2": 2 * c_n1, "c": c}
        if ts_ok:
            ts = measure_side([ts_bin], name, n1)
            check_pair(name, [c_bin], ts, n1)
            entry["ts"] = ts
            entry["ratio_instructions"] = ratio(ts["instructions_per_op"], c["instructions_per_op"])
            entry["ratio_time"] = ratio(ts["ns_per_op"], c["ns_per_op"])
        else:
            entry["ts"] = {"unsupported": UNSUPPORTED_TS.get(name, "no TypeScript version")}
        results[name] = entry
        print_row(name, entry)
    doc = {
        "perry_version": perry_version() if os.path.exists(perry_bin()) else None,
        "compiler": {"c": c_cmd[0], "c_version": run([c_cmd[0], "--version"]).stdout.splitlines()[0]},
        "c_flags": c_flags(),
        "perry_bin": os.path.basename(perry_bin()),
        "cpu": cpu_name(),
        "os": platform.platform(),
        "reps": REPS,
        "max_instruction_ratio": args.max_ratio,
        "kernels": results,
    }
    with open(args.json, "w") as f:
        json.dump(doc, f, indent=2)
    print(f"wrote {args.json}")
    return results


def print_row(name, e):
    c = e["c"]
    line = f"{name:16s} C {c['instructions_per_op']:10.1f} instr/op {c['ns_per_op']:10.2f} ns/op"
    if "ratio_instructions" in e:
        ts = e["ts"]
        line += (f" | TS {ts['instructions_per_op']:10.1f} instr/op {ts['ns_per_op']:10.2f} ns/op"
                 f" | ratio instr {e['ratio_instructions']:.2f} time {e['ratio_time']:.2f}")
    else:
        line += " | TS unsupported: " + e["ts"]["unsupported"]
    print(line, flush=True)


def gate_failures(results, max_ratio):
    return [
        f"{name}: instruction ratio {e['ratio_instructions']:.3f} > {max_ratio:.2f}"
        for name, e in results.items()
        if "ratio_instructions" in e and e["ratio_instructions"] > max_ratio
    ]


def self_test(args):
    """A slowed C kernel must fail the gate; an unmodified kernel against itself must pass."""
    work = tempfile.mkdtemp(prefix="native-gate-self-")
    base = os.path.join(work, "k_base")
    slow = os.path.join(work, "k_slow")
    build_c(base)
    build_c(slow, extra=["-DSELFTEST_SLOW=2"])
    n1 = 100000000
    a = measure_side([base], "k2_seq_u32", n1)
    b = measure_side([slow], "k2_seq_u32", n1)
    same = measure_side([base], "k2_seq_u32", n1)
    slow_ratio = ratio(b["instructions_per_op"], a["instructions_per_op"])
    same_ratio = ratio(same["instructions_per_op"], a["instructions_per_op"])
    # Go through the real gate, so a broken gate_failures breaks the self-test.
    slow_fails = bool(gate_failures({"slow": {"ratio_instructions": slow_ratio}}, args.max_ratio))
    same_passes = not gate_failures({"same": {"ratio_instructions": same_ratio}}, args.max_ratio)
    print(f"self-test: slowed C vs C instruction ratio {slow_ratio:.3f} (expect fail > {args.max_ratio:.2f}): "
          f"{'FAILS GATE as expected' if slow_fails else 'DID NOT FAIL: self-test broken'}")
    print(f"self-test: C vs itself instruction ratio {same_ratio:.3f} (expect pass): "
          f"{'PASSES' if same_passes else 'FAILED: self-test broken'}")
    return slow_fails and same_passes


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--kernels", type=lambda s: s.split(","), default=None,
                   help="comma-separated kernel names (default: all)")
    p.add_argument("--max-ratio", type=float, default=1.10,
                   help="instruction ratio limit for --gate (default 1.10)")
    p.add_argument("--gate", action="store_true", help="exit 1 if a kernel exceeds --max-ratio")
    p.add_argument("--json", default=os.path.join(HERE, "results.json"))
    p.add_argument("--self-test", action="store_true")
    args = p.parse_args()
    if args.self_test:
        sys.exit(0 if self_test(args) else 1)
    results = measure(args)
    if args.gate:
        fails = gate_failures(results, args.max_ratio)
        for f in fails:
            print("GATE FAIL " + f)
        print(f"gate: {len(fails)} failing kernel(s) of {len(results)}")
        sys.exit(1 if fails else 0)


if __name__ == "__main__":
    main()
