#!/usr/bin/env python3
"""Map a pull request's changed paths to the program cases it should run.

    test_owners.py [--base REF]              the cases this diff owns, for the auto-mode lane
    test_owners.py --compiler [--base REF]   the language folders, when the diff can move them
    test_owners.py --no-new-program-vs REF   fail when HEAD adds files to tests/fixtures/programs over REF
    test_owners.py --self-test

Selection reads folders, never file names. A changed case, or its expected
output, selects that case; a changed snapshot or helper file selects its subject;
a changed source path selects the subjects OWNERS gives it. A compiled source no row owns
(the compiler, the heap, the object model) selects COMPILER_ROOTS, which the
fast-mode `gap-suite` job runs. Everything else waits for the full pass.
Changed paths come from `git diff BASE...HEAD` with --base, else one per line on
stdin (CI pipes scripts/ci/ci_pr_files.py). See docs/src/testing/test-structure.md.
"""

from __future__ import annotations

import argparse
import fnmatch
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))

import parity  # noqa: E402

RT = "crates/perry-runtime/src/"
STD = "crates/perry-stdlib/src/"
TABLE = "crates/perry-codegen/src/lower_call/native_table/"
CG = "crates/perry-codegen/src/"
HIR = "crates/perry-hir/src/lower/expr_call/"

# The npm packages whose own addon the parity cases run.
ADDON_PACKAGES = ("npm/argon2", "npm/bcrypt", "npm/better-sqlite3", "npm/parcel-watcher", "npm/sharp")

