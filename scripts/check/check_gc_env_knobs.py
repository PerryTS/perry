#!/usr/bin/env python3
"""Reject GC environment knobs that no live parser owns.

Current documentation, executable scripts, workflow configuration, and the
generated gettext catalogs are claims about supported controls.  So are the
tests: one that sets a knob nothing reads runs the plain program.  This checker
extracts those claims and compares them with direct environment reads in the
runtime, code generator, and compiler.  Historical experiment journals are
named exemptions: they preserve evidence without licensing a dead knob in a
live gate or current reference page.
"""

from __future__ import annotations

import argparse
import os
import re
import sys
import tempfile
from collections import defaultdict
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]

# Keep the never-shipped nursery spelling visible to the scanner without making
# this regex definition itself look like a current documentation claim.
NEVER_SHIPPED_NURSERY = r"PERRY_" r"NURSERY_MB"
KNOB_RE = re.compile(
    rf"\b(?:PERRY_GEN_GC(?:_[A-Z0-9_]+)?|PERRY_GC_[A-Z0-9_]+|"
    rf"{NEVER_SHIPPED_NURSERY}|PERRY_WRITE_BARRIERS|PERRY_" r"SHADOW_STACK|"
    rf"PERRY_" r"RS4GC|PERRY_STACKMAP_WALKER|PERRY_CONSERVATIVE_STACK_SCAN|PHEAP_[A-Z0-9_]*[A-Z0-9])\b"
)
# A knob is "owned" either by a direct environment read or by one of the two
# shared boolean-ish readers (#7991) — the latter ARE environment reads, one
# indirection away, and a knob routed through them must not read as unparsed.
PARSER_RE = re.compile(
    r"(?:std::env::var(?:_os)?|env_var|env_flag_enabled|env_default_on_enabled|getenv)"
    r'\(\s*c?"((?:PERRY|PHEAP)_[A-Z0-9_]+)"(?:\.as_ptr\(\))?\s*\)'
)

# #7991: a GC knob read for mere PRESENCE is a bug, not a style choice.
# `var_os("PERRY_GC_DIAG").is_some()` made `PERRY_GC_DIAG=0` turn diagnostics
# ON — and `off`, `false` and the empty string with it — which silently
# collapsed an A/B arm during #7803 triage: the investigator's "clean" control
# arm was instrumented exactly like the arm it was controlling for.  A knob
# that fails toward a confident wrong answer is worse than one that fails
# loudly, so the shape is rejected outright rather than reviewed case by case.
#
# Boolean GC knobs go through `gc::env_flag_enabled` (default-OFF, #5093
# vocabulary) or `gc::env_default_on_enabled` (default-ON kill switch).  Both
# are pure functions of the raw value underneath, so both directions are
# testable without touching the process environment
# (`gc/tests/env_knob_parse.rs`).
PRESENCE_ONLY_RE = re.compile(
    r'std::env::var_os\(\s*"((?:PERRY|PHEAP)_[A-Z0-9_]+)"\s*\)\s*\.\s*is_(?:some|none)\s*\(\s*\)'
)

SYMBOL_RE = re.compile(r"\bstatic\s+(?:mut\s+)?(PERRY_GC_[A-Z0-9_]+)\s*:")

PARSER_ROOTS = (
    "crates/perry-runtime/src",
    "crates/perry-codegen/src",
    "crates/perry/src",
)
CLAIM_ROOTS = (
    "docs",
    "scripts",
    "benchmarks/gates/gc_ratchet",
    ".github/workflows",
)
# Tests, examples included. The test files inside `crates/*/src` are those
# `production_rust_files` leaves out; an inline `mod tests` is not told apart.
TEST_GLOBS = ("tests", "crates/*/tests", "crates/*/examples", "crates/*/src")
TEST_SUFFIXES = {
    ".cjs", ".cts", ".js", ".json", ".ll", ".md", ".mjs", ".mts", ".ps1", ".py", ".rs",
    ".sh", ".toml", ".ts", ".tsx", ".txt", ".yaml", ".yml",
}
CLAIM_SUFFIXES = {".json", ".md", ".po", ".pot", ".py", ".sh", ".yaml", ".yml"}

