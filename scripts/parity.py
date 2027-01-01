#!/usr/bin/env python3
"""Run Perry's program cases against Node and gate them on per-subject snapshots.

    parity.py run [SELECTOR ...] [--suite test-files|node-suite|all] [--filter S]
                  [--shard N/M] [--jobs N] [--mode fast|auto|web|web-legacy] [--update]
                  [--join-all | --alone] [--confirm-slow] [--report PATH]
                 [--unpinned-oracle]
    parity.py accept REPORT [REPORT ...] [--mode fast|auto|web|web-legacy] [--platform P]
    parity.py compare OLD_REPORT NEW_REPORT

Under tests/parity/<root>/ every .ts, .cts, .mts, .js, .mjs and .cjs program
outside a fixtures/ or node_modules/ directory is a case, whatever its name.
The extension selects Node's module mode; case ids omit TS-family suffixes and
retain the others. tests/fixtures/programs/ takes no new cases and keeps its
rule: top-level .ts, .cts, .mts and test_*.cjs.

A SELECTOR is a subject (`test-files`, or `<root>/<subject>` under tests/parity/
for a root in SUBJECT_ROOTS), a whole root, or a path to a case file or a
directory of cases. Every case is compiled, run, and
compared with Node on merged stdout+stderr and exit status after the `unified`
profile of scripts/test/parity_normalize.py.

In fast mode up to JOINED_CASES cases of node-suite/ share one program, and each runs
in a process of its own. A case that does not pass there runs again in its own program, and
only that verdict counts. `--join-all` joins the other folders too: the other cases in the program
take a language case off the fast road, so that is for a quick round only. `--alone`
gives every case its own program; CI and `--update` always run so.

`--mode web` compiles a page directory with `--target web` and runs its
generated perry-host.js under Node against the WASIP1 module (`web-runtime`
still names this mode).
`--mode web-legacy` compiles with `--target web-legacy` and runs the emitted
page under Node through scripts/test/parity_web_host.cjs; it links no native archive.

A subject's snapshot, tests/parity/snapshots/<platform>-<mode>/<subject>.json,
lists its cases that do not pass; an unlisted case must pass. The check runs
both ways over the cases this run executed. A crash is never a snapshot entry.

The report keeps what each compile and each run took. The end of a run names cases that use
more CPU time than Node, and compiles that take far longer than those of files of the same
size; `compare` names the cases that became slower between two reports. None of them changes
the exit code. A case is named only after three more runs with nothing beside it. They may add
CONFIRM_SHARE to the run; `--confirm-slow` lifts that limit.

Exit: 0 when the run matches its snapshots, 1 on divergence, 2 on harness error
(including a selection that ran no case).
"""

from __future__ import annotations

import argparse
import ctypes
import itertools
import json
import os
import platform as host
import re
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
from collections import defaultdict, deque
from concurrent.futures import FIRST_COMPLETED, ThreadPoolExecutor, wait
from contextlib import ExitStack, contextmanager
from datetime import date, datetime, timezone
from pathlib import Path
from statistics import median

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "test"))
from parity_normalize import normalize_parity_failure, normalize_unified_output  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
SCRIPTS = Path(__file__).resolve().parent
WINDOWS = os.name == "nt"
EXE = ".exe" if WINDOWS else ""

MODES = ("fast", "auto", "web", "web-legacy")
MODE_ALIASES = {"web-runtime": "web"}
STATUSES = ("pass", "parity_fail", "compile_fail", "crash", "node_fail", "skipped")
TRIAGE_FIELDS = ("issue", "added", "category", "reason")
# The run budget of a case without a `perry-test: run-timeout=<seconds>` header: cases share
# the machine with parallel compiles, and a slow-but-correct case must not read as a crash.
RUN_TIMEOUT = 30
COMPILE_TIMEOUT = 300
TOOLCHAIN_TIMEOUT = 900
JOINED_CASES = 25
# The analysis of some joined programs takes minutes, longer than their cases one by one.
JOINED_COMPILE_TIMEOUT = 60
# The builds of failed cases kept on disk for their second run, about 10 MB each.
HELD_BUILDS = 200
MAX_OUTPUT_LINES = 50000

# Limits of the lists of slow cases: a ratio, and seconds of CPU time. Both must be passed.
# Node starts with 0.06 s and Perry with 0.01 s, so a case may cost Perry 0.1 s more and stay hidden.
SLOWER_THAN_NODE = 1.2, 0.05
# Of 1700 node-suite cases the usual spread among 20 files of the same size ends below these.
SLOW_COMPILE = 3, 2
# The same binary in two runs of 1700 cases, at a load of 40, stays below the first pair in every case.
SLOWER_RUN, SLOWER_COMPILE = (1.5, 0.1), (1.5, 1)
CONFIRM_SHARE = 0.05
NAMED = 10

EXT_ROUTED = re.compile(
    r"""(from|import|require\()\s*\(?["'](node:)?(http|https|http2|net|ws|zlib|events)["']""")
WASM = re.compile(r"WebAssembly|\.wasm\b")
# Port binding, process spawning and timer ordering can be corrupted by sharing
# the machine, so a case of these with an unexpected verdict runs again after the
# pool drains, beside a few others at most.
SERIAL_MODULES = (
    "http", "http2", "https", "net", "dgram", "tls", "cluster", "dns", "async_hooks",
    "child_process", "worker_threads", "inspector", "inspector-promises",
    "repl", "timers", "fetch", "ws",
)
SERIAL_IMPORT = re.compile(
    r"""(from|import|require\()\s*\(?["'](node:)?(%s)(/[\w/]+)?["']""" % "|".join(SERIAL_MODULES))


# `port: 18993`, `PORT = Number(argv[2] || "18993")`, `listen(18993`, `127.0.0.1:18993`.
# A port under another name (`const P = 18993; listen(P)`) is not seen.
# The ports of COMPANIONS count too: those servers answer one client at a time.
FIXED_PORT = re.compile(
    r"""(?i)(?:port\w*["']?\s*[:=][^;,\n]*?|\b(?:listen|bind|connect|createConnection)\(\s*"""
    r"""|(?:\d|\]|localhost):)\b(\d{4,5})\b""")


def runs_serially(cid: str, text: str) -> bool:
    if cid.startswith("node-suite/"):
        return subject_of(cid).split("/")[-1] in SERIAL_MODULES or bool(SERIAL_IMPORT.search(text))
    return bool(SERIAL_IMPORT.search(text))


# These work otherwise in a file that the entry imports. What a case does to its process is not
# among them: every case has one of its own.
OWN_PROGRAM = re.compile(
    r"\brequire\s*[(.]|\bmodule\.exports|\bexports\.|__filename|__dirname|createRequire"
    r"|import\.meta\b(?!\.(?:url|dirname|filename)\b)"
    r"|\bnew Worker\(|perry/thread"
    r"|\bargv\b|execPath|execArgv|mainModule|(?i:webassembly)|\bwasm\b|\bwasi\b"
    r"|uncaughtException|unhandledRejection|rejectionHandled|\beval\s*\(|\bFunction\(|\bimport\(")
_ANY = r"(?: as \w+\))?"  # The end of `(Math as any)`.
_MEMBER = r"(?:\.\w+\b|\[[^]\n]+\])"
_WRITE = r"\s*[-+*/|&?]{0,2}=[^=>]"
_NAMESPACE = (r"(?<![.\w])\(?(?:Object|Array|String|Number|Boolean|BigInt|Function|Promise|Map|Set|WeakMap|WeakSet"
              r"|Symbol|RegExp|Date|\w*Error|Math|JSON|Reflect|Proxy|Iterator|Buffer|console|process)\b" + _ANY)
