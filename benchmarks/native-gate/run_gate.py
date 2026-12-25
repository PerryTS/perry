#!/usr/bin/env python3
"""Native gate runner: C, TypeScript, native TypeScript and Rust kernels, instructions and time per op.

Builds kernels.c with clang (Homebrew llvm@23 or llvm@22 if present, else cc) and kernels.ts
with Perry, runs each kernel at two iteration counts and takes the difference,
so startup and setup cancel. Two limits block under --gate: instructions retired
per op and CPU time per op, each as Perry over C. Time is the best of N runs,
with the C and Perry runs interleaved so a burst of load from other processes
hits both sides; the load average is recorded beside every kernel. For the kernels
in native.ts, native TypeScript is held to the same limits against C and Rust.

  run_gate.py                         measure every kernel, write results.json
  run_gate.py --kernels k2_seq_u32    measure a subset
  run_gate.py --gate                  also exit 1 if a kernel exceeds --max-ratio
                                      (instructions) or --max-time-ratio (time), or
                                      beats C by more than either limit's margin
  run_gate.py --self-test             check that each limit fails on its own

Standard library only. Instruction counts come from `/usr/bin/time -l` on macOS
and `perf stat` on Linux.
"""
import argparse
import json
import os
import platform
import re
import resource
import shutil
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))
C_SRC = os.path.join(HERE, "kernels.c")
TS_SRC = os.path.join(HERE, "kernels.ts")
RUST_SRC = os.path.join(HERE, "kernels.rs")
NATIVE_SRC = ("native.ts", "native-main.ts")
MEMORY_PACKAGE = os.path.join(REPO, "packages", "perry-native")
# The LLVM Perry links first: a kernel's ratio should not measure two compilers'
# worth of optimizer changes.
HOMEBREW_CLANGS = ("/opt/homebrew/opt/llvm@23/bin/clang", "/opt/homebrew/opt/llvm@22/bin/clang")
REPS = 15
# Perry's start-up instruction count varies by about 20 million between runs. A
# Perry kernel whose two counts differ by less than ten times that is measuring
# start-up, so the run stops and asks for a higher count.
MIN_TS_INSTRUCTIONS = 200_000_000
# Passed to both sides on the command line, so neither compiler can fold it.
SEED = "12345"
# The C side repeats this many times more iterations for kernels it finishes in
# well under a millisecond; otherwise process start-up noise swamps the time.
C_SCALE = {"k1_private": 2, "k1_shared": 2, "k6_crc32c_page": 5}

# name, iteration count n1 (the run uses n1 and 2*n1), and whether a
# TypeScript version exists. K8 needs n <= 2^20 and a multiple of 8. Perry's
# start-up instruction count varies by about 20 million from run to run, so each
# TypeScript count gives a difference of at least about 400 million instructions.
# A kernel that got faster needs more iterations: K2, K3 and K5 ran 30 million,
# 0.6 million and 150 million instructions at their old counts, too close to that
# noise.
KERNELS = [
    ("k1_private", 2000000, True),
    ("k1_shared", 2000000, True),
    ("k2_seq_u32", 300000000, True),
    ("k3_fnv64", 100000000, True),
    ("k4_atomic_load", 100000000, True),
    ("k5_row_field", 100000000, True),
    ("k6_crc32c_page", 4000, True),
    ("k7_filter_sum", 400000, True),
    ("k8_log_append", 200000, False),
    ("k9_btree", 200000, True),
]
# Kernels with a native TypeScript version (native.ts) and one in Rust.
NATIVE = ("k1_private", "k2_seq_u32", "k3_fnv64", "k5_row_field", "k7_filter_sum", "k9_btree")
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
    for clang in HOMEBREW_CLANGS:
        if os.path.exists(clang):
            return clang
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
    # -O3 matches Perry's default optimisation level.
    flags = ["-O3", "-pthread"]
    if platform.machine() in ("x86_64", "AMD64"):
        flags.append("-msse4.2")
    return flags