# Script-owned output plumbing shares the PERRY_GC_ prefix but is intentionally
# not parsed by runtime/codegen.  Each exception names the executable owner and
# is checked for staleness too.
SCRIPT_OWNED = {
    "PERRY_GC_EVIDENCE_DIR": "scripts/test/run_memory_stability_tests.sh",
    # Read by the ignored workspace-sidecar integration test, never by the runtime.
    "PERRY_GC_EFFECTS_SIDECAR": "crates/perry-gc-effects/tests/workspace_sidecar.rs",
}

# Presence-only reads that are knowingly kept, name -> written reason.  It is
# EMPTY and should stay that way: every new hit is a red build.  An entry that
# matches nothing also fails, so a fix must delete its own exemption rather
# than leave a stale licence behind.
PRESENCE_ONLY_ALLOWED: dict[str, str] = {}


def strip_rust_comments(source: str) -> str:
    """Remove comments so a deleted parser cannot survive as coverage."""
    without_blocks = re.sub(r"/\*.*?\*/", "", source, flags=re.DOTALL)
    return re.sub(r"//[^\n]*", "", without_blocks)


def is_test_file(rel: Path) -> bool:
    return "tests" in rel.parts or rel.name == "tests.rs" or rel.name.endswith("_tests.rs")


def production_rust_files(root: Path):
    for base in PARSER_ROOTS:
        for path in (root / base).rglob("*.rs"):
            if not is_test_file(path.relative_to(root)):
                yield path


def parsed_knobs(root: Path) -> dict[str, set[str]]:
    found: dict[str, set[str]] = defaultdict(set)
    for path in production_rust_files(root):
        rel = path.relative_to(root).as_posix()
        source = strip_rust_comments(path.read_text(encoding="utf-8"))
        for name in PARSER_RE.findall(source):
            found[name].add(rel)
    return found


def exported_symbols(root: Path) -> set[str]:
    """Statics of the product with a knob-like name: tests read them in the emitted IR."""
    found: set[str] = set()
    for path in production_rust_files(root):
        found.update(SYMBOL_RE.findall(strip_rust_comments(path.read_text(encoding="utf-8"))))
    return found


def presence_only_reads(root: Path) -> dict[str, set[str]]:
    """GC-family knobs read for presence rather than value (#7991)."""
    found: dict[str, set[str]] = defaultdict(set)
    for path in production_rust_files(root):
        rel = path.relative_to(root).as_posix()
        source = strip_rust_comments(path.read_text(encoding="utf-8"))
        for name in PRESENCE_ONLY_RE.findall(source):
            if KNOB_RE.fullmatch(name):
                found[name].add(rel)
    return found


def presence_only_problems(found: dict[str, set[str]]) -> list[str]:
    problems = []
    for name in sorted(set(found) - set(PRESENCE_ONLY_ALLOWED)):
        paths = ", ".join(sorted(found[name]))
        problems.append(
            f"{name}: read for presence (var_os(..).is_some()/.is_none()) in {paths}; "
            f"'{name}=0' would ENABLE it. Use gc::env_flag_enabled (default-OFF) or "
            f"gc::env_default_on_enabled (default-ON kill switch)."
        )
    for name in sorted(set(PRESENCE_ONLY_ALLOWED) - set(found)):
        problems.append(
            f"{name}: presence-only exemption is stale — no such read remains, "
            f"so delete its PRESENCE_ONLY_ALLOWED entry"
        )
    return problems


def claim_files(root: Path):
    yield root / "AGENTS.md"
    for base in CLAIM_ROOTS:
        for path in (root / base).rglob("*"):
            if path.is_file() and path.suffix in CLAIM_SUFFIXES:
                yield path


def test_files(root: Path):
    for pattern in TEST_GLOBS:
        for base in root.glob(pattern):
            for folder, folders, names in os.walk(base):
                folders[:] = [name for name in folders if name not in ("node_modules", "__pycache__")]
                for name in names:
                    path = Path(folder, name)
                    rel = path.relative_to(root)
                    if path.suffix not in TEST_SUFFIXES or not path.is_file():
                        continue
                    if pattern == "crates/*/src" and not (path.suffix == ".rs" and is_test_file(rel)):
                        continue
                    yield path


def test_claims(text: str) -> set[str]:
    """The knobs a test names, without those it reads itself."""
    return set(KNOB_RE.findall(text)) - set(PARSER_RE.findall(text))


