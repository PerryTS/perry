#!/usr/bin/env python3
"""Fail when a test file exists on disk but no registry lists it — a DARK TEST.

WHY THIS EXISTS
---------------
Some of this repo's suites are driven by an explicit registry — a corpus file, a
TOML manifest, a `mod` declaration — rather than by a glob. A test file added
without its registry line is not a failing test. It is *no test at all*: it
compiles nowhere, runs nowhere, and reports nothing. The PR that added it is
green, the reviewer sees a witness in the diff, and the defect it was written to
catch stays uncovered.

It happened four times to the GC witnesses (#7192, #7216, #7252, #7270) while a
corpus file listed them. Those now run by folder (scripts/gc/gc_corpus_sources.py),
which is the better answer: give a suite a registry only when each entry carries
data a folder cannot.

This script covers the suites that still keep a registry (see MECHANISMS): pure
filesystem and text, no compiler, no Node, ~1 second, run from `lint`, which IS
a required context.

HOW IT IS BUILT TO BE ABLE TO FAIL (CLAUDE.md, "four ways a gate can be unable
to fail")
------------------------------------------------------------------------------
1. No `continue-on-error`, no `|| true`: the `lint` step is this script's exit
   status.
2. Branch protection needs NO change, because the step lives inside `lint`,
   which is already required. That is deliberate: hazard 2 is the step people
   forget, so this gate is placed where the step does not exist.
3. The `lint` job's concurrency already cancels pull-request runs only.
4. **The subject is asserted live.** Every mechanism declares a floor on its
   candidate set and FAILS if the glob stops matching, so "0 dark files over 0
   candidates" and "0 dark files over 177 candidates" cannot print the same
   verdict. The summary always names the counts: `checked N files against M
   registries`. `--self-test` plants an unregistered file into each mechanism
   and asserts the gate goes red, then removes it and asserts it goes green.

WHY AN EXCLUSION LIST AND NOT A COUNT
-------------------------------------
A numeric threshold cannot tell a new dark file from an old one: fix one, add
one, and the tally is unchanged. Every non-registered candidate is named here
with a reason. A stale exclusion — one that no longer matches a file on disk —
is itself a FAILURE, so an exclusion cannot outlive the file it excuses (the
same rule `scripts/gc/gc_root_dominance_allowlist.json` uses).

Usage:
    python3 scripts/check/check_test_registration.py             # check the repo
    python3 scripts/check/check_test_registration.py --self-test # check the checker
    python3 scripts/check/check_test_registration.py --list      # describe the scope
"""

from __future__ import annotations

import argparse
import re
import sys
from dataclasses import dataclass, field
from functools import partial
from pathlib import Path
from typing import Callable, Iterable

REPO_ROOT = Path(__file__).resolve().parents[2]


class MissingRegistry(Exception):
    """A mechanism's registry file is absent from the tree it is checking.

    Raised by `Tree.read` instead of letting `FileNotFoundError` propagate, so
    a deleted or renamed registry is a named problem in the report — not a
    traceback that also hides which file was missing.
    """


# ---------------------------------------------------------------------------
# Tree — the repo as the checker sees it.
#
# Every read goes through here so `--self-test` can plant, hide and rewrite
# files WITHOUT touching the working tree. That matters twice over: a checkout
# mutated by its own gate is a bad neighbour to every other CI step, and a
# self-test that runs against a synthetic fixture instead of the real corpus
# proves the fixture is well-formed, not that the gate works. This runs the real
# mechanism definitions over the real registries with one file added.
# ---------------------------------------------------------------------------
@dataclass
class _Snapshot:
    """Disk facts shared by the virtual overlays of a single scan."""

    globs: dict[str, set[str]] = field(default_factory=dict)
    exists: dict[str, bool] = field(default_factory=dict)
    contents: dict[str, str] = field(default_factory=dict)
    modules: dict[str, set[str]] = field(default_factory=dict)


