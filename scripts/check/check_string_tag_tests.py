#!/usr/bin/env python3
"""Keep the question "is this value a string, and where are its bytes" in one place.

`crates/perry-runtime/src/value/string_word.rs` answers it for the runtime and
the crates that link it, and `crates/perry-ffi/src/jsvalue.rs` for the crates
that only see the native ABI. Code that compares a word with the string tags by
itself reads a new string form wrongly, and silently: it takes the "not a
string" arm. This check counts those comparisons per file outside the owners
and fails when a file has more or fewer than `string_tag_test_allowlist.json`
says. Boxing a header (`STRING_TAG | address`) is not a test and is not
counted. A test-only module is out of scope.

    scripts/check/check_string_tag_tests.py              # verify (CI)
    scripts/check/check_string_tag_tests.py --list       # print every counted site
    scripts/check/check_string_tag_tests.py --update     # lower the counts of the allowlist
    scripts/check/check_string_tag_tests.py --self-test
"""
from __future__ import annotations

import json
import re
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
ALLOWLIST = "scripts/check/baselines/string_tag_test_allowlist.json"
OWNERS = (
    "crates/perry-runtime/src/value/string_word.rs",
    "crates/perry-runtime/src/value/tags.rs",
    "crates/perry-ffi/src/jsvalue.rs",
    "crates/perry-codegen/src/nanbox.rs",
)
# The strings of the JavaScript backend are table indexes, another value format.
SKIPPED_CRATES = ("perry-codegen-wasm",)
TEST_PATH = re.compile(r"(^|/)(tests?|benches|examples)/|_tests?/|(^|[/_])tests?(_\w+)?\.rs$")

NAME = r"(?<!\w)(?:\w+::)*(?:SHORT_)?STRING_TAG(?:_TOP16)?(?:_I64)?\b(?:\s*>>\s*48)?"
NUMBER = r"(?<!\.\.=)0x7FF[F9](?:_?0000_?0000_?0000)?(?:_?u(?:16|32|64))?\b"
TAG = rf"(?:{NAME}|{NUMBER})"
TESTS = re.compile(
    "|".join(
        (
            # bits & TAG_MASK == STRING_TAG, (STRING_TAG >> 48) != top
            rf"[=!]=\s*\(?{TAG}(?!\s*\|(?!\|))",
            rf"(?<![|&\w:] )(?<![|\w:]){TAG}\)?\s*[=!]=",
            # match arms and matches!
            rf"{TAG}(?:\s*\|\s*[\w:]+)*\s*(?:if\b[^=]*)?=>",
            rf"matches!\([^;{{}}]*?\b{TAG}",
            # emitted IR
            rf"icmp_(?:eq|ne)\([^;(){{}}]*?(?:{TAG}|\"3276[17]\")",
            # an own decoder of the inline form
            r"&\s*(?:\w+::)*SHORT_STRING_(?:LEN|DATA)_MASK\b",
            r">>\s*(?:\w+::)*SHORT_STRING_LEN_SHIFT\b",
        )
    ),
    re.I,
)
COMMENT = re.compile(r'"(?:\\.|[^"\\])*"|//[^\n]*|/\*.*?\*/', re.S)
TEST_MODULE = re.compile(r"#\[cfg\((?:all\()?test\b[^\]]*\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*\{")


def code_of(source: str) -> str:
    """`source` without comments and `#[cfg(test)]` modules, at the same line numbers."""

    def blank(match: re.Match[str]) -> str:
        text = match.group(0)
        return text if text.startswith('"') else re.sub(r"[^\n]", " ", text)

    code = COMMENT.sub(blank, source)
    while match := TEST_MODULE.search(code):
        depth, end = 1, match.end()
        while depth and end < len(code):
            depth += {"{": 1, "}": -1}.get(code[end], 0)
            end += 1
        code = code[: match.start()] + re.sub(r"[^\n]", " ", code[match.start() : end]) + code[end:]
    return code


def sites(source: str) -> list[int]:
    """The line of every string-tag test in `source`."""
    code = code_of(source)
    return [code.count("\n", 0, match.end()) + 1 for match in TESTS.finditer(code)]


def scan(root: Path) -> dict[str, list[int]]:
    found: dict[str, list[int]] = {}
    for path in sorted((root / "crates").glob("*/src/**/*.rs")):
        rel = path.relative_to(root).as_posix()
        if rel in OWNERS or TEST_PATH.search(rel) or rel.split("/")[1] in SKIPPED_CRATES:
            continue
        lines = sites(path.read_text(encoding="utf-8"))
        if lines:
            found[rel] = lines
    return found