def claim_text(rel: str, text: str) -> str:
    # msgmerge keeps the translation of a removed text as `#~`; no page shows it.
    if not rel.endswith((".po", ".pot")):
        return text
    # Its guess for a new text is marked fuzzy: mdbook-gettext shows the source
    # text instead. The msgid of such an entry is a current text and counts.
    kept = []
    fuzzy = in_guess = False
    for line in text.splitlines():
        if not line.strip():
            fuzzy = in_guess = False
        elif line.startswith("#,"):
            fuzzy = "fuzzy" in line
        elif line.startswith("msgstr"):
            in_guess = fuzzy
        if not line.startswith(("#~", "#|")) and not in_guess:
            kept.append(line)
    return "\n".join(kept)


def claimed_knobs(root: Path) -> dict[str, set[str]]:
    found: dict[str, set[str]] = defaultdict(set)
    for path in claim_files(root):
        rel = path.relative_to(root).as_posix()
        for name in KNOB_RE.findall(claim_text(rel, path.read_text(encoding="utf-8"))):
            found[name].add(rel)
    symbols = exported_symbols(root)
    for path in test_files(root):
        text = path.read_text(encoding="utf-8", errors="replace")
        for name in test_claims(text) - symbols:
            found[name].add(path.relative_to(root).as_posix())
    return found


def problems_for(
    claims: dict[str, set[str]], parsers: dict[str, set[str]], root: Path
) -> list[str]:
    problems = []
    allowed = set(parsers) | set(SCRIPT_OWNED)
    for name in sorted(set(claims) - allowed):
        paths = ", ".join(sorted(claims[name]))
        problems.append(f"{name}: claimed by {paths}, but no live parser owns it")
    for name, owner in SCRIPT_OWNED.items():
        owner_path = root / owner
        if not owner_path.is_file() or name not in owner_path.read_text(encoding="utf-8"):
            problems.append(f"{name}: script-owned exception is stale; expected it in {owner}")
    return problems