def build_c(out_path, extra=()):
    cc = find_cc()
    if cc is None:
        sys.exit("no C compiler found (need llvm@23 or llvm@22 clang, or cc)")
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


def build_rust(out_path):
    cpu = "apple-m1" if platform.machine() == "arm64" else "native"
    cmd = ["rustc", "--edition=2021", "-Copt-level=3", f"-Ctarget-cpu={cpu}", "-o", out_path, RUST_SRC]
    r = run(cmd)
    if r.returncode != 0:
        sys.exit("Rust build failed:\n" + r.stderr)


def build_native(work, out_path):
    """native-main.ts, next to the memory package it imports."""
    for name in NATIVE_SRC:
        shutil.copy(os.path.join(HERE, name), work)
    shutil.copytree(MEMORY_PACKAGE, os.path.join(work, "node_modules", "@perryts", "native"),
                    ignore=shutil.ignore_patterns("node_modules"))
    build_ts(out_path, os.path.join(work, NATIVE_SRC[1]))


def build_ts(out_path, source=TS_SRC):
    perry = perry_bin()
    if not os.path.exists(perry):
        sys.exit(f"perry not found at {perry}; set PERRY_BIN")
    cmd = [perry, "compile", source, "-o", out_path]
    # Pin the runtime archives to the build being measured, next to perry.
    env = dict(os.environ, PERRY_RUNTIME_DIR=os.path.dirname(os.path.abspath(perry)))
    r = run(cmd, cwd=os.path.dirname(out_path), env=env)
    if r.returncode != 0 or not os.path.exists(out_path):
        sys.exit("Perry build failed:\n" + r.stdout[-2000:] + r.stderr[-2000:])


def perry_version():
    r = run([perry_bin(), "--version"])
    text = (r.stdout or r.stderr).strip()
    return text.splitlines()[0] if text else "unknown"


def load_avg():
    try:
        return [round(x, 2) for x in os.getloadavg()]
    except OSError:
        return None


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


def kernel_cmd(binary, kernel, n):
    return [binary, kernel, str(n), SEED]


def timed_run(cmd):
    """Run cmd; return (stdout, CPU seconds, wall seconds).

    CPU time is the child's user + system time: the growth of RUSAGE_CHILDREN
    across the run, exact because the runner has one child at a time. On a
    shared machine a process waits for a core more or less often from run to
    run, and wall time charges that wait to the kernel; CPU time does not.
    """
    before = resource.getrusage(resource.RUSAGE_CHILDREN)
    t0 = time.perf_counter()
    r = run(cmd)
    wall = time.perf_counter() - t0
    after = resource.getrusage(resource.RUSAGE_CHILDREN)
    if r.returncode != 0:
        sys.exit(f"{cmd[0]} failed ({r.returncode}): {r.stderr[-500:]}")
    cpu = (after.ru_utime - before.ru_utime) + (after.ru_stime - before.ru_stime)
    return r.stdout.strip(), cpu, wall