# The whole-program analysis lets such a case change the code of every other one. A prototype or
# the global object may only be read, member by member: a program can write to it through any
# variable or parameter that holds it.
CHANGES_BUILTIN = re.compile(
    rf"(?:\.prototype|\bglobalThis)\b(?!{_ANY}{_MEMBER}(?!{_WRITE}))|\bgetPrototypeOf\(|__proto__"
    rf"|\bsyncBuiltinESMExports|\bdelete [^;\n]*(?:\.prototype|\bglobalThis)\b|\bdelete {_NAMESPACE}"
    rf"|\b(?:definePropert(?:y|ies)|setPrototypeOf|assign|deleteProperty)\(\s*{_NAMESPACE}(?! *\()"
    rf"|{_NAMESPACE}(?!\.exitCode\b){_MEMBER}{_WRITE}"
    rf"|\b(?:const|let|var) \w+(?:: \w+)? = {_NAMESPACE}\s*;")
OWN_PROGRAM_SUBJECTS = {
    "node-suite/async_hooks",  # Below `import()` the top level has another async id and trigger.
    "node-suite/module",  # Two source-map cases that fail alone pass in a shared program.
}
TOP_LEVEL_AWAIT = re.compile(r"^(?:await\b|for await\b|(?:export )?(?:const|let|var)\b.*=.*\bawait\b)", re.M)
WASM_CASE = re.compile(r"node-suite/[^/]+/.*(webassembly|wasm)")
COMMENT_LINE = re.compile(r"^\s*(?://|/?\*).*$", re.M)


def joined_with(root: Path, cid: str, path: Path) -> tuple | None:
    """Which cases can share a program with this one, or None: it needs its own."""
    text = path.read_text(encoding="utf-8", errors="replace")
    hdr, code = parse_headers(text), COMMENT_LINE.sub("", text)
    if (path.suffix not in (".ts", ".mts") or subject_of(cid) in OWN_PROGRAM_SUBJECTS
            or expected_for(root, cid)[1] or hdr["skip"] or hdr["rlimit"] or hdr["argv"]
            or hdr["compile_argv"] or hdr["env"] or FIXED_PORT.search(text)
            or WASM_CASE.match(cid) or OWN_PROGRAM.search(code) or CHANGES_BUILTIN.search(code)):
        return None
    # A package is compiled from source, so only its own cases share it.
    folder = subject_of(cid) if cid.startswith("npm/") else subject_of(cid).split("/")[0]
    # One top-level await gives every module of its program another initializer.
    return folder, bool(TOP_LEVEL_AWAIT.search(code))


def join_cases(root: Path, cases: list[tuple[str, Path]], join_all: bool) -> list[list[tuple[str, Path]]]:
    """The groups of cases that share a program; a case in none of them runs alone."""
    kinds = defaultdict(list)
    for cid, path in cases:
        if (join_all or cid.startswith("node-suite/")) and (kind := joined_with(root, cid, path)):
            kinds[kind].append((cid, path))
    groups = [kind[i:i + JOINED_CASES] for kind in kinds.values() for i in range(0, len(kind), JOINED_CASES)]
    # The compile of a program with a long file takes longest: nothing should wait for it at the end.
    return sorted((group for group in groups if len(group) > 1),
                  key=lambda group: -max(path.stat().st_size for _, path in group))


def auto_optimizes(hdr: dict, mode: str) -> bool:
    return mode == "auto" and "PERRY_NO_AUTO_OPTIMIZE" not in hdr["env"]


def compile_budget(text: str, auto: bool) -> int:
    # A compile that may build native toolchain artifacts (an auto-optimize
    # runtime rebuild, a wasm host) or that brings in a network client from
    # source takes minutes on hosted runners.
    if auto or EXT_ROUTED.search(text) or WASM.search(text):
        return TOOLCHAIN_TIMEOUT
    return COMPILE_TIMEOUT


# A case that names a port gets the server listening on it, started once per run.
COMPANIONS = {
    17891: ("test_net_echo_server.py", []),
    17892: ("test_net_upgrade_tls_server.py", ["--port", "17892"]),
}


class HarnessError(Exception):
    pass


# --- selection ---------------------------------------------------------------

# Directories under tests/parity/ whose second path level is a subject.
SUBJECT_ROOTS = ("node-suite", "language", "typescript", "perry", "npm")
NOT_CASES = {"fixtures", "node_modules"}


def suite_dirs(root: Path) -> tuple[Path, Path]:
    return root / "tests/fixtures/programs", root / "tests/parity" / "node-suite"


def subject_root(root: Path, path: Path) -> Path | None:
    return next((d for name in SUBJECT_ROOTS
                 if (d := root / "tests/parity" / name) == path or d in path.parents), None)


def is_case(root: Path, path: Path) -> bool:
    typescript = path.suffix in (".ts", ".cts", ".mts")
    if path.parent == suite_dirs(root)[0]:
        return typescript or (path.suffix == ".cjs" and path.name.startswith("test_"))
    if not typescript and path.suffix not in (".js", ".mjs", ".cjs"):
        return False
    base = subject_root(root, path)
    return base is not None and not NOT_CASES.intersection(path.relative_to(base).parts)


def case_id(root: Path, path: Path) -> str:
    base = subject_root(root, path)
    name = f"{base.name}/" + path.relative_to(base).as_posix() if base is not None else path.name
    return re.sub(r"\.(m|c)?ts$", "", name)


def subject_of(cid: str) -> str:
    parts = cid.split("/")
    return "/".join(parts[:2]) if parts[0] in SUBJECT_ROOTS else "test-files"


def discover(root: Path, target: Path) -> list[Path]:
    files = suite_dirs(root)[0]
    candidates = target.iterdir() if target == files else target.rglob("*")
    return [p for p in candidates if p.is_file() and is_case(root, p)]


def resolve(root: Path, selector: str) -> Path:
    if selector == "test-files":
        return suite_dirs(root)[0]
    if selector.split("/")[0] in SUBJECT_ROOTS:
        return root / "tests/parity" / selector
    return Path(selector).resolve()


def select(root: Path, selectors=(), suite="all", filters=(), shard=None) -> list[tuple[str, Path]]:
    root = root.resolve()
    files = suite_dirs(root)[0]
    if not selectors:
        selectors = [suite] if suite != "all" else [
            s for s in ("test-files", *SUBJECT_ROOTS)
            if s == "test-files" or (root / "tests/parity" / s).is_dir()]
    paths: set[Path] = set()
    for selector in selectors:
        target = resolve(root, selector)
        if target.is_dir() and (target == files or subject_root(root, target) is not None):
            paths.update(discover(root, target))
        elif target.is_file() and is_case(root, target):
            paths.add(target)
        else:
            raise HarnessError(f"selector {selector!r} names no case or subject")
    picked = []
    for path in sorted(paths):
        cid = case_id(root, path)
        name = re.sub(r"\.(m|c)?ts$", "", path.name)
        if all(f in name or f in cid for f in filters):
            picked.append((cid, path))
    if shard:
        index, total = shard
        picked = picked[index - 1::total]
    return picked


# --- one case ----------------------------------------------------------------

GC_ENVS = ("stress", "verify")


def gc_env(name: str | None) -> dict:
    """The switches of a `parity-gc:` header, from `scripts/gc/<name>.env`.

    `stress` is the one list every test shares. `verify` is for tests of the remembered list: it
    checks the list itself, where a dead parent does no harm that a stress run would see.
    """
    if name is None:
        return {}
    if name not in GC_ENVS:
        raise HarnessError(f"unknown parity-gc header: {name}")
    lines = (SCRIPTS / f"gc/{name}.env").read_text(encoding="utf-8").split()
    return dict(line.split("=", 1) for line in lines)


def parse_headers(text: str) -> dict:
    def first(key):
        match = re.search(r"^[ \t]*//[ \t]*parity-%s:[ \t]*(.*)$" % key, text, re.M)
        return match.group(1).strip() if match else None

    timeout = re.search(r"^[ \t]*//[ \t]*perry-test:.*\brun-timeout=(\d+)", text, re.M)
    env = gc_env(first("gc")) | dict(token.split("=", 1) for token in (first("env") or "").split())
    return {
        "argv": (first("argv") or "").split(),
        "node_argv": (first("node-argv") or "").split(),
        "compile_argv": (first("compile-argv") or "").split(),
        "env": env,
        "skip": first("skip"),
        "rlimit": first("rlimit-as-mb") is not None,
        "timeout": int(timeout.group(1)) if timeout else RUN_TIMEOUT,
    }