# (fnmatch pattern, subjects). A bare name is a node-suite module. `*` crosses
# `/`. A path matching several rows selects the union.
OWNERS: list[tuple[str, tuple[str, ...]]] = [
    (RT + "async_hooks*", ("async_hooks",)),
    (RT + "async_hook_slots.rs", ("async_hooks",)),
    (RT + "async_context*", ("async_hooks",)),
    (RT + "async_local_storage.rs", ("async_hooks",)),
    (RT + "buffer/*", ("buffer",)),
    (RT + "child_process/*", ("child_process",)),
    (RT + "cluster*.rs", ("cluster",)),
    (RT + "builtins/console.rs", ("console",)),
    (RT + "object/native_module/constants*.rs", ("constants",)),
    (RT + "object/native_module/constant_getters.rs", (
        "assert", "async_hooks", "buffer", "constants", "crypto", "dns",
        "domain", "events", "fs", "fs-promises", "module", "net",
        "os", "path", "perf_hooks", "punycode", "querystring", "readline", "repl",
        "sqlite", "stream", "timers", "url", "util", "v8", "vm", "wasi", "worker_threads",
    )),
    ("crates/perry/src/commands/compile/collect_modules/feature_detect/native_constants.rs", ("constants", "fs", "os", "crypto", "module", "process")),
    (RT + "dgram*", ("dgram",)),
    (RT + "node_submodules/diagnostics*", ("diagnostics_channel",)),
    (RT + "dns*", ("dns",)),
    (RT + "event_target*", ("events",)),
    (RT + "event_target.rs", ("worker_threads",)),
    (RT + "event_target/prototype.rs", ("worker_threads",)),
    (RT + "event_target/broadcast_channel_tests.rs", ("worker_threads",)),
    (RT + "event_target/message_event*.rs", ("worker_threads",)),
    (RT + "event_target_hook_slots.rs", ("worker_threads",)),
    (RT + "event_emitter_error.rs", ("events",)),
    (RT + "fs/*", ("fs", "fs-promises")),
    (RT + "fs_hook_slots.rs", ("fs", "fs-promises")),
    (RT + "node_submodules/fs_promises*", ("fs-promises",)),
    (RT + "node_http2_constants.rs", ("http2",)),
    (RT + "node_inspector.rs", ("inspector", "inspector-promises")),
    (RT + "module_require*", ("module",)),
    (RT + "async_module*", ("module",)),
    (RT + "module_hooks.rs", ("module",)),
    (RT + "process/node_module*", ("module",)),
    (RT + "net_validate.rs", ("net",)),
    (RT + "os/*", ("os",)),
    (RT + "os.rs", ("os",)),
    (RT + "os_network.rs", ("os",)),
    (RT + "os_priority.rs", ("os",)),
    (RT + "os_hook_slots.rs", ("os",)),
    (RT + "path/*", ("path",)),
    (RT + "path.rs", ("path",)),
    (RT + "perf_*", ("perf_hooks",)),
    (RT + "process/*", ("process",)),
    (RT + "process.rs", ("process", "worker_threads", "child_process")),
    (RT + "process/environment*.rs", ("worker_threads", "child_process")),
    (RT + "process/env_misc.rs", ("worker_threads", "child_process")),
    (RT + "process/worker_restrictions.rs", ("worker_threads", "child_process")),
    (RT + "object/descriptors.rs", ("process", "worker_threads", "child_process")),
    (RT + "object/field_get_set/enumeration.rs", ("process", "worker_threads", "child_process")),
    (RT + "process_startup.rs", ("process",)),
    (RT + "punycode.rs", ("punycode",)),
    (RT + "readline_helpers.rs", ("readline",)),
    (RT + "node_repl.rs", ("repl",)),
    (RT + "node_sea.rs", ("sea",)),
    (RT + "node_stream*", ("stream",)),
    (RT + "node_submodules/stream_promises*", ("stream",)),
    (RT + "stream_hooks.rs", ("stream",)),
    (RT + "utf8_stream_decoder.rs", ("string_decoder",)),
    (RT + "node_test*", ("test",)),
    (RT + "node_submodules/test*", ("test",)),
    (RT + "timer/*", ("timers",)),
    (RT + "timer.rs", ("timers",)),
    (RT + "node_submodules/timers.rs", ("timers",)),
    (RT + "tls.rs", ("tls",)),
    (RT + "tls/*", ("tls",)),
    (RT + "node_submodules/trace_events.rs", ("trace_events",)),
    (RT + "tty*", ("tty",)),
    (RT + "pty/*", ("tty",)),
    (RT + "url/*", ("url",)),
    (RT + "url_hooks.rs", ("url",)),
    (RT + "util_*.rs", ("util", "sys")),
    (RT + "object/util_types.rs", ("util", "sys")),
    (RT + "object/assert.rs", ("assert",)),
    (RT + "v8.rs", ("v8",)),
    (RT + "node_v8*", ("v8",)),
    (RT + "node_vm*", ("vm",)),
    (RT + "wasi*", ("wasi",)),
    (RT + "messaging*", ("worker_threads",)),
    (RT + "clone_markers.rs", ("worker_threads",)),
    (RT + "object/native_module_dispatch/worker_environment.rs", ("worker_threads",)),
    (RT + "node_submodules/zlib.rs", ("zlib",)),
    (STD + "crypto*", ("crypto",)),
    (STD + "webcrypto*", ("crypto", "globals")),
    (STD + "domain.rs", ("domain",)),
    (STD + "events*", ("events",)),
    (STD + "fetch*", ("fetch",)),
    (STD + "querystring.rs", ("querystring",)),
    (STD + "readline/*", ("readline",)),
    (STD + "sqlite*", ("sqlite",)),
    (STD + "streams*", ("stream", "fetch", "globals")),
    (STD + "string_decoder.rs", ("string_decoder",)),
    (STD + "tls*", ("tls", "https")),
    (STD + "turnloop_tls_client.rs", ("tls", "https")),
    (STD + "vm.rs", ("vm",)),
    (STD + "worker_threads*", ("worker_threads",)),
    ("crates/perry-ext-http/*", ("http", "https", "http2")),
    ("crates/perry-ext-net/*", ("net", "tls")),
    ("crates/perry-ext-zlib/*", ("zlib",)),
    ("crates/perry-ext-ws/*", ("npm/ws",)),
    ("crates/perry/src/commands/compile/collect_modules/native_addon*", ADDON_PACKAGES),
    ("crates/perry/src/commands/compile/native_addon_*", ADDON_PACKAGES),
    (RT + "node_api_host/*", ADDON_PACKAGES),
    ("crates/perry-http-server/*", ("http",)),
    ("crates/perry-tls-session/*", ("fetch", "https", "tls")),
    (TABLE + "async_hooks.rs", ("async_hooks",)),
    (TABLE + "node_core/assert.rs", ("assert",)),
    (TABLE + "node_core/dgram_fs_os.rs", ("dgram", "fs", "os", "tty", "wasi")),
    (TABLE + "node_core/inspector_vm.rs", ("inspector", "inspector-promises", "vm")),
    (TABLE + "node_core/module_sea_tls_test.rs", ("module", "sea", "test", "tls")),
    (TABLE + "node_core/url_punycode_console.rs", ("url", "punycode", "console")),
    (TABLE + "node_core/util_buffer.rs", ("util", "sys", "buffer")),
    (TABLE + "node_core_util.rs", ("util", "sys")),
    (TABLE + "node_core_process.rs", ("process",)),
    (TABLE + "node_dns.rs", ("dns",)),
    (TABLE + "node_domain.rs", ("domain",)),
    (TABLE + "http_client.rs", ("http", "https")),
    (TABLE + "http_server.rs", ("http",)),
    (TABLE + "http_http2.rs", ("http2",)),
    (TABLE + "net_*.rs", ("net", "tls")),
    (TABLE + "tls_events.rs", ("tls",)),
    (TABLE + "databases.rs", ("sqlite",)),
    (CG + "lower_call/extern_timers.rs", ("timers",)),
    (CG + "expr/child_proc.rs", ("child_process",)),
    (CG + "expr/fs_await.rs", ("fs", "fs-promises")),
    (CG + "expr/calls/fs.rs", ("fs", "fs-promises")),
    (CG + "expr/url_*.rs", ("url",)),
    (CG + "expr/v8_interop.rs", ("v8",)),
    (CG + "expr/worker_new.rs", ("worker_threads",)),
    (CG + "expr/calls/crypto_*.rs", ("crypto",)),
    (HIR + "crypto.rs", ("crypto",)),
    (HIR + "stream.rs", ("stream",)),
    (HIR + "url_search_params.rs", ("url",)),
]