class Tree:
    def __init__(
        self,
        root: Path,
        added: Iterable[str] = (),
        removed: Iterable[str] = (),
        overrides: dict[str, str] | None = None,
        *,
        snapshot: _Snapshot | None = None,
    ) -> None:
        self.root = root
        self.added = set(added)
        self.removed = set(removed)
        self.overrides = dict(overrides or {})
        self._snapshot = snapshot or _Snapshot()

    def glob(self, pattern: str) -> list[str]:
        globs = self._snapshot.globs
        if pattern not in globs:
            globs[pattern] = {
                p.relative_to(self.root).as_posix()
                for p in self.root.glob(pattern)
                if p.is_file()
            }
        added = {a for a in self.added if _fnmatch_path(a, pattern)}
        return sorted((globs[pattern] | added) - self.removed)

    def exists(self, rel: str) -> bool:
        if rel in self.removed:
            return False
        if rel in self.added or rel in self.overrides:
            return True
        exists = self._snapshot.exists
        if rel not in exists:
            exists[rel] = (self.root / rel).is_file()
        return exists[rel]

    def read(self, rel: str) -> str:
        if rel in self.overrides:
            return self.overrides[rel]
        if rel in self.removed:
            raise MissingRegistry(rel)
        if rel in self.added:
            return ""
        contents = self._snapshot.contents
        if rel not in contents:
            if not self.exists(rel):
                raise MissingRegistry(rel)
            contents[rel] = (self.root / rel).read_text(encoding="utf-8", errors="ignore")
        return contents[rel]

    def declares(self, text: str, stem: str) -> bool:
        # An overlay can replace a registry without changing its path.
        if not re.fullmatch(r"\w+", stem):
            return re.search(_MOD_RE % re.escape(stem), text, re.M) is not None
        modules = self._snapshot.modules
        if text not in modules:
            modules[text] = set(_MOD_NAMES.findall(text))
        return stem in modules[text]


def _fnmatch_path(path: str, pattern: str) -> bool:
    """Match a repo-relative path against a `pathlib.glob` pattern.

    `fnmatch` is wrong here: its `*` crosses `/`, so `tests/fixtures/programs/*.ts` would
    match `tests/fixtures/programs/fixtures/a.ts`. Translate segment by segment instead, with
    `**` as the only separator-crossing token.
    """
    parts = pattern.split("/")
    rx = []
    for part in parts:
        if part == "**":
            rx.append("(?:[^/]+/)*")
            continue
        seg = "".join(
            "[^/]*" if c == "*" else "[^/]" if c == "?" else re.escape(c) for c in part
        )
        rx.append(seg + "/")
    joined = "".join(rx)
    if joined.endswith("/"):
        joined = joined[:-1]
    return re.fullmatch(joined, path) is not None


# ---------------------------------------------------------------------------
# Registry readers.
# ---------------------------------------------------------------------------
def _read_hash_list(tree: Tree, rel: str) -> set[str]:
    """One entry per line, `#` starts a comment."""
    out = set()
    for line in tree.read(rel).splitlines():
        line = line.split("#", 1)[0].strip()
        if line:
            out.add(line)
    return out


def _read_toml_paths(tree: Tree, rel: str, key: str) -> set[str]:
    """Every `<key> = "..."` value in a TOML manifest.

    Deliberately a regex and not `tomllib`: the two manifests this reads spell
    their entry paths as plain top-level string keys, and a line-oriented reader
    keeps the failure mode legible (`grep` finds what the checker found). A
    quoted `#` inside the value is not a thing in either file.
    """
    return set(re.findall(r'^\s*%s\s*=\s*"([^"]+)"' % re.escape(key), tree.read(rel), re.M))


_MOD_RE = r"^[^\S\n]*(?:pub(?:\([^)]*\))?[^\S\n]+)?mod[^\S\n]+%s[^\S\n]*[;{]"
_MOD_NAMES = re.compile(_MOD_RE % r"(\w+)", re.M)