def expected_for(root: Path, cid: str) -> tuple[Path | None, int]:
    """Expected output and exit, looked up by case id."""
    def lookup(kind):
        path = root / "tests/parity" / kind / f"{cid}.txt"
        return path if path.is_file() else None

    output, code = lookup("expected"), lookup("expected-exit")
    if output is None:
        return None, 0
    return output, int(code.read_text(encoding="utf-8").strip()) if code else 0


def kill_job(pid_handle: int) -> tuple:
    """A Windows job that holds a process and what it starts from now on.

    `taskkill /T` cannot find the children of a process that has already ended. Windows
    also ends the job's processes when its last handle closes, so when the runner dies."""
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel32.CreateJobObjectW.restype = ctypes.c_void_p
    job = ctypes.c_void_p(kernel32.CreateJobObjectW(None, None))
    limits = ctypes.create_string_buffer(144)  # JOBOBJECT_EXTENDED_LIMIT_INFORMATION
    struct.pack_into("<I", limits, 16, 0x2000)  # LimitFlags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
    if not (job and kernel32.SetInformationJobObject(job, 9, limits, len(limits))
            and kernel32.AssignProcessToJobObject(job, ctypes.c_void_p(pid_handle))):
        # A process that has already ended cannot join, and has nothing to end.
        kernel32.CloseHandle(job)
        return kernel32, None
    return kernel32, job


def remove_tree(path: str, patience: float = 10) -> None:
    """Delete `path`. Windows refuses while an ended process still lets go of its files."""
    deadline = time.monotonic() + patience
    while os.path.exists(path):
        shutil.rmtree(path, ignore_errors=True)
        if time.monotonic() > deadline:
            break
        if os.path.exists(path):
            time.sleep(0.2)
    if os.path.exists(path):
        print(f"parity: could not delete {path}", file=sys.stderr)


def process_is_live(pid: int) -> bool:
    """False only when no process has this number."""
    if not WINDOWS:
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            return False
        except (PermissionError, OverflowError):
            pass
        return True
    # `os.kill(pid, 0)` sends Ctrl-C there.
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel32.OpenProcess.restype = ctypes.c_void_p
    handle = ctypes.c_void_p(kernel32.OpenProcess(0x1000, False, pid))  # PROCESS_QUERY_LIMITED_INFORMATION
    if not handle:
        return ctypes.get_last_error() != 87  # ERROR_INVALID_PARAMETER: no such process
    code = ctypes.c_uint32()
    known = kernel32.GetExitCodeProcess(handle, ctypes.byref(code))
    kernel32.CloseHandle(handle)
    return not known or code.value == 259  # STILL_ACTIVE


def own_temp_dir(prefix: str) -> str:
    """A new temporary folder `<prefix><pid>-…`. First deletes those of runs that were
    killed: such a run deletes nothing itself."""
    for path in Path(tempfile.gettempdir()).glob(f"{prefix}*-*"):
        pid = path.name[len(prefix):].split("-")[0]
        if pid.isdecimal() and not process_is_live(int(pid)):
            shutil.rmtree(path, ignore_errors=True)
    return tempfile.mkdtemp(prefix=f"{prefix}{os.getpid()}-")


@contextmanager
def scratch_dir():
    """The folder of one run: its builds, and the temporary folder of every program."""
    path = own_temp_dir("perry-parity-")
    try:
        yield path
    finally:
        remove_tree(path)


TEMP_NUMBERS = itertools.count()


def temp_env(path: Path) -> dict:
    """The variables that make `path`, emptied, the temporary folder of a program."""
    remove_tree(str(path))
    path.mkdir(exist_ok=True)
    return dict.fromkeys(("TMPDIR", "TEMP", "TMP"), str(path))


class Measured(subprocess.Popen):
    """Keeps what the system counted for the process and the children it waited for."""
    usage = None

    if not WINDOWS:
        def _try_wait(self, wait_flags):  # The one place where Popen reaps the process.
            try:
                pid, status, self.usage = os.wait4(self.pid, wait_flags)
                return pid, status
            except ChildProcessError:
                return self.pid, 0


class Exit(int):
    """An exit status with the seconds and the peak memory (MB) that the process took."""
    spent: dict = {}


def run(cmd, timeout, cwd, env, out_path, job: bool = False) -> Exit:
    """Exit status in shell form: 128+signal for a signal death, 124 on timeout."""
    with open(out_path, "wb") as out:
        kwargs = ({"creationflags": subprocess.CREATE_NEW_PROCESS_GROUP} if WINDOWS
                  else {"start_new_session": True})
        start = time.monotonic()
        proc = Measured(cmd, cwd=cwd, env=env, stdout=out, stderr=subprocess.STDOUT,
                        stdin=subprocess.DEVNULL, **kwargs)
        # Not for a compile: a job would also end a build server that it starts.
        kernel32, held = kill_job(int(proc._handle)) if WINDOWS and job else (None, None)
        try:
            code = proc.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            code = 124
        finally:
            wall = time.monotonic() - start
            # Reaps the whole group, also when the run is interrupted here: forked
            # workers outlive their parent otherwise.
            if held:
                kernel32.TerminateJobObject(held, 1)
                kernel32.CloseHandle(held)
            elif WINDOWS:
                subprocess.run(["taskkill.exe", "/PID", str(proc.pid), "/T", "/F"],
                               capture_output=True, check=False)
            else:
                try:
                    os.killpg(proc.pid, signal.SIGKILL)
                except (ProcessLookupError, PermissionError):
                    pass
            proc.wait()
    ended = Exit(128 - code if code < 0 else code)
    ended.spent = {"wall": round(wall, 3)}
    if proc.usage:  # Linux counts the memory of this runner too: a program never shows less than that.
        ended.spent["cpu"] = round(proc.usage.ru_utime + proc.usage.ru_stime, 3)
        ended.spent["mb"] = round(proc.usage.ru_maxrss / (1 << 20 if sys.platform == "darwin" else 1 << 10), 1)
    return ended


def note(ctx: dict, cid: str, what: str, ended: int) -> None:
    """Keep what `what` (compile, node, perry) took in the last run of the case."""
    joined = "run_env" in ctx
    if cid not in ctx["times"] or ctx["times"][cid].get("joined", False) != joined:
        ctx["times"][cid] = {"joined": True} if joined else {}
    ctx["times"][cid].update((f"{what}_{key}", value) for key, value in getattr(ended, "spent", {}).items())


def read_capped(path: Path) -> str:
    lines, total = [], 0
    with path.open("rb") as stream:
        for raw in stream:
            # An unterminated tail of NULs vanishes before the line count.
            if not raw.strip(b"\x00"):
                break
            total += 1
            if total <= MAX_OUTPUT_LINES:
                lines.append(raw.removesuffix(b"\n").decode("utf-8", "replace").replace("\x00", ""))
    if total > MAX_OUTPUT_LINES:
        lines.append(f"TRUNCATED at {MAX_OUTPUT_LINES} lines (total: {total})")
    return "\n".join(lines)


FORK_CAP_FAILED = "parity: the per-test fork cap could not be applied"


def abnormal(code: int) -> bool:
    return code == 124 or code > 128


# The process count to assume when nothing on the host can report the real one.
FALLBACK_PROCESS_COUNT = 1000
# Acquired once and never released: the first worker without `ps` says so.
PS_NOTICE = threading.Lock()