# What the compiler and the runtime core are judged by.
COMPILER_ROOTS = ("language", "typescript")
# Inputs of the program every case compiles to, helpers many subjects share, and the runner.
COMPILED = ("crates/*", "third_party/*", "Cargo.toml", "Cargo.lock", "rust-toolchain.toml",
            ".cargo/*", "scripts/parity.py", "scripts/test/parity_*", "tests/fixtures/programs/*")
# Paths under COMPILED that no program case links or runs.
NOT_COMPILED = (
    "*.md", "crates/*/tests/*", "crates/*/examples/*",
    "crates/perry-ui*", "crates/perry-ext-*", "crates/perry-codegen-*",
    "crates/perry-container-*", "crates/perry-doc-tests/*", "crates/perry-audio-miniaudio/*",
    "crates/perry-updater/*",
    "crates/perry-component-*", "crates/perry-wasi/*", "crates/perry-wit/*",
)


def matches(path: str, patterns: tuple[str, ...]) -> bool:
    return any(fnmatch.fnmatchcase(path, pattern) for pattern in patterns)


def owners(path: str) -> set[str]:
    return {m if "/" in m else f"node-suite/{m}"
            for pattern, modules in OWNERS if fnmatch.fnmatchcase(path, pattern) for m in modules}


def compiler_selectors(changed: list[str]) -> list[str]:
    """COMPILER_ROOTS when a changed path reaches every program and no subject owns it."""
    reached = any(matches(p, COMPILED) and not matches(p, NOT_COMPILED) and not owners(p)
                  for p in changed)
    return list(COMPILER_ROOTS) if reached else []


def selectors(root: Path, changed: list[str]) -> list[str]:
    picked: set[str] = set()
    cases: list[tuple[str, Path]] = []
    for rel in changed:
        path = root / rel
        if path.is_file() and parity.is_case(root, path):
            picked.add(rel)
        elif rel.startswith(("tests/parity/expected/", "tests/parity/expected-exit/")):
            key = (rel.removeprefix("tests/parity/expected/")
                   .removeprefix("tests/parity/expected-exit/").rsplit(".", 1)[0])
            cases = cases or parity.select(root)
            picked.update(path.relative_to(root).as_posix() for cid, path in cases
                          if key == cid)
        elif rel.startswith("tests/parity/snapshots/") and rel.endswith(".json"):
            _, _, subject = rel.removeprefix("tests/parity/snapshots/").partition("/")
            subject = subject.removesuffix(".json")
            if subject != "test-files" and (root / "tests/parity" / subject).is_dir():
                picked.add(subject)
        elif rel.startswith(tuple(f"tests/parity/{r}/" for r in parity.SUBJECT_ROOTS)):
            # A file its cases read or import, so any case of the subject may move.
            subject = "/".join(rel.split("/")[2:4])
            if not rel.endswith(".md") and (root / "tests/parity" / subject).is_dir():
                picked.add(subject)
        else:
            picked.update(s for s in owners(rel) if (root / "tests/parity" / s).is_dir())
    # A whole subject covers any of its cases also named on their own.
    subjects = {p for p in picked if not p.startswith("tests/")}
    return sorted(p for p in picked if p in subjects
                  or not any(p.startswith(f"tests/parity/{s}/") for s in subjects))