def _rust_module_is_declared(
    tree: Tree, rel: str, seen: frozenset[str] = frozenset()
) -> bool:
    """Is `<dir>/<stem>.rs` named by a `mod` declaration that can reach it?

    Rust resolves `<dir>/<stem>.rs` as child module `<stem>` of the module
    rooted at `<dir>`, whose body is either `<dir>/mod.rs` (2015 layout) or the
    sibling `<dir>.rs` (2018 layout).

    But that module may itself be an INLINE `mod <dir> { … }` block in an
    ancestor file, in which case the declaration lives further up while the file
    still sits under `<dir>/`. `crates/perry/src/commands/compile/resolve/tests/
    declaration_sidecar_tests/compile_package.rs` is exactly that: its
    `mod compile_package;` is inside `mod declaration_sidecar_tests { … }` in
    `resolve/tests.rs`, two levels above. A checker that stopped at the
    immediate parent would report a live test as dark — and a false positive on
    a gate like this one gets the gate disabled, so the walk goes all the way up
    to the crate root.
    """
    if rel in seen:
        return False
    seen = seen | {rel}
    path = Path(rel)
    stem = path.stem
    # crates/<crate>/… — stop at the crate directory.
    parts = path.parts
    floor = 2 if len(parts) > 2 and parts[0] == "crates" else 0

    parent = path.parent
    while len(parent.parts) > floor:
        for cand in ((parent / "mod.rs").as_posix(), parent.with_suffix(".rs").as_posix()):
            if not tree.exists(cand) or cand == rel:
                continue
            text = tree.read(cand)
            if tree.declares(text, stem):
                return True
            # `#[path = "…"]` can point at this file under any module name.
            for target in re.findall(r'#\[path\s*=\s*"([^"]+)"\]', text):
                if (Path(cand).parent / target).as_posix() == rel:
                    return True
        parent = parent.parent
    # A sibling module can own a path-attributed child under another name.
    # Count it only if that owner is itself reachable, not a dark-file cycle.
    for source in tree.glob((path.parent / "*.rs").as_posix()):
        if source == rel:
            continue
        text = tree.read(source)
        if "#[path" not in text:
            continue
        targets = re.findall(
            r'^\s*#\[path\s*=\s*"([^"]+)"\]\s*'
            r'(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*;',
            text, re.M,
        )
        if any((Path(source).parent / target).as_posix() == rel for target in targets):
            if _rust_module_is_declared(tree, source, seen):
                return True
    # A test suite root (`crates/<c>/tests/<suite>.rs`) can pull a file from
    # anywhere under `tests/` with `#[path = "…"] mod name;` — e.g.
    # `node_api_host_e2e.rs` registers `fixtures/node_api_host/computed_require.rs`.
    # Those roots are siblings of the file's directory, not ancestors, so the
    # walk above never reads them.
    if len(parts) > 3 and parts[0] == "crates" and parts[2] == "tests":
        tests_dir = Path(*parts[:3])
        for root in tree.glob((tests_dir / "*.rs").as_posix()):
            text = tree.read(root)
            for target in re.findall(r'#\[path\s*=\s*"([^"]+)"\]', text):
                if (Path(root).parent / target).as_posix() == rel:
                    return True
    return False


# ---------------------------------------------------------------------------
# Mechanisms — every place in this repo where a test file must be ENUMERATED
# rather than globbed. A glob-driven suite cannot go dark and is not listed
# here; `--list` names those too, so the reader can see what was considered.
# ---------------------------------------------------------------------------
@dataclass(frozen=True)
class Mechanism:
    id: str
    candidates: tuple[str, ...]
    registry: str
    runner: str
    what: str
    key: Callable[[str], str]
    registered: Callable[[Tree], set[str]]
    # A floor, not a target. Raise it when the corpus grows; NEVER lower it to
    # make a run pass — a collapsed candidate set is the finding, not the
    # obstacle.
    min_candidates: int
    # candidate key -> why it is legitimately not registered. Justified, dated
    # to its reason, and checked for staleness.
    exclusions: dict[str, str] = field(default_factory=dict)
    # Also flag registry entries whose file is gone. Off for the Rust mechanism,
    # whose "registry" is a distributed set of `mod` declarations rather than a
    # list of paths (an unresolved `mod` is a compile error already).
    check_reverse: bool = True
    # Turn a registry entry into the repo-relative path it claims exists.
    entry_to_path: Callable[[str], str] | None = None


def _stem(rel: str) -> str:
    return Path(rel).stem