def measure_group(sides, kernel, reps=REPS):
    """Per-op instructions and time for several implementations of one kernel.

    sides maps a label to (binary, n1); each runs at n1 and 2*n1. Instructions
    come from one run per count. Time is the best CPU time (user + system) of
    `reps` runs per count, and the runs are interleaved: every round runs each
    side at both counts, with the order rotated each round, so load from other
    processes lands on every side rather than on whichever ran during a burst.
    The best wall time is recorded beside it but not gated.
    """
    labels = list(sides)
    load_before = load_avg()
    out = {}
    for label in labels:
        binary, n1 = sides[label]
        c1, i1 = measure_instructions(kernel_cmd(binary, kernel, n1))
        c2, i2 = measure_instructions(kernel_cmd(binary, kernel, 2 * n1))
        out[label] = {"checksum_n1": c1, "checksum_n2": c2,
                      "instructions_n1": i1, "instructions_n2": i2,
                      "best_cpu_s_n1": float("inf"), "best_cpu_s_n2": float("inf"),
                      "best_wall_s_n1": float("inf"), "best_wall_s_n2": float("inf")}
    jobs = [(label, k) for label in labels for k in (1, 2)]
    for rnd in range(reps):
        shift = rnd % len(jobs)
        for label, k in jobs[shift:] + jobs[:shift]:
            binary, n1 = sides[label]
            line, cpu, wall = timed_run(kernel_cmd(binary, kernel, k * n1))
            entry = out[label]
            if line != entry[f"checksum_n{k}"]:
                sys.exit(f"{kernel} {label}: output changed between runs: {line!r}")
            entry[f"best_cpu_s_n{k}"] = min(entry[f"best_cpu_s_n{k}"], cpu)
            entry[f"best_wall_s_n{k}"] = min(entry[f"best_wall_s_n{k}"], wall)
    for label in labels:
        _, n1 = sides[label]
        e = out[label]
        if e["best_cpu_s_n2"] <= e["best_cpu_s_n1"]:
            sys.exit(f"{kernel} {label}: {n1} more iterations took no more time; raise its iteration count")
        extra = e["instructions_n2"] - e["instructions_n1"]
        if label == "ts" and extra < MIN_TS_INSTRUCTIONS:
            sys.exit(f"{kernel} ts: {n1} more iterations ran only {extra} more instructions, "
                     "within start-up noise; raise its iteration count")
        e["instructions_per_op"] = extra / n1
        e["ns_per_op"] = (e["best_cpu_s_n2"] - e["best_cpu_s_n1"]) / n1 * 1e9
        e["wall_ns_per_op"] = (e["best_wall_s_n2"] - e["best_wall_s_n1"]) / n1 * 1e9
    load = {"before": load_before, "after": load_avg()}
    return out, load