def changed_paths(base: str) -> list[str]:
    out = subprocess.run(["git", "diff", "--name-only", f"{base}...HEAD"], cwd=ROOT,
                         check=True, capture_output=True, text=True).stdout
    return [line for line in out.splitlines() if line]


def self_test() -> int:
    tracked = subprocess.run(["git", "ls-files"], cwd=ROOT, check=True,
                             capture_output=True, text=True).stdout.splitlines()
    problems = []
    for pattern, modules in OWNERS:
        if not any(fnmatch.fnmatchcase(f, pattern) for f in tracked):
            problems.append(f"row {pattern!r} matches no tracked file")
        problems += [f"row {pattern!r} names missing subject {s}" for s in
                     (m if "/" in m else f"node-suite/{m}" for m in modules)
                     if not (ROOT / "tests/parity" / s).is_dir()]
    for pattern in COMPILED + NOT_COMPILED:
        if not any(fnmatch.fnmatchcase(f, pattern) for f in tracked):
            problems.append(f"pattern {pattern!r} matches no tracked file")
    case = "tests/parity/node-suite/path/apply-call/basic.ts"
    examples = {
        (RT + "fs/mod.rs",): ["node-suite/fs", "node-suite/fs-promises"],
        ("crates/perry-runtime/src/gc/mod.rs",): [],
        ("README.md",): [],
        (case, RT + "path/mod.rs"): ["node-suite/path"],
        (RT + "process/environment.rs",): ["node-suite/child_process", "node-suite/process", "node-suite/worker_threads"],
        (RT + "object/field_get_set/enumeration.rs",): ["node-suite/child_process", "node-suite/process", "node-suite/worker_threads"],
    }
    examples[(case,)] = [case]
    examples[("tests/parity/expected/node-suite/globals/array-generic-copywithin.txt",)] = [
        "tests/parity/node-suite/globals/array-generic-copywithin.ts"]
    helper = "tests/parity/language/module/fixtures/import_cycle/vars_entry_caller.ts"
    examples[(helper,)] = ["language/module"]
    examples[("tests/parity/node-suite/fs/README.md",)] = []
    for changed, want in examples.items():
        got = selectors(ROOT, list(changed))
        if got != want:
            problems.append(f"{list(changed)} selected {got}, want {want}")
    compiler = {
        "crates/perry-runtime/src/gc/mod.rs": True,
        "crates/perry-codegen/src/lib.rs": True,
        "Cargo.lock": True,
        "scripts/parity.py": True,
        "tests/fixtures/programs/_helpers/h2_wire.ts": True,
        RT + "fs/mod.rs": False,
        "crates/perry-ui-macos/src/app.rs": False,
        "crates/perry-runtime/README.md": False,
        "crates/perry/tests/cli.rs": False,
        case: False,
        "docs/src/SUMMARY.md": False,
    }
    for path, want_roots in compiler.items():
        if bool(compiler_selectors([path])) != want_roots:
            problems.append(f"{path} {'misses' if want_roots else 'selects'} {COMPILER_ROOTS}")
    problems += [f"{f}: name what the case checks, without a test_ prefix" for f in tracked
                 if f.startswith("tests/parity/") and "/fixtures/" not in f
                 and f.rsplit("/", 1)[1].startswith("test_")]
    for problem in problems:
        print(f"test_owners --self-test: {problem}", file=sys.stderr)
    print(f"test_owners --self-test: {len(OWNERS)} rows, "
          + ("FAIL" if problems else "all rows live, examples hold"))
    return 1 if problems else 0


def new_programs(base: str) -> list[str]:
    out = subprocess.run(["git", "diff", "--name-only", "--diff-filter=A", base, "HEAD", "--",
                          "tests/fixtures/programs"], cwd=ROOT, check=True, capture_output=True, text=True)
    return out.stdout.splitlines()


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--base")
    ap.add_argument("--self-test", action="store_true")
    ap.add_argument("--compiler", action="store_true")
    ap.add_argument("--no-new-program-vs", metavar="REF")
    args = ap.parse_args(argv)
    if args.self_test:
        return self_test()
    if args.no_new_program_vs:
        added = new_programs(args.no_new_program_vs)
        for path in added:
            print(f"{path}: put a program case under tests/parity/<root>/<subject>/ "
                  "(docs/src/testing/test-structure.md, \"Where a test goes\").", file=sys.stderr)
        return 1 if added else 0
    changed = changed_paths(args.base) if args.base else [l.strip() for l in sys.stdin if l.strip()]
    print("\n".join(compiler_selectors(changed) if args.compiler else selectors(ROOT, changed)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