MECHANISMS: tuple[Mechanism, ...] = (
    Mechanism(
        id="feature-matrix-probes",
        what=(
            "TypeScript feature probes. The committed feature matrix is "
            "generated from this manifest, so an unlisted probe is absent from "
            "the matrix as well as from the run."
        ),
        candidates=("tests/features/probes/**/*.ts",),
        registry="tests/features/feature_matrix.toml",
        runner="scripts/generate/gen_feature_matrix.py (feature-matrix.yml)",
        key=lambda rel: rel[len("tests/features/") :],
        registered=lambda t: _read_toml_paths(t, "tests/features/feature_matrix.toml", "path"),
        entry_to_path=lambda e: "tests/features/%s" % e,
        min_candidates=20,
        exclusions={
            "probes/type_only_imports/model.ts": (
                "helper module, not a probe: imported by probes/type_only_imports/"
                "basic.ts, which IS registered. Listing it would run a file with "
                "no output of its own."
            ),
            "probes/modules/support/type-only-values.ts": (
                "helper module, not a probe: imported by probes/modules/"
                "type-only-imports.ts, which IS registered."
            ),
            "probes/dynamic_import/mod.ts": (
                "helper module, not a probe: it is the TARGET of the "
                "`import(\"./mod.ts\")` under test in probes/dynamic_import/"
                "basic.ts, which IS registered."
            ),
        },
    ),
    Mechanism(
        id="compiler-output-workloads",
        what=(
            "Compiler-output regression fixtures. Each declares IR checks and "
            "runtime budgets in the manifest; a fixture with no manifest entry "
            "has no assertions attached to it at all."
        ),
        candidates=("benchmarks/gates/compiler_output/fixtures/**/*.ts",),
        registry="benchmarks/gates/compiler_output/workloads.toml",
        runner="scripts/test/compiler_output_regression.py (compiler-output-regression)",
        key=lambda rel: rel,
        registered=lambda t: _read_toml_paths(
            t, "benchmarks/gates/compiler_output/workloads.toml", "source"
        ),
        entry_to_path=lambda e: e,
        min_candidates=18,
        exclusions={
            "benchmarks/gates/compiler_output/fixtures/raw_numeric_layout_smoke.ts": (
                "registered in a DIFFERENT registry, not dark: it is the "
                "`raw_numeric_layouts` workload spec in "
                "scripts/test/run_memory_stability_tests.sh's "
                "run_target_collector_architecture_gates. It has no IR-check or "
                "budget entry here because it is driven as a target-collector "
                "gate, not as a compiler-output workload."
            ),
            "benchmarks/gates/compiler_output/fixtures/native_memory_fixture_project/"
            "node_modules/@perry-fixtures/native-memory-fixture/index.ts": (
                "vendored package source inside the native_memory fixture "
                "PROJECT, not a workload: it exists to be resolved through "
                "node_modules by the fixture that imports it."
            ),
        },
    ),
    Mechanism(
        id="wasip1-host-cases",
        what=(
            "wasm32-wasip1 reference-host fixtures. Each is a program the suite "
            "compiles and runs under tests/integration/wasi/p1-host; one missing from the "
            "case list is compiled by nothing and run by nothing."
        ),
        candidates=("tests/integration/wasi/p1-host/cases/*.ts",),
        registry="tests/integration/wasi/p1-host/cases.txt",
        runner="tests/integration/wasi/p1-host/suite.py (the wasi-execution job)",
        key=_stem,
        registered=lambda t: _read_hash_list(t, "tests/integration/wasi/p1-host/cases.txt"),
        entry_to_path=lambda e: "tests/integration/wasi/p1-host/cases/%s.ts" % e,
        min_candidates=10,
    ),
    Mechanism(
        id="rust-test-modules",
        what=(
            "Rust test files that cargo does NOT auto-discover. cargo builds "
            "crates/<c>/tests/<suite>.rs on its own, but a file one level deeper "
            "— a suite's module directory, or a #[cfg(test)] submodule under "
            "src/ — compiles only if a `mod` declaration names it. Without one "
            "it is not dead code, it is not code: rustc never parses it, so no "
            "warning fires."
        ),
        candidates=("crates/*/**/tests/**/*.rs",),
        registry="the `mod` declaration in the module's parent (mod.rs or <dir>.rs)",
        runner="cargo test",
        key=lambda rel: rel,
        registered=lambda t: set(),  # unused; see _rust_module_is_declared
        min_candidates=50,
        check_reverse=False,
    ),
)