def verify(root: Path, allowed: dict[str, dict]) -> list[str]:
    problems = [f"{owner}: owner file is missing" for owner in OWNERS if not (root / owner).exists()]
    found = scan(root)
    for rel in sorted(found.keys() | allowed.keys()):
        lines, count = found.get(rel, []), allowed.get(rel, {}).get("count", 0)
        if len(lines) > count:
            problems.append(
                f"{rel}: {len(lines)} string-tag tests, {count} allowed (lines "
                f"{', '.join(map(str, lines))}). Ask `value::is_string_bits`, "
                "`is_heap_string_bits`, `is_short_string_bits`, `is_heap_ref_bits`, "
                "`string::str_bytes_from_jsvalue` or the `JsValue` methods of perry-ffi."
            )
        elif len(lines) < count:
            problems.append(f"{rel}: {len(lines)} string-tag tests, {count} allowed; run --update.")
        if rel in allowed and not allowed[rel].get("reason", "").strip():
            problems.append(f"{rel}: the exception has no reason.")
    return problems


SELF_TEST = (
    ("if bits & TAG_MASK == STRING_TAG {}", 1),
    ("if (bits >> 48) != 0x7FFF {}", 1),
    ("if tag == crate::value::SHORT_STRING_TAG >> 48 {}", 1),
    ("match t { POINTER_TAG | STRING_TAG | BIGINT_TAG => 1, _ => 0 }", 1),
    ("match t { 0x7FF9 => 1, _ => 0 }", 1),
    ("matches!(\n    top,\n    0x7FFD | 0x7FFF\n)", 1),
    ("blk.icmp_eq(I64, &tag, crate::nanbox::STRING_TAG_TOP16_I64)", 1),
    ('blk.icmp_eq(\n I64, &tag, "32761")', 1),
    ("let len = bits & crate::value::SHORT_STRING_LEN_MASK;", 1),
    ("f64::from_bits(STRING_TAG | ptr as u64)", 0),
    ("(v & 0x7FFF_0000_0000_0000) < 0x7FF9_0000_0000_0000", 0),
    ("(0x7FF8..=0x7FFF).contains(&top)", 0),
    ("ATOM_TO_STRING_TAG => METHOD,", 0),
    ("(bits >> 10) & 0x7fff == 0", 0),
    ("// bits & TAG_MASK == STRING_TAG", 0),
    ('let url = "http://x"; if t == 0x7FFF {}', 1),
    ("#[cfg(test)]\nmod tests {\n fn f() { if t == STRING_TAG {} }\n}\nfn g() {}", 0),
)


def self_test() -> list[str]:
    problems = [
        f"expected {want}, counted {len(sites(source))}: {source!r}"
        for source, want in SELF_TEST
        if len(sites(source)) != want
    ]
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        for owner in OWNERS:
            (root / owner).parent.mkdir(parents=True, exist_ok=True)
            (root / owner).write_text("fn f() { t == STRING_TAG }", encoding="utf-8")
        rel = "crates/perry-runtime/src/new.rs"
        (root / rel).write_text("fn f() { t == STRING_TAG }", encoding="utf-8")
        entry = {"count": 1, "reason": "r"}
        for name, allowed, want in (
            ("a new site", {}, 1),
            ("a listed site", {rel: entry}, 0),
            ("a stale count", {rel: {**entry, "count": 2}}, 1),
            ("a file that is gone", {rel: entry, "crates/perry-runtime/src/old.rs": entry}, 1),
            ("no reason", {rel: {"count": 1}}, 1),
        ):
            if len(verify(root, allowed)) != want:
                problems.append(f"{name}: expected {want} problems, got {verify(root, allowed)}")
    return problems


def main() -> int:
    mode = sys.argv[1] if len(sys.argv) > 1 else ""
    if mode == "--self-test":
        problems = self_test()
    elif mode == "--list":
        for rel, lines in scan(ROOT).items():
            print(f"{rel}: {', '.join(map(str, lines))}")
        return 0
    else:
        path = ROOT / ALLOWLIST
        allowed = json.loads(path.read_text(encoding="utf-8"))
        if mode == "--update":
            found = scan(ROOT)
            allowed = {
                rel: {**entry, "count": min(entry["count"], len(found[rel]))}
                for rel, entry in sorted(allowed.items())
                if rel in found
            }
            path.write_text(json.dumps(allowed, indent=2) + "\n", encoding="utf-8")
        problems = verify(ROOT, allowed)
    for problem in problems:
        print(problem, file=sys.stderr)
    print(f"string-tag tests: {len(problems)} problem(s)")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