def check_pair(kernel, c_cmd, ts, n1):
    """Both sides must print the same checksum at the TypeScript iteration counts."""
    for key, n in (("checksum_n1", n1), ("checksum_n2", 2 * n1)):
        c = run(kernel_cmd(c_cmd, kernel, n)).stdout.strip()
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
    native_bin = os.path.join(work, "kernels_native")
    rust_bin = os.path.join(work, "kernels_rust")
    if any(not args.kernels or name in args.kernels for name in NATIVE):
        build_native(work, native_bin)
        build_rust(rust_bin)
    results = {}
    load_start = load_avg()
    for name, n1, ts_ok in KERNELS:
        if args.kernels and name not in args.kernels:
            continue
        c_n1 = n1 * C_SCALE.get(name, 1)
        sides = {"c": (c_bin, c_n1)}
        if ts_ok:
            sides["ts"] = (ts_bin, n1)
        if name in NATIVE:
            sides["native"] = (native_bin, c_n1)
            sides["rust"] = (rust_bin, c_n1)
        got, load = measure_group(sides, name)
        entry = {"n1": n1, "n2": 2 * n1, "c_n1": c_n1, "c_n2": 2 * c_n1,
                 "loadavg": load, "c": got["c"]}
        if ts_ok:
            ts = got["ts"]
            check_pair(name, c_bin, ts, n1)
            entry["ts"] = ts
            entry["ratio_instructions"] = ratio(ts["instructions_per_op"], got["c"]["instructions_per_op"])
            entry["ratio_time"] = ratio(ts["ns_per_op"], got["c"]["ns_per_op"])
        else:
            entry["ts"] = {"unsupported": UNSUPPORTED_TS.get(name, "no TypeScript version")}
        if name in NATIVE:
            native = entry["native"] = got["native"]
            entry["rust"] = got["rust"]
            for other in ("c", "rust"):
                for key in ("checksum_n1", "checksum_n2"):
                    if got[other][key] != native[key]:
                        sys.exit(f"{name}: checksum mismatch: {other} {got[other][key]!r} vs native {native[key]!r}")
                entry[f"native_{other}_ratio_instructions"] = ratio(
                    native["instructions_per_op"], got[other]["instructions_per_op"])
                entry[f"native_{other}_ratio_time"] = ratio(native["ns_per_op"], got[other]["ns_per_op"])
        results[name] = entry
        print_row(name, entry)
    doc = {
        "perry_version": perry_version() if os.path.exists(perry_bin()) else None,
        "perry_build": args.perry_label,
        "compiler": {"c": c_cmd[0], "c_version": run([c_cmd[0], "--version"]).stdout.splitlines()[0]},
        "c_flags": c_flags(),
        "cpu": cpu_name(),
        "os": platform.platform(),
        "seed": SEED,
        "time_method": (f"best of {REPS} runs per count of the child's user+system CPU time "
                        "(RUSAGE_CHILDREN), C and Perry runs interleaved; ns_per_op is the difference "
                        "between the two counts over the extra iterations"),
        "reps": REPS,
        "machine_load": {"logical_cpus": os.cpu_count(), "loadavg_start": load_start,
                         "loadavg_end": load_avg()},
        "max_instruction_ratio": args.max_ratio,
        "max_time_ratio": args.max_time_ratio,
        "kernels": results,
    }
    with open(args.json, "w") as f:
        json.dump(doc, f, indent=2)
    print(f"wrote {args.json}")
    shutil.rmtree(work, ignore_errors=True)
    print(f"load average {load_start} -> {doc['machine_load']['loadavg_end']} on {os.cpu_count()} logical CPUs")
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
    if "native" in e:
        native, rust = e["native"], e["rust"]
        print(f"{'':16s} native {native['instructions_per_op']:.1f} instr/op {native['ns_per_op']:.2f} ns/op"
              f" | Rust {rust['instructions_per_op']:.1f} instr/op {rust['ns_per_op']:.2f} ns/op"
              f" | native/C instr {e['native_c_ratio_instructions']:.3f} time {e['native_c_ratio_time']:.3f}"
              f" | native/Rust instr {e['native_rust_ratio_instructions']:.3f} time {e['native_rust_ratio_time']:.3f}",
              flush=True)


def gate_failures(results, max_ratio, max_time_ratio):
    """Every limit a kernel breaks. Each check stands alone: any one fails the gate.

    A ratio below 1/limit means Perry beat C by more than the noise margin. That
    is a benchmark error until explained (usually one side knows something at
    compile time that the other does not), so it fails the gate too.
    """
    fails = []
    for name, e in results.items():
        if "ratio_instructions" not in e:
            continue
        for metric, r, limit in (("instruction", e["ratio_instructions"], max_ratio),
                                 ("time", e["ratio_time"], max_time_ratio)):
            if r > limit:
                fails.append(f"{name}: {metric} ratio {r:.3f} > {limit:.2f}")
            elif r < 1 / limit:
                fails.append(f"{name}: {metric} ratio {r:.3f} < {1 / limit:.3f}: faster than C, "
                             "a benchmark error until explained")
        if "native" not in e:
            continue
        for other in ("c", "rust"):
            for metric, key, limit in (("instruction", "instructions", max_ratio), ("time", "time", max_time_ratio)):
                r = e[f"native_{other}_ratio_{key}"]
                if r > limit:
                    fails.append(f"{name}: native against {other}: {metric} ratio {r:.3f} > {limit:.2f}")
    return fails