# Suites that are GLOB-driven and therefore cannot have a dark file. Named so a
# reader can tell "considered and safe" from "not looked at" — an unexplained
# absence from MECHANISMS is exactly the silence this gate exists to remove.
GLOB_DRIVEN = (
    ("scripts/parity.py", "every program under tests/parity/<root>/<subject>/ "
     "outside fixtures/ and node_modules/, and every tests/fixtures/programs/*.ts "
     "(is_case; tests/tooling/parity/test_parity_runner.py pins it)"),
    ("scripts/gc/gc_repsel_matrix.sh", "every case in a gc/ or representation/ "
     "folder (scripts/gc/gc_corpus_sources.py); an empty folder list is an error"),
    ("scripts/gc/gc_root_dominance_corpus.sh", "the same folders, plus the paths of "
     "scripts/gc/gc_root_dominance_corpus.txt; a listed path that is gone is an error"),
    ("scripts/gc/gc_root_dominance_dep_corpus.sh", "ONE fixed entry point; the "
     "rest of tests/fixtures/programs/gc-dep-corpus/ reaches the compiler only by being "
     "imported from it, so the registry is the import graph. The script "
     "itself asserts that every .ts in that directory produced a module — "
     "which is the check a size floor could NOT be, since ~90 modules of "
     "`zod` swamp any count a missing 40-line source would cross"),
    ("benchmarks/bench.py", "glob over benchmarks/<subject>/*.ts"),
    ("cargo test", "crates/<c>/tests/*.rs suite roots are auto-discovered "
     "targets; the deeper files are mechanism `rust-test-modules` above"),
)


# ---------------------------------------------------------------------------
# Checking.
# ---------------------------------------------------------------------------
@dataclass
class Result:
    problems: list[str] = field(default_factory=list)
    n_candidates: int = 0
    n_registered: int = 0
    n_excluded: int = 0


def evaluate(tree: Tree, m: Mechanism, exclusions: dict[str, str] | None = None) -> Result:
    exclusions = m.exclusions if exclusions is None else exclusions
    res = Result()

    paths: list[str] = []
    for pattern in m.candidates:
        paths.extend(tree.glob(pattern))
    paths = sorted(set(paths))
    if m.id == "rust-test-modules":
        # cargo auto-discovers crates/<c>/tests/<suite>.rs; only deeper files
        # need a declaration. `mod.rs` names itself.
        paths = [
            p
            for p in paths
            if not (p.count("/") == 3 and p.split("/")[2] == "tests")
            and not p.endswith("/mod.rs")
            # A fixture is input that a suite reads, not a module of it.
            and "/tests/fixtures/" not in p
        ]
    res.n_candidates = len(paths)

    # ★ Liveness. A gate whose subject vanished reports the same "0 problems" as
    # a gate whose subject is clean. Refuse to be that gate.
    if len(paths) < m.min_candidates:
        res.problems.append(
            "%s: candidate set COLLAPSED — %d files match %s but the floor is "
            "%d. Either the tests moved and these globs are stale (in which "
            "case this gate has been checking nothing), or the floor is wrong. "
            "Do not lower the floor to make this pass."
            % (m.id, len(paths), " ".join(m.candidates), m.min_candidates)
        )

    keys = {m.key(p): p for p in paths}

    if m.id == "rust-test-modules":
        undeclared = [
            k for k, p in sorted(keys.items()) if not _rust_module_is_declared(tree, p)
        ]
        registered_keys: set[str] = set(keys) - set(undeclared)
        dark = [k for k in undeclared if k not in exclusions]
    else:
        try:
            registered_keys = m.registered(tree)
        except MissingRegistry as exc:
            res.problems.append(
                "MISSING REGISTRY %s: mechanism %s reads it, but %s does not "
                "exist. Restore the file, or point the mechanism elsewhere."
                % (m.registry, m.id, exc.args[0])
            )
            registered_keys = set()
        dark = sorted(set(keys) - registered_keys - set(exclusions))
    res.n_registered = len(set(keys) & registered_keys)
    res.n_excluded = len(set(keys) & set(exclusions))

    for k in dark:
        res.problems.append(
            "DARK TEST %s\n      exists on disk but is not registered in %s, so "
            "%s never runs it.\n      Register it there, or add it to this "
            "script's `%s` exclusions with a reason."
            % (keys[k], m.registry, m.runner, m.id)
        )

    # A registry entry whose file is gone is the mirror-image rot: the runner
    # either skips it silently or dies on a path that no longer exists. Reuse
    # registered_keys rather than re-reading the registry — a second raw call
    # to m.registered(tree) would also re-raise MissingRegistry above.
    if m.check_reverse and m.entry_to_path is not None:
        for entry in sorted(registered_keys):
            rel = m.entry_to_path(entry)
            if not tree.exists(rel):
                res.problems.append(
                    "ROTTED ENTRY %s lists %r but %s does not exist."
                    % (m.registry, entry, rel)
                )

    # ★ A stale exclusion is a failure, not a leftover. Otherwise an excuse
    # written for one file silently covers whatever takes its name next.
    for k in sorted(exclusions):
        if k not in keys:
            res.problems.append(
                "STALE EXCLUSION %s: %r is excluded in this script but matches "
                "no file on disk. Delete the entry." % (m.id, k)
            )

    return res