def count_without_ps() -> tuple[int, str]:
    """What RLIMIT_NPROC counts for this user, and its source, without starting a program."""
    uid = os.getuid()
    count, source = 0, ""
    if sys.platform == "darwin":
        source = "libproc"
        try:
            lib = ctypes.CDLL("/usr/lib/libproc.dylib")
        except OSError:
            pass
        else:
            ruid_only = 5  # PROC_RUID_ONLY in <sys/proc_info.h>
            # A null buffer asks for the size, which leaves room for new processes.
            pids = ctypes.create_string_buffer(max(1, lib.proc_listpids(ruid_only, uid, None, 0)))
            count = lib.proc_listpids(ruid_only, uid, pids, len(pids)) // ctypes.sizeof(ctypes.c_int)
    elif sys.platform.startswith("linux"):
        source = "/proc"
        for proc in Path("/proc").glob("[0-9]*"):
            try:
                status = (proc / "status").read_text(encoding="utf-8", errors="replace")
            except (FileNotFoundError, ProcessLookupError):
                continue  # It exited during the walk.
            except PermissionError:
                count = 0  # A partial count would set the cap below what already runs.
                break
            # The limit counts threads by real UID, the first of the four.
            if int(re.search(r"^Uid:\s+(\d+)", status, re.M).group(1)) == uid:
                count += int(re.search(r"^Threads:\s+(\d+)", status, re.M).group(1))
    if count > 0:
        return count, source
    return FALLBACK_PROCESS_COUNT, f"a fixed count of {FALLBACK_PROCESS_COUNT}"


def process_budget(jobs: int = 1) -> list[str]:
    """A per-test fork cap at the user's current process count + 50 per worker."""
    if WINDOWS:
        return []
    fmt = ["-L", "-o", "lwp="] if sys.platform.startswith("linux") else ["-o", "pid="]
    try:
        listed = subprocess.run(["ps", "-u", str(os.getuid()), *fmt], capture_output=True, text=True)
    except (PermissionError, FileNotFoundError) as exc:
        # A macOS sandbox never starts `ps`, because it is setuid.
        count, source = count_without_ps()
        if PS_NOTICE.acquire(blocking=False):
            print(f"parity: cannot run ps ({exc.strerror}); the fork cap uses {source}", file=sys.stderr)
    else:
        count = len([line for line in listed.stdout.splitlines() if line.strip()])
        if listed.returncode != 0 or count <= 0:
            raise HarnessError("cannot measure the current user process count")
    # bash, not sh: dash (Ubuntu's /bin/sh) has no `ulimit -u`.
    # The count includes every concurrent case, so headroom scales with workers.
    return ["bash", "-c", f'ulimit -u {count + 50 * max(1, jobs)} || '
            f'{{ echo "{FORK_CAP_FAILED}" >&2; exit 125; }}; exec "$@"', "_"]


def compile_case(ctx: dict, cid: str, path: Path, text: str, hdr: dict, source: Path,
                 compile_cmd: list[str], work: Path) -> tuple[list[str] | None, str, str]:
    """Compile into `work`; the program command on success, else None and the verdict."""
    root, mode = ctx["root"], ctx["mode"]
    # `work` is new for every case, so neither a cached link nor a cached build has an output to match.
    env = {**os.environ, "PERRY_NO_LINK_CACHE": "1", "PERRY_DISABLE_BUILD_CACHE": "1", **hdr["env"]}
    env.pop("PERRY_NO_AUTO_OPTIMIZE", None)
    if cid.startswith("node-suite/"):
        env["PERRY_ALLOW_UNIMPLEMENTED"] = "1"
    web = mode in ("web", "web-legacy")
    auto = auto_optimizes(hdr, mode)
    if not auto:
        env["PERRY_NO_AUTO_OPTIMIZE"] = "1"
        if not web:
            # A runtime rebuild and the web build need a temporary folder that outlives the
            # run: they start a build server there, and lock against other runs.
            env.update(dict.fromkeys(("TMPDIR", "TEMP", "TMP"), str(ctx["scratch"])))
    flags, target = [*hdr["compile_argv"]], ["--target", mode] if web else []
    budget = ctx.get("compile_budget") or compile_budget(text, auto)
    if mode == "web":
        flags.append("--no-cache")
        output = work / "page"
        program = [ctx["node"], str(output / "perry-host.js")]
    elif mode == "web-legacy":
        output = work / "case.html"
        program = [ctx["node"], str(SCRIPTS / "test/parity_web_host.cjs"), str(output)]
    else:
        if WASM_CASE.match(cid):
            flags.append("--enable-wasm-runtime")
        output = work / f"case{EXE}"
        program = [str(output)]
    compile_line = [ctx["perry"], *compile_cmd, *flags, str(source), *target, "-o", str(output)]
    code = run(compile_line, budget, root, env, work / "compile")
    note(ctx, cid, "compile", code)
    if code != 0:
        diagnostics = read_capped(work / "compile")
        if not web and "perry-jsruntime" in diagnostics:
            compile_line.insert(-3, "--enable-js-runtime")
            code = run(compile_line, budget, root, env, work / "compile")
            note(ctx, cid, "compile", code)
            if code != 0:
                diagnostics = read_capped(work / "compile")
    if code != 0:
        tail = "".join(f"\n       {line}" for line in diagnostics.splitlines()[-3:])
        # A compiler that dies or hangs is a crash, which no snapshot accepts.
        if abnormal(code):
            return None, "crash", f"compiler exit {code}" + tail
        return None, "compile_fail", "compile error" + tail
    return program, "", ""


def precompile(ctx: dict, cid: str, path: Path) -> tuple | None:
    """Compile a case ahead of its run; `run_case` takes the result as `built`."""
    text = path.read_text(encoding="utf-8", errors="replace")
    hdr = parse_headers(text)
    if hdr["skip"]:
        return None
    work = Path(tempfile.mkdtemp(dir=ctx["scratch"]))
    compile_cmd = ["compile"] if path.suffix in (".js", ".mjs", ".cjs") else []
    return work, path, compile_case(ctx, cid, path, text, hdr, path, compile_cmd, work)


def run_shared(ctx: dict, cid: str, path: Path) -> tuple[tuple[str, str], tuple | None]:
    """The verdict beside other cases, and the build, which the caller owns."""
    built = precompile(ctx, cid, path)
    return run_apart(ctx, cid, path, built, keep=True), built


def run_apart(ctx: dict, cid: str, path: Path, built: tuple | None = None,
              keep: bool = False) -> tuple[str, str]:
    """`run_case`, never beside a case on the same fixed port: a client could
    reach the server of the other one and still pass."""
    locks = ctx["ports"][cid]
    if locks and not built:  # A long compile must not hold the port.
        built = precompile(ctx, cid, path)
    with ExitStack() as held:
        for lock in locks:
            held.enter_context(lock)
        return run_case(ctx, cid, path, built, keep)


def joined_specifier(path: Path, work: Path) -> str:
    if not WINDOWS:
        return path.as_posix()
    # `import("C:/case.ts")` names a URL with the scheme `c:`, in Node too.
    return Path(os.path.relpath(path.resolve(), work.resolve())).as_posix()


def compile_joined(ctx: dict, group: list[tuple[str, Path]], work: Path) -> tuple[list[str] | None, str, str]:
    """One program in `work` that runs the case of `group` with the number in PARITY_CASE."""
    entry = work / "entry.mts"
    imports = "".join(f'  case "{i}": import({json.dumps(joined_specifier(path, work))}); break;\n'
                      for i, (_, path) in enumerate(group))
    entry.write_text(f"switch (process.env.PARITY_CASE) {{\n{imports}}}\n", encoding="utf-8", newline="\n")
    return compile_case({**ctx, "compile_budget": JOINED_COMPILE_TIMEOUT}, group[0][0].split("/")[0] + "/joined",
                        entry, "", parse_headers(""), entry, [], work)


def run_all(ctx: dict, groups: list[list[tuple[str, Path]]], single: deque, pool: ThreadPoolExecutor):
    """Yield `None, case, verdict` for every case in `groups`, each from a process of its own, and
    `call, case, result` for every `(call, case, path)` in `single`, which the caller can add to."""
    waiting, compiling, running, others = deque(groups), {}, {}, {}
    while waiting or compiling or running or single or others:
        # Bounds the programs kept on disk.
        while waiting and len(compiling) + len(running) < 2 * max(1, ctx["jobs"]):
            group, work = waiting.popleft(), Path(tempfile.mkdtemp(dir=ctx["scratch"]))
            compiling[pool.submit(compile_joined, ctx, group, work)] = group, work
        while single and not waiting and len(compiling) + len(running) + len(others) < 2 * max(1, ctx["jobs"]):
            call, cid, path = single.popleft()
            others[pool.submit(call, ctx, cid, path)] = call, cid
        for future in wait([*compiling, *running, *others], return_when=FIRST_COMPLETED).done:
            if future in others:
                yield *others.pop(future), future.result()
                continue
            if future in running:
                cid, work = running.pop(future)
                yield None, cid, future.result()
            else:
                group, work = compiling.pop(future)
                program, status, detail = future.result()
                for i, (cid, path) in enumerate(group):
                    if program is None:
                        yield None, cid, (status, f"the joined program: {detail}")
                    else:
                        built = Path(tempfile.mkdtemp(dir=work)), path, (program, "", "")
                        running[pool.submit(run_case, {**ctx, "run_env": {"PARITY_CASE": str(i)}},
                                            cid, path, built)] = cid, work
            if work not in (used for _, used in running.values()):
                shutil.rmtree(work, ignore_errors=True)