# Self-test cases: (case, reference, candidate, the checks that must trip).
# The reference stands in for C and the candidate for Perry.
SELF_TEST_CASES = [
    ("identical builds", "in_l1", "in_l1_again", set()),
    ("same instructions, slower", "in_l1", "in_l2", {"time ratio"}),
    ("more instructions, same time", "in_l2", "in_l2_extra", {"instruction ratio"}),
    ("faster than the reference", "in_l2", "in_l1", {"time ratio faster"}),
]
# label: (defines, n1). A 2^12-word (16 KB) span stays in L1 and a 2^16-word
# (256 KB) span spills to L2. A chase out to memory would inflate the instruction
# count with noise that grows with run time (interrupts on a loaded machine).
SELF_TEST_BUILDS = {
    "in_l1": (["-DSELFTEST_SPAN_BITS=12", "-DSELFTEST_EXTRA=0"], 20000000),
    "in_l2": (["-DSELFTEST_SPAN_BITS=16", "-DSELFTEST_EXTRA=0"], 20000000),
    "in_l2_extra": (["-DSELFTEST_SPAN_BITS=16", "-DSELFTEST_EXTRA=1"], 20000000),
}


def tripped(fails):
    found = set()
    for f in fails:
        metric = "instruction ratio" if ": instruction ratio" in f else "time ratio"
        found.add(metric + (" faster" if "faster than C" in f else ""))
    return found


def self_test(args):
    """Each limit must fail the gate on its own, and identical builds must pass."""
    work = tempfile.mkdtemp(prefix="native-gate-self-")
    sides = {}
    for label, (defs, n1) in SELF_TEST_BUILDS.items():
        path = os.path.join(work, label)
        build_c(path, extra=["-DSELFTEST", *defs])
        sides[label] = (path, n1)
    sides["in_l1_again"] = sides["in_l1"]
    got, load = measure_group(sides, "selftest")
    print(f"self-test: load average {load['before']} -> {load['after']}, {os.cpu_count()} logical CPUs")
    for label, e in got.items():
        print(f"self-test: {label:16s} {e['instructions_per_op']:6.2f} instr/op {e['ns_per_op']:7.3f} ns/op")
    ok = True
    for case, ref, cand, expect in SELF_TEST_CASES:
        r_i = ratio(got[cand]["instructions_per_op"], got[ref]["instructions_per_op"])
        r_t = ratio(got[cand]["ns_per_op"], got[ref]["ns_per_op"])
        # Go through the real gate, so a broken gate_failures breaks the self-test.
        fails = gate_failures({case: {"ratio_instructions": r_i, "ratio_time": r_t}},
                              args.max_ratio, args.max_time_ratio)
        seen = tripped(fails)
        good = seen == expect
        ok &= good
        print(f"self-test: {case}: instr ratio {r_i:.3f} time ratio {r_t:.3f}; "
              f"tripped {sorted(seen) or 'nothing'}, expected {sorted(expect) or 'nothing'}: "
              f"{'OK' if good else 'WRONG: self-test failed'}")
    shutil.rmtree(work, ignore_errors=True)
    return ok


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--kernels", type=lambda s: s.split(","), default=None,
                   help="comma-separated kernel names (default: all)")
    p.add_argument("--max-ratio", type=float, default=1.10,
                   help="instruction ratio limit for --gate (default 1.10)")
    p.add_argument("--max-time-ratio", type=float, default=1.25,
                   help="time ratio limit for --gate (default 1.25)")
    p.add_argument("--gate", action="store_true", help="exit 1 if a kernel breaks either limit")
    p.add_argument("--perry-label", default=None,
                   help="a fixed name for the Perry build, recorded in results.json (never a path)")
    p.add_argument("--json", default=os.path.join(HERE, "results.json"))
    p.add_argument("--self-test", action="store_true")
    args = p.parse_args()
    if args.self_test:
        sys.exit(0 if self_test(args) else 1)
    results = measure(args)
    if args.gate:
        fails = gate_failures(results, args.max_ratio, args.max_time_ratio)
        for f in fails:
            print("GATE FAIL " + f)
        failing = {f.split(":", 1)[0] for f in fails}
        print(f"gate: {len(fails)} failure(s) in {len(failing)} of {len(results)} kernels")
        sys.exit(1 if fails else 0)


if __name__ == "__main__":
    main()