def run(tree: Tree, mechanisms: Iterable[Mechanism] = MECHANISMS) -> tuple[list[str], str]:
    problems: list[str] = []
    lines: list[str] = []
    total = 0
    mechanisms = tuple(mechanisms)
    for m in mechanisms:
        res = evaluate(tree, m)
        problems.extend(res.problems)
        total += res.n_candidates
        lines.append(
            "  %-26s %4d candidates  %4d registered  %2d excluded"
            % (m.id, res.n_candidates, res.n_registered, res.n_excluded)
        )
    summary = "checked %d files against %d registries\n%s" % (
        total,
        len(mechanisms),
        "\n".join(lines),
    )
    return problems, summary


# ---------------------------------------------------------------------------
# Self-test. Runs the REAL mechanisms over the REAL tree with a virtual overlay,
# so a pass here is evidence about this repo's registries, not about a fixture.
# ---------------------------------------------------------------------------
_PLANT = {
    "feature-matrix-probes": "tests/features/probes/closures/selftest-planted.ts",
    "compiler-output-workloads": "benchmarks/gates/compiler_output/fixtures/selftest_planted.ts",
    "wasip1-host-cases": "tests/integration/wasi/p1-host/cases/selftest_planted.ts",
    "rust-test-modules": "crates/perry-codegen/tests/native_proof_regressions/selftest_planted.rs",
}