def run_case(ctx: dict, cid: str, path: Path, built: tuple | None = None,
             keep: bool = False) -> tuple[str, str]:
    root, mode = ctx["root"], ctx["mode"]
    text = path.read_text(encoding="utf-8", errors="replace")
    hdr = parse_headers(text)
    if hdr["skip"]:
        return "skipped", hdr["skip"]
    work = built[0] if built else Path(tempfile.mkdtemp(dir=ctx["scratch"]))
    temp = Path(ctx["scratch"]) / str(next(TEMP_NUMBERS))
    try:
        limits = [sys.executable, "-B", str(SCRIPTS / "test/parity_fixture_limits.py")]
        if hdr["rlimit"] and subprocess.run([*limits, "--print-limit", str(path)],
                                            capture_output=True).returncode != 0:
            raise HarnessError(f"{cid}: invalid parity-rlimit-as-mb header")
        base = dict(os.environ)
        node_env = {**base, "FORCE_COLOR": "0", "NO_COLOR": "1", "NODE_DISABLE_COLORS": "1"}
        source, compile_cmd = path, ["compile"] if path.suffix in (".js", ".mjs", ".cjs") else []
        # Directly in the run's folder: a socket path has room for 104 bytes on macOS.
        node_env.update(temp_env(temp))
        node_cmd = [ctx["node"], "--experimental-strip-types",
                    *(arg.replace("$TMPDIR", str(temp)) for arg in hdr["node_argv"])]
        node_exit = run([*node_cmd, str(source), *hdr["argv"]], hdr["timeout"], root, node_env,
                        work / "node", job=True)
        # A failed import-free globals script retries as CommonJS: the repo's
        # `"type": "module"` makes a plain `.ts` strict-mode ESM for both runtimes.
        if (node_exit != 0 and not abnormal(node_exit)
                and cid.startswith("node-suite/globals/") and path.suffix == ".ts"
                and not re.search(r"^\s*(import|export)[\s{]", text, re.M)):
            source, compile_cmd = work / f"{path.stem}.cts", ["compile"]
            shutil.copy(path, source)
            temp_env(temp)
            node_exit = run([*node_cmd, str(source), *hdr["argv"]], hdr["timeout"], root, node_env,
                            work / "node", job=True)
        expected, expected_exit = expected_for(root, cid)
        if not expected:
            note(ctx, cid, "node", node_exit)
        if abnormal(node_exit):
            return "node_fail", f"Node exit {node_exit}"
        node_out = read_capped(work / "node")

        # The ahead compile used the case file; a CommonJS retry compiles its copy.
        if built and built[1] == source:
            program, status, detail = built[2]
        else:
            program, status, detail = compile_case(ctx, cid, path, text, hdr, source, compile_cmd, work)
        if program is None:
            return status, detail

        run_env = {**base, "PERRY_STUB_DIAG": "off", **temp_env(temp), **hdr["env"],
                   **ctx.get("run_env", {})}
        if mode == "web" and not WINDOWS:
            # Without a grant the host keeps files in memory; cases read the tree.
            run_env.setdefault("PERRY_WEB_PREOPEN", f"{root}:{temp}:/tmp")
        prefix = process_budget(ctx["jobs"]) + ([*limits, str(path)] if hdr["rlimit"] else [])
        perry_exit = run([*prefix, *program, *hdr["argv"]], hdr["timeout"], root, run_env,
                         work / "perry", job=True)
        note(ctx, cid, "perry", perry_exit)
        perry_out = read_capped(work / "perry")
        if perry_exit == 125 and FORK_CAP_FAILED in perry_out:
            return "crash", FORK_CAP_FAILED
        if abnormal(perry_exit):
            last = perry_out.splitlines()[-1:] or [""]
            return "crash", f"Perry exit {perry_exit}; last line: {last[0]}"

        if expected:
            want, want_exit = normalize_unified_output(
                expected.read_text(encoding="utf-8", errors="replace")), expected_exit
            got = normalize_unified_output(perry_out)
        else:
            want, got, want_exit = (normalize_unified_output(node_out),
                                    normalize_unified_output(perry_out), node_exit)
            if node_exit != 0:
                want, got = normalize_parity_failure(want), normalize_parity_failure(got)
        if perry_exit == want_exit and want == got:
            return "pass", ""
        first = next((f"want {a!r}, got {b!r}" for a, b in zip(want.split("\n"), got.split("\n"))
                      if a != b), f"want {len(want.splitlines())} lines, got {len(got.splitlines())}")
        return "parity_fail", f"exit want {want_exit} got {perry_exit}; {first}"
    finally:
        shutil.rmtree(temp, ignore_errors=True)
        if not keep:
            shutil.rmtree(work, ignore_errors=True)


# --- snapshots ---------------------------------------------------------------

def case_exists(root: Path, cid: str) -> bool:
    # `case_id` drops a `.ts`/`.cts`/`.mts` extension and keeps any other.
    base = root / "tests/parity" if cid.split("/")[0] in SUBJECT_ROOTS else suite_dirs(root)[0]
    paths = (base / f"{cid}{ext}" for ext in ("", ".ts", ".cts", ".mts"))
    return any(p.is_file() and is_case(root, p) and case_id(root, p) == cid for p in paths)


def snapshot_path(root: Path, plat: str, mode: str, subject: str) -> Path:
    return root / "tests/parity" / "snapshots" / f"{plat}-{mode}" / f"{subject}.json"


def load_snapshot(path: Path) -> dict:
    if not path.is_file():
        return {}
    tests = json.loads(path.read_text(encoding="utf-8")).get("tests", {})
    parked = sorted(cid for cid, entry in tests.items() if entry.get("status") == "crash")
    if parked:
        raise HarnessError(f"{path} accepts a crash, which a snapshot never may: {', '.join(parked)}")
    return tests