def self_test() -> int:
    live = "PERRY_GC_" + "LIVE"
    deleted = "PERRY_GEN_GC_" + "DELETED"
    indirect = "PERRY_GC_" + "INDIRECT"
    killswitch = "PERRY_GC_" + "KILLSWITCH"
    source = (
        f'let _ = std::env::var("{live}");\n'
        f'// let _ = std::env::var("{deleted}");\n'
        f'let _ = super::env_flag_enabled("{indirect}");\n'
        f'let _ = env_default_on_enabled("{killswitch}");\n'
    )
    extracted = set(PARSER_RE.findall(strip_rust_comments(source)))
    failures = []
    if extracted != {live, indirect, killswitch}:
        failures.append(f"comment stripping admitted the wrong parser set: {sorted(extracted)}")

    claims = {live: {"docs/current.md"}, deleted: {"scripts/live.sh"}}
    found = problems_for(claims, {live: {"runtime.rs"}}, REPO)
    if not any(deleted in problem for problem in found):
        failures.append("a claimed knob with no parser passed")
    if any(live in problem for problem in found):
        failures.append("a claimed knob with a live parser failed")

    catalog = f'#~ msgid "{deleted}"\n\n#: src/current.md:3\nmsgid "{indirect}"\n'
    kept = set(KNOB_RE.findall(claim_text("docs/po/xx.po", catalog)))
    if deleted in kept:
        failures.append("an obsolete catalog entry was still claimed")
    if indirect not in kept:
        failures.append("a current catalog entry was exempted")
    guess = f'#, fuzzy\nmsgid "{indirect}"\nmsgstr ""\n"{deleted}"\n'
    if deleted in claim_text("docs/po/xx.po", guess) or indirect not in claim_text("docs/po/xx.po", guess):
        failures.append("a fuzzy guess was claimed, or its source text exempted")
    if deleted not in claim_text("docs/po/xx.po", guess.replace("#, fuzzy\n", "") + "\n" + guess):
        failures.append("a confirmed translation was exempted")
    if deleted not in KNOB_RE.findall(claim_text("docs/current.md", catalog)):
        failures.append("the catalog exemption leaked into a non-catalog file")

    # A tree of its own: a dead knob in each kind of test file, next to a live
    # one, a symbol of the product and a knob the test reads itself.
    symbol, own = "PERRY_GC_" + "SYMBOL", "PHEAP_" + "OWN"
    text = f'{live} {deleted} @{symbol} std::env::var_os("{own}")'
    with tempfile.TemporaryDirectory() as directory:
        tree = Path(directory)
        product = tree / PARSER_ROOTS[0] / "gc.rs"
        product.parent.mkdir(parents=True)
        product.write_text(f'std::env::var("{live}");\nstatic {symbol}: u8 = 0;\n', encoding="utf-8")
        (tree / "AGENTS.md").write_text("", encoding="utf-8")
        kinds = {
            "tests/parity/a.ts", "tests/integration/run.sh", "crates/perry/tests/a.rs",
            "crates/perry-host/examples/a.rs", "crates/perry-runtime/src/gc/tests/a.rs",
            "crates/perry-runtime/src/gc/more_tests.rs",
        }
        for rel in kinds | {"tests/node_modules/a.ts", "crates/perry-runtime/src/gc/product.rs"}:
            path = tree / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding="utf-8")
        claims = claimed_knobs(tree)
        if claims.get(deleted) != kinds:
            failures.append(f"a dead knob was found in {sorted(claims.get(deleted, ()))}, not in every kind of test")
        if symbol in claims or own in claims:
            failures.append("a symbol of the product, or a knob the test reads itself, was claimed")
        found = problems_for(claims, parsed_knobs(tree), REPO)
        if not any(deleted in problem for problem in found) or any(live in problem for problem in found):
            failures.append("the dead knob of a test passed, or the live one failed")

    # #7991: the presence-only detector must be able to say no. Sabotage it
    # with the exact shape that shipped, and with the value-parsed shape that
    # replaced it, and require it to distinguish them.
    bug = "PERRY_GC_" + "SABOTAGE"
    presence_source = f'if std::env::var_os("{bug}").is_some() {{}}'
    negated_source = f'if !std::env::var_os("{bug}").is_none() {{}}'
    fixed_source = f'if env_flag_enabled("{bug}") {{}}'
    commented_source = f'// if std::env::var_os("{bug}").is_some() {{}}'
    for label, source, expect_hit in (
        ("presence is_some", presence_source, True),
        ("presence is_none", negated_source, True),
        ("value-parsed", fixed_source, False),
        ("commented out", commented_source, False),
    ):
        hit = bool(PRESENCE_ONLY_RE.findall(strip_rust_comments(source)))
        if hit != expect_hit:
            failures.append(
                f"presence-only detector misread the {label} shape "
                f"(saw hit={hit}, wanted {expect_hit})"
            )
    if not presence_only_problems({bug: {"runtime.rs"}}):
        failures.append("an unexempted presence-only GC read passed")
    PRESENCE_ONLY_ALLOWED[bug] = "self-test"
    try:
        if presence_only_problems({bug: {"runtime.rs"}}):
            failures.append("an exempted presence-only read was still rejected")
        if not any("stale" in p for p in presence_only_problems({})):
            failures.append("a stale presence-only exemption passed")
    finally:
        del PRESENCE_ONLY_ALLOWED[bug]
    if PRESENCE_ONLY_ALLOWED:
        failures.append(
            "PRESENCE_ONLY_ALLOWED is no longer empty; every GC knob must be "
            "value-parsed"
        )
    # A non-GC name must NOT be flagged: this checker owns the GC family only.
    non_gc = "PERRY_" + "DEBUG"
    if KNOB_RE.fullmatch(non_gc):
        failures.append("KNOB_RE claimed a non-GC knob; the family boundary moved")

    for failure in failures:
        print(f"GC env-knob self-test FAILED: {failure}", file=sys.stderr)
    if failures:
        return 1
    print(
        "GC env-knob self-test: OK (dead and commented parsers are rejected; a dead knob is "
        "found in every kind of test file; the presence-only detector distinguishes a sabotaged read from a fixed one)"
    )
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        return self_test()

    parsers = parsed_knobs(REPO)
    claims = claimed_knobs(REPO)
    presence = presence_only_reads(REPO)
    problems = problems_for(claims, parsers, REPO)
    problems.extend(presence_only_problems(presence))
    if problems:
        print("GC environment-knob drift check FAILED:", file=sys.stderr)
        for problem in problems:
            print(f"  - {problem}", file=sys.stderr)
        print(
            "Delete or replace the stale claim, or add a real production parser.",
            file=sys.stderr,
        )
        return 1
    print(
        f"GC environment-knob drift check OK: {len(claims)} claimed knobs, "
        f"{len(parsers)} live env parsers "
        f"exempt, 0 presence-only GC reads"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