def _self_test(root: Path) -> int:
    import tempfile
    from unittest.mock import patch

    failures: list[str] = []
    cases = 0

    def check(name: str, cond: bool, detail: str = "") -> None:
        nonlocal cases
        cases += 1
        if not cond:
            failures.append("%s%s" % (name, (": " + detail) if detail else ""))

    with tempfile.TemporaryDirectory() as tmp:
        fixture = Path(tmp)
        registry = fixture / "suite.rs"
        registry.write_text("mod first;\npub(crate) mod second;\n", encoding="utf-8")
        snapshot = _Snapshot()
        tree = Tree(fixture, snapshot=snapshot)
        with patch.object(Path, "read_text", autospec=True, side_effect=Path.read_text) as read:
            for name in ("first", "second"):
                check(f"find declaration for {name}", _rust_module_is_declared(tree, f"suite/{name}.rs"))
            check("read a shared Rust registry once", read.call_count == 1)
        overlay = Tree(fixture, overrides={"suite.rs": "mod first;"}, snapshot=snapshot)
        check("a replaced registry hides the removed declaration",
              not _rust_module_is_declared(overlay, "suite/second.rs"))
        check("an override does not poison the disk view",
              _rust_module_is_declared(tree, "suite/second.rs"))
        registry.write_text("mod first;\n", encoding="utf-8")
        check("a new scan sees disk edits", not _rust_module_is_declared(Tree(fixture), "suite/second.rs"))

    view = partial(Tree, root, snapshot=_Snapshot())
    for m in MECHANISMS:
        planted = _PLANT[m.id]
        if (root / planted).exists():
            failures.append(
                "%s: the self-test's plant path %s ALREADY EXISTS in the tree; "
                "pick another so the test cannot pass by accident" % (m.id, planted)
            )
            continue

        # 1. green on the real tree.
        clean = evaluate(view(), m)
        check("%s clean" % m.id, not clean.problems, "; ".join(clean.problems))

        # 2. ★ RED with one unregistered file planted — the whole point.
        red = evaluate(view(added=[planted]), m)
        check(
            "%s goes red on a planted dark file" % m.id,
            any("DARK TEST %s" % planted in p for p in red.problems),
            "planted %s, got %r" % (planted, red.problems),
        )
        check(
            "%s counts the planted file" % m.id,
            red.n_candidates == clean.n_candidates + 1,
            "%d vs %d" % (red.n_candidates, clean.n_candidates),
        )

        # 2b. excluding the same planted file, with a reason, clears it. Every
        #     mechanism documents this as the second legitimate way out — the
        #     rust-test-modules branch once computed `dark` straight from
        #     `_rust_module_is_declared` and never subtracted `exclusions`, so
        #     an excluded Rust file stayed reported as dark.
        excused = evaluate(
            view(added=[planted]), m, exclusions={m.key(planted): "self-test"}
        )
        check(
            "%s excluding the planted file clears it" % m.id,
            not any("DARK TEST %s" % planted in p for p in excused.problems),
            repr(excused.problems),
        )

        # 3. green again once it is gone — proves step 2 was the plant and not
        #    some ambient breakage.
        again = evaluate(view(), m)
        check("%s green again" % m.id, not again.problems, "; ".join(again.problems))

        # 4. ★ an empty/shrunken candidate set FAILS. This is the hazard-4 arm:
        #    without it, a stale glob makes every future run vacuously green.
        all_paths: list[str] = []
        for pattern in m.candidates:
            all_paths.extend(view().glob(pattern))
        empty = evaluate(view(removed=all_paths), m)
        check(
            "%s fails on a collapsed candidate set" % m.id,
            any("candidate set COLLAPSED" in p for p in empty.problems),
            repr(empty.problems),
        )

        # 5. a stale exclusion fails.
        stale = evaluate(
            view(), m, exclusions={"no/such/file.ts": "deliberately bogus"}
        )
        check(
            "%s fails on a stale exclusion" % m.id,
            any("STALE EXCLUSION" in p for p in stale.problems),
            repr(stale.problems),
        )

        # 6. a registry entry pointing at nothing fails.
        if m.check_reverse:
            body = view().read(m.registry)
            keyname = "source" if m.id == "compiler-output-workloads" else "path"
            body += '\n%s = "no/such/registered/file.ts"\n' % keyname
            rotted = evaluate(view(overrides={m.registry: body}), m)
            check(
                "%s fails on a rotted registry entry" % m.id,
                any("ROTTED ENTRY" in p for p in rotted.problems),
                repr(rotted.problems),
            )

        # 6b. a missing registry file (deleted or renamed) FAILS by name,
        #     instead of an unhandled FileNotFoundError crashing the script.
        if m.id != "rust-test-modules":
            missing = evaluate(view(removed=[m.registry]), m)
            check(
                "%s fails on a missing registry file" % m.id,
                any("MISSING REGISTRY" in p for p in missing.problems),
                repr(missing.problems),
            )

    # 7. ★ FALSE-POSITIVE GUARD. `resolve/tests/declaration_sidecar_tests/
    #    compile_package.rs` IS declared — by `mod compile_package;` inside an
    #    inline `mod declaration_sidecar_tests { … }` block two levels up in
    #    `resolve/tests.rs`. The first draft of this checker only looked at the
    #    immediate parent and condemned it. A gate that cries wolf gets deleted,
    #    so pin the shape.
    inline = (
        "crates/perry/src/commands/compile/resolve/tests/"
        "declaration_sidecar_tests/compile_package.rs"
    )
    if (root / inline).is_file():
        check(
            "a `mod` in an inline block two levels up still counts",
            _rust_module_is_declared(view(), inline),
        )
    else:
        failures.append(
            "the inline-`mod` false-positive guard's subject %s is gone; "
            "re-point it at another live one rather than dropping the case" % inline
        )

    aliased = "crates/perry-runtime/src/gc/tests/rooted_array_accessors.rs"
    owner = "crates/perry-runtime/src/gc/tests/rooted_define_property.rs"
    declaration = '#[path = "rooted_array_accessors.rs"]\nmod array_rebind;'
    check("sibling path-attributed module is live",
          _rust_module_is_declared(view(), aliased))
    check("removing its actual declaration makes the alias dark",
          not _rust_module_is_declared(view(overrides={
              owner: view().read(owner).replace(declaration, "")
          }), aliased))
    a = "crates/perry-runtime/src/gc/tests/selftest_alias_a.rs"
    b = "crates/perry-runtime/src/gc/tests/selftest_alias_b.rs"
    cycle = view(added=[a, b], overrides={
        a: '#[path = "selftest_alias_b.rs"]\nmod child;',
        b: '#[path = "selftest_alias_a.rs"]\nmod child;',
    })
    check("unregistered sibling cycle stays dark",
          not _rust_module_is_declared(cycle, a))

    # 8. the path matcher does not let `*` cross a directory separator — the bug
    #    that would silently widen every mechanism's candidate set.
    check(
        "glob `*` does not cross /",
        not _fnmatch_path("tests/fixtures/programs/fixtures/a.ts", "tests/fixtures/programs/*.ts"),
    )
    check("glob `*` matches in-segment", _fnmatch_path("tests/fixtures/programs/a.ts", "tests/fixtures/programs/*.ts"))
    check(
        "glob `**` crosses /",
        _fnmatch_path("tests/features/probes/x/y.ts", "tests/features/probes/**/*.ts"),
    )
    check(
        "glob `**` matches zero segments",
        _fnmatch_path("tests/features/probes/y.ts", "tests/features/probes/**/*.ts"),
    )

    if failures:
        for f in failures:
            print("SELF-TEST FAIL: %s" % f, file=sys.stderr)
        return 1
    print("check_test_registration self-test: OK (%d cases)" % cases)
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--self-test", action="store_true", help="check the checker, then exit")
    ap.add_argument("--list", action="store_true", help="describe the scope and exit")
    args = ap.parse_args()

    if args.self_test:
        return _self_test(REPO_ROOT)

    if args.list:
        print("Registry-driven suites (a file here can go dark):\n")
        for m in MECHANISMS:
            print("  %s" % m.id)
            print("    candidates : %s" % " ".join(m.candidates))
            print("    registry   : %s" % m.registry)
            print("    runner     : %s" % m.runner)
            print("    floor      : %d files" % m.min_candidates)
            print("    %s" % m.what)
            for k, why in sorted(m.exclusions.items()):
                print("    excluded   : %s\n                 %s" % (k, why))
            print()
        print("Glob-driven suites (considered; a file here cannot go dark):\n")
        for name, how in GLOB_DRIVEN:
            print("  %-40s %s" % (name, how))
        print(
            "\nNOT covered: standalone tests/integration and tests/tooling "
            "sources outside the registries above. Their executable CI or "
            "harness callers must be preserved; directory placement alone "
            "does not register a test."
        )
        return 0

    problems, summary = run(Tree(REPO_ROOT))
    if problems:
        print("TEST REGISTRATION: a test file exists that nothing runs.\n", file=sys.stderr)
        for p in problems:
            print("  - %s" % p, file=sys.stderr)
        print("\n%s" % summary, file=sys.stderr)
        print(
            "\nA new test file must be registered in its suite's registry or it "
            "will not run.\nSee docs/src/testing/test-registration.md.",
            file=sys.stderr,
        )
        return 1

    print("test registration OK: %s" % summary)
    return 0


if __name__ == "__main__":
    sys.exit(main())