def write_snapshot(path: Path, tests: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    payload = {
        "_schema": ("Generated by scripts/parity.py; do not hand-edit statuses. Lists every case "
                    "of this subject that does not pass; an absent case must pass. Triage fields: "
                    + ", ".join(TRIAGE_FIELDS) + "."),
        "tests": dict(sorted(tests.items())),
    }
    path.write_text(json.dumps(payload, indent=2, ensure_ascii=False) + "\n",
                    encoding="utf-8", newline="\n")


def diff(results: dict, entries: dict) -> list[tuple[str, str, str, str]]:
    out = []
    for cid, actual in sorted(results.items()):
        expected = entries.get(cid, {}).get("status", "pass")
        if expected != actual:
            kind = ("regression" if expected == "pass"
                    else "improvement" if actual == "pass" else "changed")
            out.append((kind, cid, expected, actual))
    return out


def fold(results: dict, entries: dict, today: str, exists) -> tuple[dict, list[str]]:
    """Fold results in; a crash is returned instead of accepted."""
    merged, crashes = dict(entries), []
    for cid, status in sorted(results.items()):
        if status == "crash":
            crashes.append(cid)
        elif status == "pass":
            merged.pop(cid, None)
        else:
            previous = merged.get(cid, {})
            merged[cid] = {"status": status, "issue": previous.get("issue"),
                           "added": previous.get("added") or today,
                           "category": previous.get("category") or "untriaged",
                           "reason": previous.get("reason") or ""}
    return {cid: e for cid, e in merged.items() if exists(cid)}, crashes


def gate(root, results, plat, mode, update) -> int:
    by_subject = defaultdict(dict)
    for cid, status in results.items():
        by_subject[subject_of(cid)][cid] = status
    diverged = False
    for subject, subset in sorted(by_subject.items()):
        path = snapshot_path(root, plat, mode, subject)
        entries = load_snapshot(path)
        if update:
            folded, crashes = fold(subset, entries, date.today().isoformat(),
                                   lambda cid: case_exists(root, cid))
            if folded or path.exists():
                write_snapshot(path, folded)
            for cid in crashes:
                print(f"NOT ACCEPTED: {cid} crashed; a crash is a defect, never a snapshot entry",
                      file=sys.stderr)
            diverged |= bool(crashes)
            continue
        for kind, cid, expected, actual in diff(subset, entries):
            diverged = True
            print(f"{kind.upper()}: {cid}: {expected} -> {actual}", file=sys.stderr)
    return 1 if diverged else 0


def host_platform() -> str:
    plat = os.environ.get("PERRY_HOST_PLATFORM") or {
        "Windows": "windows", "Darwin": "macos", "Linux": "linux"}.get(host.system(), "other")
    if plat not in ("windows", "macos", "linux", "other"):
        raise HarnessError(f"invalid PERRY_HOST_PLATFORM {plat!r}")
    return plat


# --- commands ----------------------------------------------------------------

def check_oracle(root: Path, node: str) -> tuple[str, list[str]]:
    """The running Node version and every way the oracle differs from its pin."""
    pinned = (root / ".node-version").read_text(encoding="utf-8").strip()
    running = subprocess.run([node, "--version"], capture_output=True, text=True).stdout.strip()
    problems = []
    if running.lstrip("v") != pinned:
        problems.append(f"running Node {running or 'unknown'}, .node-version pins v{pinned}")
    if (root / "package.json").is_file() and subprocess.run(
            ["npm", "ls", "--depth=0", "--silent"], cwd=root, capture_output=True,
            shell=WINDOWS).returncode != 0:
        problems.append("root npm dependencies are missing or stale, so package imports fail in "
                        "Node (run: npm ci --ignore-scripts --no-audit --no-fund)")
    return running, problems


def check_toolchain(root: Path, mode: str, cases) -> tuple[str, Path]:
    perry = Path(os.environ.get("PERRY_BIN") or root / "target" / "release" / f"perry{EXE}")
    if not os.access(perry, os.X_OK):
        raise HarnessError(f"PERRY_BIN is not executable: {perry}. Build it with: "
                           "cargo build --release -p perry -p perry-runtime-static -p perry-stdlib-static")
    runtime = Path(os.environ.get("PERRY_RUNTIME_DIR") or perry.parent)
    os.environ["PERRY_RUNTIME_DIR"] = str(runtime)
    if mode == "fast":
        lib = (lambda stem: f"{stem}.lib") if WINDOWS else (lambda stem: f"lib{stem}.a")
        missing = [lib(s) for s in ("perry_runtime", "perry_stdlib") if not (runtime / lib(s)).is_file()]
        sidecar = runtime / (lib("perry_runtime") + ".gc-effects")
        if not missing and not sidecar.is_file():
            raise HarnessError(f"{sidecar} is missing; perry refuses every link without it. "
                               f"Run: scripts/gc_call_effects/sidecars.sh {runtime}")
        if missing:
            raise HarnessError(f"missing from {runtime}: {', '.join(missing)}. Build both with: "
                               "cargo build --release -p perry -p perry-runtime-static -p perry-stdlib-static")
    return str(perry), runtime


def plan_cases(cases, mode):
    """Keep the scheduling facts, not a copy of the entire corpus."""
    parallel, serial, warm, ports, companions = [], [], {}, {}, set()
    # Packages compiled from source take longest, so each lane starts with them.
    for cid, path in sorted(cases, key=lambda c: not c[0].startswith("npm/")):
        text = path.read_text(encoding="utf-8", errors="replace")
        lane = serial if runs_serially(cid, text) else parallel
        lane.append((cid, path))
        # A stable lock order prevents two cases with common ports deadlocking.
        ports[cid] = sorted(set(FIXED_PORT.findall(text)))
        for port in COMPANIONS:
            if port not in companions and re.search(r"\b%d\b" % port, text):
                companions.add(port)
        if mode == "auto" and (subject := subject_of(cid)) not in warm:
            hdr = parse_headers(text)
            if not hdr["skip"] and auto_optimizes(hdr, mode):
                warm[subject] = (cid, path)
    return parallel, serial, warm, ports, companions


def start_companions(root: Path, needed: set[int]) -> list[subprocess.Popen]:
    procs = []
    for port, (script, args) in COMPANIONS.items():
        if port not in needed:
            continue
        procs.append(subprocess.Popen([sys.executable, str(root / "tests/fixtures/programs" / script), *args],
                                      cwd=root))
        for _ in range(50):
            try:
                socket.create_connection(("127.0.0.1", port), timeout=0.2).close()
                break
            except OSError:
                time.sleep(0.1)
    return procs


def machine_load() -> float | None:
    return None if WINDOWS else round(os.getloadavg()[0], 1)


def write_report(path: Path, plat: str, ctx: dict, node: str, override: bool, results: dict) -> None:
    count = lambda status: sum(1 for s in results.values() if s == status)  # noqa: E731
    total = count("pass") + count("parity_fail") + count("crash")
    failures = lambda status: sorted(c for c, s in results.items() if s == status)  # noqa: E731
    report = {
        "generated_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "platform": plat, "mode": ctx["mode"], "node": node, "oracle_override": override,
        "jobs": ctx["jobs"], "load": [ctx["load"], machine_load()],
        "summary": {
            "parity_pass": count("pass"), "parity_fail": count("parity_fail"),
            "compile_fail": count("compile_fail"), "crash_fail": count("crash"),
            "node_fail": count("node_fail"), "skipped": count("skipped"), "total_run": total,
            "parity_percentage": round(100 * count("pass") / total, 1) if total else 0.0,
        },
        "failures": {"parity": failures("parity_fail"), "compile": failures("compile_fail"),
                     "crash": failures("crash")},
        # Seconds and MB. `joined` marks the times of a case in a shared program, which is other code.
        "results": [{"id": c, "status": s, **ctx["times"].get(c, {})} for c, s in sorted(results.items())],
    }
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8", newline="\n")


def exceeds(seconds: float, other: float, limits: tuple) -> bool:
    return seconds > limits[0] * other and seconds - other >= limits[1]


def print_slow(title: str, rows: list[tuple[float, float, str]], names: tuple[str, str]) -> None:
    """At most NAMED rows, the largest difference first."""
    if rows:
        print(f"\n{title}")
        for seconds, other, cid in sorted(rows, key=lambda r: r[1] - r[0])[:NAMED]:
            print(f"  {names[0]} {seconds:7.2f} s, {names[1]} {other:6.2f} s, "
                  f"{seconds / max(other, 0.001):5.1f}x  {cid}")
        if len(rows) > NAMED:
            print(f"  and {len(rows) - NAMED} more")


def slower_than_node(times: dict, results: dict) -> list[tuple[float, float, str]]:
    """Joined cases ran other code than alone, and a case that fails did other work than Node."""
    return [(t["perry_cpu"], t["node_cpu"], cid) for cid, t in times.items()
            if results.get(cid) == "pass" and not t.get("joined") and "perry_cpu" in t and "node_cpu" in t
            and exceeds(t["perry_cpu"], t["node_cpu"], SLOWER_THAN_NODE)]


def confirm_slow(ctx: dict, paths: dict, found: list, seconds: float, pool: ThreadPoolExecutor) -> tuple:
    """The rows that three runs with nothing beside them confirm, and those left out by `seconds`."""
    def cost(row):
        t = ctx["times"][row[2]]
        return 3 * (t["perry_wall"] + t["node_wall"]) + t["compile_wall"] / ctx["jobs"]

    chosen, left = [], []
    for row in sorted(sorted(found, key=lambda r: r[1] - r[0])[:NAMED * 3 // 2], key=cost):
        seconds -= cost(row)
        (chosen if seconds >= 0 else left).append(row)
    builds = list(pool.map(lambda row: precompile({**ctx, "times": {}}, row[2], paths[row[2]]), chosen))
    confirmed = []
    for (_, _, cid), built in zip(chosen, builds):
        runs = []
        for _ in range(3):
            own = {**ctx, "times": {}}
            if run_apart(own, cid, paths[cid], built, keep=True)[0] == "pass":
                runs.append(own["times"][cid])
        shutil.rmtree(built[0], ignore_errors=True)
        if len(runs) == 3:
            perry, node = (median(run[key] for run in runs) for key in ("perry_cpu", "node_cpu"))
            if exceeds(perry, node, SLOWER_THAN_NODE):
                confirmed.append((perry, node, cid))
    return confirmed, left


def slow_compiles(times: dict, paths: dict) -> list[tuple[float, float, str]]:
    """Compiles far above the median of the 20 files that are nearest in size."""
    sized = sorted((paths[cid].stat().st_size, cid, t["compile_cpu"]) for cid, t in times.items()
                   if cid in paths and not t.get("joined") and "compile_cpu" in t)
    rows = []
    for at, (_, cid, seconds) in enumerate(sized):
        first = max(0, min(at - 10, len(sized) - 21))
        near = [row[2] for row in sized[first:first + 21] if row[1] != cid]
        if len(near) == 20 and exceeds(seconds, median(near), SLOW_COMPILE):
            rows.append((seconds, median(near), cid))
    return rows


class CasePool(ThreadPoolExecutor):
    def __exit__(self, *exc):
        self.shutdown(cancel_futures=True)  # An interrupted run starts no queued case.


def cmd_run(args, root: Path) -> int:
    shard = None
    if args.shard:
        match = re.fullmatch(r"(\d+)/(\d+)", args.shard)
        if not match or not 1 <= int(match.group(1)) <= int(match.group(2)):
            raise HarnessError(f"invalid --shard {args.shard!r} (want N/M, 1 <= N <= M)")
        shard = (int(match.group(1)), int(match.group(2)))
    cases = select(root, args.selectors, args.suite, args.filter or [], shard)
    if not cases:
        raise HarnessError("the selection matched no case; a gate whose subject never ran cannot pass")
    plat, node = host_platform(), os.environ.get("NODE_BIN", "node")
    version, problems = check_oracle(root, node)
    if problems and not args.unpinned_oracle:
        raise HarnessError("the Node oracle is not the pinned one: " + "; ".join(problems)
                           + ". Output is compared byte for byte; pass --unpinned-oracle to explore.")
    if args.join_all and args.mode != "fast":
        raise HarnessError("--join-all needs --mode fast: auto mode builds a runtime for each program")
    perry, _ = check_toolchain(root, args.mode, cases)
    ctx = {"root": root, "mode": args.mode, "perry": perry, "node": node, "jobs": args.jobs, "times": {},
           "load": machine_load()}
    parallel, serial, warm, ports, needed = plan_cases(cases, args.mode)
    # A case of the serial lane shares the machine first. The verdict its snapshot
    # expects stands; any other one may be a neighbour's doing, so it runs again later.
    snapshots = {subject: load_snapshot(snapshot_path(root, plat, args.mode, subject))
                 for subject in {subject_of(cid) for cid, _ in cases}}
    expected = {cid: snapshots[subject_of(cid)].get(cid, {}).get("status", "pass")
                for cid, _ in serial}
    locks = {port: threading.Lock() for named in ports.values() for port in named}
    ctx["ports"] = {cid: [locks[port] for port in named] for cid, named in ports.items()}
    # A joined program reaches its cases by a relative path, which no other drive has.
    one_drive = Path(tempfile.gettempdir()).resolve().drive.lower() == root.resolve().drive.lower()
    # A baseline is written from programs of one case only, and a known failure needs its own.
    groups = [] if args.alone or args.update or args.mode != "fast" or not one_drive else join_cases(
        root, [c for c in cases if c[0] not in snapshots[subject_of(c[0])]], args.join_all)
    disturbed = {}
    repeated, held = {}, {}
    # Batches bound the compiled binaries kept on disk while the lane drains.
    batch = 4 * max(1, args.jobs)
    few = max(1, args.jobs // 3)
    results, done = {}, 0
    slow = unconfirmed = ()
    start_of_run = time.monotonic()

    def record(cid, status, detail):
        nonlocal done
        done += 1
        results[cid] = status
        print(f"[{done}/{len(cases)}] {status.upper():12} {cid}" + (f" ({detail})" if detail else ""),
              flush=True)

    def record_shared(cid, result):
        (status, detail), built = result
        if status in ("skipped", "node_fail", expected[cid]):  # Node's failure says nothing of Perry.
            record(cid, status, detail)
        else:
            repeated[cid] = status, detail
        # A failed compile is repeated too: the machine may have run out of memory or time.
        if cid in repeated and built and built[2][0] and len(held) < HELD_BUILDS:
            held[cid] = built
        elif built:
            shutil.rmtree(built[0], ignore_errors=True)

    companions = start_companions(root, needed)
    try:
        # Leaving the directory removes the builds a failed or interrupted run still holds.
        with scratch_dir() as scratch, \
                CasePool(max_workers=args.jobs) as pool, CasePool(max_workers=few) as quiet:
            ctx["scratch"] = scratch
            # Concurrent first compiles can rebuild the same feature-stripped runtime.
            # Warm it with a real case before the pool starts, keeping its verdict.
            for cid, path in warm.values():
                if cid in expected:
                    record_shared(cid, run_shared(ctx, cid, path))
                else:
                    record(cid, *run_apart(ctx, cid, path))
            joined = {cid for group in groups for cid, _ in group}
            calls = {cid: (run_apart, cid, path) for cid, path in parallel}
            calls.update((cid, (run_shared, cid, path)) for cid, path in serial)
            single = deque(call for cid, call in calls.items()
                           if cid not in joined and cid not in results and cid not in repeated)
            for call, cid, result in run_all(ctx, groups, single, pool):
                if call is run_shared:
                    record_shared(cid, result)
                elif call or result[0] in ("pass", "node_fail"):
                    record(cid, *result)
                else:
                    disturbed[cid] = result
                    # First: the case that made its joined program slow to compile is among these.
                    single.appendleft(calls[cid])
            # Held builds go first, so they and a batch's new ones stay within one batch.
            serial = sorted((c for c in serial if c[0] not in results), key=lambda c: c[0] not in held)
            # A whole batch compiles before any of its cases runs, so a serial
            # run never shares the machine with a compile.
            for start in range(0, len(serial), batch):
                chunk = serial[start:start + batch]
                ahead = {cid: pool.submit(precompile, ctx, cid, path)
                         for cid, path in chunk if cid not in held}
                wait(ahead.values())
                builds = {cid: held.get(cid) or ahead[cid].result() for cid, _ in chunk}
                # A few cases leave the machine quiet. One that fails there as it did in the crowd has
                # its verdict; one that fails in another way runs with nothing beside it.
                again = {cid: quiet.submit(run_apart, ctx, cid, path, builds[cid], few > 1)
                         for cid, path in chunk}
                wait(again.values())
                for cid, path in chunk:
                    result = again[cid].result()
                    if few > 1 and result[0] not in ("node_fail", expected[cid]) and result != repeated[cid]:
                        result = run_case(ctx, cid, path, builds[cid])
                    shutil.rmtree(builds[cid][0], ignore_errors=True)
                    record(cid, *result)
            if args.mode in ("fast", "auto"):  # On the web Perry's program runs inside Node.
                found = slower_than_node(ctx["times"], results)
                limit = float("inf") if args.confirm_slow else CONFIRM_SHARE * (time.monotonic() - start_of_run)
                try:
                    slow, unconfirmed = confirm_slow(ctx, dict(cases), found, limit, pool)
                except (HarnessError, OSError) as exc:
                    print(f"parity: the slow cases were not run again: {exc}", file=sys.stderr)
    finally:
        for proc in companions:
            proc.kill()
            proc.wait()

    write_report(Path(args.report), plat, ctx, version, bool(problems), results)
    crashes = sorted(c for c, s in results.items() if s == "crash")
    if crashes:
        print("\nCRASHED (signal death or timeout; never accepted into a snapshot):", file=sys.stderr)
        for cid in crashes:
            print(f"  - {cid}", file=sys.stderr)
    counts = {s: sum(1 for v in results.values() if v == s) for s in STATUSES}
    if groups:
        rescued = [f"\n  - {cid}: {status} ({detail})" for cid, (status, detail) in sorted(disturbed.items())
                   if results[cid] == "pass"]
        print(f"\n{sum(map(len, groups))} cases ran in {len(groups)} joined programs, {len(disturbed)} of them "
              f"ran again alone, {len(rescued)} of those passed only then" + "".join(rescued))
    if repeated:
        rescued = [f"\n  - {cid}: {status} beside other cases ({detail})"
                   for cid, (status, detail) in sorted(repeated.items())
                   if status != "pass" and results[cid] == "pass"]
        print(f"\n{len(repeated)} cases ran again alone, {len(rescued)} of them passed only then"
              + "".join(rescued))
    print_slow("Slower than Node (CPU time, median of three runs with nothing beside them):", slow,
               ("Perry", "Node"))
    print_slow("Slower than Node in one run beside other cases; --confirm-slow runs them again:", unconfirmed,
               ("Perry", "Node"))
    print_slow("Slow to compile (CPU time, against the 20 files nearest in size):",
               slow_compiles(ctx["times"], dict(cases)), ("compile", "others"))
    print("\n" + ", ".join(f"{s}={n}" for s, n in counts.items() if n))
    code = gate(root, results, plat, args.mode, args.update)
    print("snapshot " + ("updated" if args.update else "matches" if code == 0 else "DIVERGES")
          + f" ({plat}-{args.mode}, {len(results)} cases)")
    return code


def cmd_accept(args, root: Path) -> int:
    merged, plats, modes = {}, set(), set()
    for path in args.reports:
        data = json.loads(Path(path).read_text(encoding="utf-8"))
        if data.get("oracle_override"):
            raise HarnessError(f"{path} was produced with --unpinned-oracle; it cannot be a baseline")
        plats.add(args.platform or data.get("platform"))
        modes.add(args.mode or MODE_ALIASES.get(data.get("mode"), data.get("mode")))
        for entry in data.get("results") or []:
            cid, status = entry.get("id"), entry.get("status")
            if not cid or status not in STATUSES:
                raise HarnessError(f"{path}: malformed result {entry!r}")
            if merged.setdefault(cid, status) != status:
                raise HarnessError(f"{cid} is {merged[cid]} in one report and {status} in {path}")
    if len(plats) != 1 or None in plats or len(modes) != 1 or None in modes:
        raise HarnessError(f"reports must share one platform and mode (got {plats}, {modes}); "
                           "pass --platform/--mode")
    if not merged:
        raise HarnessError("the reports hold no results")
    return gate(root, merged, plats.pop(), modes.pop(), update=True)


def cmd_compare(args) -> int:
    reports = [json.loads(Path(path).read_text(encoding="utf-8")) for path in (args.old, args.new)]
    old, new = ({r["id"]: r for r in data["results"] if r["status"] == "pass" and not r.get("joined")}
                for data in reports)
    if len({(data["platform"], data["mode"]) for data in reports}) != 1:
        raise HarnessError("the reports are of different platforms or modes")
    compared = 0
    for key, what, limits in (("perry_cpu", "run", SLOWER_RUN), ("compile_cpu", "compile", SLOWER_COMPILE)):
        pairs = [(new[cid][key], old[cid][key], cid) for cid in sorted(old.keys() & new.keys())
                 if key in old[cid] and key in new[cid]]
        if not pairs:
            continue
        compared += len(pairs)
        # The load of the machine moves all cases alike, and so does a filled object cache.
        shift = median(after / max(before, 0.001) for after, before, _ in pairs)
        print(f"{what}: {len(pairs)} cases, the median case takes {shift:.2f} times what it took")
        if what == "compile" and not 1 / 1.5 < shift < 1.5:
            print("  not compared: one of the runs took its objects from the cache")
            continue
        print_slow(f"Slower {what} than before (CPU time, the old one times {shift:.2f}):",
                   [(after, before * shift, cid) for after, before, cid in pairs
                    if exceeds(after, before * shift, limits)], ("now", "before"))
    if not compared:
        raise HarnessError("the reports share no passing case with times")
    return 0


def main(argv=None, root: Path = ROOT) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = parser.add_subparsers(dest="command", required=True)
    run_p = sub.add_parser("run")
    run_p.add_argument("selectors", nargs="*")
    run_p.add_argument("--suite", choices=("test-files", "node-suite", "all"), default="all")
    run_p.add_argument("--filter", action="append")
    run_p.add_argument("--shard")
    run_p.add_argument("--jobs", type=int, default=os.cpu_count() or 1)
    run_p.add_argument("--mode", type=lambda m: MODE_ALIASES.get(m, m), choices=MODES, default="fast",
                       help="web runs the generated WASIP1 host under Node; web-legacy runs the legacy HTML host")
    run_p.add_argument("--update", action="store_true")
    joined = run_p.add_mutually_exclusive_group()
    joined.add_argument("--join-all", action="store_true",
                        help="join the cases of every folder, not only node-suite: a quick round, not a proof")
    joined.add_argument("--alone", action="store_true", help="give every case a program of its own, as CI does")
    run_p.add_argument("--confirm-slow", action="store_true",
                       help="run every case slower than Node three times more, however long that takes")
    run_p.add_argument("--report", default=str(root / "tests/parity" / "reports" / "latest.json"))
    run_p.add_argument("--unpinned-oracle", action="store_true")
    acc_p = sub.add_parser("accept")
    acc_p.add_argument("reports", nargs="+")
    acc_p.add_argument("--mode", type=lambda m: MODE_ALIASES.get(m, m), choices=MODES)
    acc_p.add_argument("--platform", choices=("windows", "macos", "linux", "other"))
    cmp_p = sub.add_parser("compare")
    cmp_p.add_argument("old")
    cmp_p.add_argument("new")
    args = parser.parse_args(argv)
    try:
        if args.command == "compare":
            return cmd_compare(args)
        return cmd_run(args, root) if args.command == "run" else cmd_accept(args, root)
    except (HarnessError, OSError, ValueError) as exc:
        print(f"parity: {exc}", file=sys.stderr)
        return 2


def stop_on_sigterm() -> None:
    """SIGTERM ends the run like Ctrl-C: running cases finish, their processes and builds go."""
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    if WINDOWS:  # The one that a program can send there.
        signal.signal(signal.SIGBREAK, lambda *_: sys.exit(143))


def end_children_with_this_run():
    """Windows: a job ends what a case left behind. `taskkill /T` does not find
    the child of a process that is already gone."""
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    handle = ctypes.c_void_p
    kernel32.CreateJobObjectW.restype = kernel32.GetCurrentProcess.restype = handle
    kernel32.SetInformationJobObject.argtypes = [handle, ctypes.c_int, handle, ctypes.c_uint32]
    kernel32.AssignProcessToJobObject.argtypes = [handle, handle]
    # JOBOBJECT_EXTENDED_LIMIT_INFORMATION with KILL_ON_JOB_CLOSE in its LimitFlags.
    limits = (ctypes.c_uint32 * 36)()
    limits[4] = 0x2000
    # The handle stays open, so the job closes when this process ends in any way.
    job = kernel32.CreateJobObjectW(None, None)
    if not (kernel32.SetInformationJobObject(job, 9, limits, ctypes.sizeof(limits))
            and kernel32.AssignProcessToJobObject(job, kernel32.GetCurrentProcess())):
        raise ctypes.WinError(ctypes.get_last_error())


if __name__ == "__main__":
    stop_on_sigterm()
    if WINDOWS:
        end_children_with_this_run()
        for stream in (sys.stdout, sys.stderr):  # A code page lacks some characters of a diff.
            stream.reconfigure(errors="backslashreplace")
    sys.exit(main())
