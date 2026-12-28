#!/usr/bin/env python3
"""List the PERRY_* environment variables the code reads, and check their two pages.

    scripts/check/env_variables.py                  # every variable as a Markdown table
    scripts/check/env_variables.py PERRY_GC_TRACE   # the rows of the names given
    scripts/check/env_variables.py --check          # the gate `lint` runs
    scripts/check/env_variables.py --self-test

The names come from the source, their description from the page that owns them:
docs/src/cli/environment.md (for users) or
docs/src/contributing/environment-variables.md (for work on Perry). Names only
test code reads stand on neither; the developer page covers them in one line.
"""

from __future__ import annotations

import re
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
USER_PAGE = "docs/src/cli/environment.md"
DEV_PAGE = "docs/src/contributing/environment-variables.md"
# A record of one measurement, with the names of its day (as in check_gc_env_knobs.py).
HISTORICAL = "docs/src/internals/weakmap-owned-index-validation.md"
# `ld64.lld` gives a name with a dot, see LLVM_TOOL.
NAME = r"PERRY_[A-Z0-9_]*[A-Z0-9](?:\.LLD)?"
WORD = re.compile(rf"\b{NAME}\b(?!\*)")
# A section heading, or a row: name, values, description (and the flag, for users).
ROW = re.compile(rf"^## (.+)$|^\| `({NAME})` \| (.*?) \| (.*?) \|", re.M)

LEX = re.compile(
    r"//[^\n]*|/\*.*?\*/|\b[bc]?r(#*)\".*?\"\1|\"(?:\\.|[^\"\\])*\"|'(?:\\[^\n]{1,10}?|[^'\\])'",
    re.S,
)
TEST_FILE = re.compile(r"(^|/)(tests?|examples|benches|perry-doc-tests)/|(^|/|_)tests?(_\w*)?\.rs$")
TEST_ITEM = re.compile(r"#\[(?:cfg\((?:all\()?test\b[^\]]*|test)\]\s*(?:#\[[^\]]*\]\s*)*")
ITEM = re.compile(r"(?:pub(?:\([^)]*\))? )?(?:unsafe |extern |async |const )*(?:fn|mod|impl|use|struct|enum|let|static|const|type|trait)\b")
# `fn switch_on(name: &str)` or `let num = |key: &str, ..|`: a possible reader.
FUNCTION = re.compile(
    r"\bfn (\w+)(?:<[^>]*>)?\s*\((?:\s*\w+: &AtomicU8,)?\s*(\w+)\s*:\s*&(?:'\w+ )?(?:str|OsStr|CStr)"
    r"|\blet (\w+)\s*=\s*(?:move )?\|\s*(\w+)\s*(?::\s*&(?:'static )?str)?"
)
# Reads no call with a literal argument shows: a name passed through a table, a
# method or a constant of another type. Each entry is `file: pattern`, and a
# pattern that matches nothing is an error, so the list cannot go stale.
INDIRECT = {
    "crates/perry/src/commands/publish/credentials.rs": r'\.(?:credential|path)\([^"]*"({N})"',
    "crates/perry/src/commands/publish/mod.rs": r'_credential\([^"]*"({N})"',
    "crates/perry/src/commands/compile/resources.rs": r'=> "({N})"',
    "crates/perry/src/commands/compile/bundle_ios.rs": r'\(\s*"({N}_SYSROOT)"',
    "crates/perry/src/commands/compile/bundle_apple.rs": r'"({N}_SYSROOT)"',
    "crates/perry/src/commands/compile/library_search.rs": r'[\[,]\s*"({N}_DIR)"',
    "crates/perry/src/commands/compile/link/platform_cmd.rs": r'\(\s*"({N}_CC)"',
    "crates/perry/src/commands/compile/tiny_program/mod.rs": r'has_env\("({N})"',
    "crates/perry-runtime/src/ffi/perry_wasi_net.c": r'getenv\("({N})"',
    "crates/perry-ui-visionos/swift/PerryVisionApp.swift": r'env\["({N})"',
    "crates/perry/src/commands/compile/run_pipeline/wasi-fs.js": r"process\.env\.({N})",
}
# library_search.rs builds this name at run time: PERRY_<TOOL>.
LLVM_TOOL = re.compile(r'\bfind_llvm_tool(?:_or_beside_lld)?\("([a-z0-9.-]+)"\)')
COMPILER_CRATES = re.compile(
    r"crates/(perry|perry-(?:hir|parser|transform|wpfacts|codegen[\w-]*|container-compose|doc-tests))/"
)


def git_files(*paths: str) -> list[str]:
    out = subprocess.run(
        ["git", "ls-files", "-z", *paths], cwd=ROOT, check=True, capture_output=True
    ).stdout.decode()
    return [p for p in out.split("\0") if p and (ROOT / p).is_file()]


def text(path: str) -> str:
    return (ROOT / path).read_text(encoding="utf-8", errors="replace")


def blank(s: str) -> str:
    return re.sub(r"[^\n]", " ", s)


def strip(source: str) -> str:
    """Blank comments, and strings that are not exactly one variable name."""

    def one(m: re.Match[str]) -> str:
        t = m[0]
        if t[0] in "/'":
            return blank(t)
        if re.fullmatch(rf'[bc]?(?:r#*)?"(?:{NAME}|[a-z0-9.-]+)"#*', t):
            return t
        return '"' + blank(t[1:-1]) + '"'

    return LEX.sub(one, source)


def block_end(s: str, start: int) -> int:
    depth = 0
    for m in re.compile(r"[{}]").finditer(s, start):
        depth += 1 if m[0] == "{" else -1
        if depth == 0:
            return m.end()
    return len(s)


def without_tests(s: str) -> str:
    for m in reversed(list(TEST_ITEM.finditer(s))):
        brace, semi, comma = (s.find(c, m.end()) for c in "{;,")
        if not ITEM.match(s, m.end()) and 0 <= comma < min(x for x in (brace, semi, len(s)) if x >= 0):
            end = comma  # a field, an argument or a match arm
        elif semi >= 0 and (brace < 0 or semi < brace):
            end = semi
        else:
            end = block_end(s, brace) if brace >= 0 else m.end()
        s = s[: m.start()] + blank(s[m.start() : end]) + s[end:]
    return s


def closure_end(s: str, start: int) -> int:
    depth = 0
    for m in re.compile(r"[{}();]").finditer(s, start):
        if m[0] in "{(":
            depth += 1
        elif m[0] in "})":
            depth -= 1
        elif depth <= 0:
            return m.end()
    return len(s)


def find_readers(sources: dict[str, str]) -> set[str]:
    """Functions that pass their first parameter to `env::var` or to a reader."""
    bodies = []
    for s in sources.values():
        for m in FUNCTION.finditer(s):
            end = block_end(s, s.find("{", m.end())) if m[1] else closure_end(s, m.end())
            bodies.append((m[1] or m[3], m[2] or m[4], s[m.end() : end]))
    readers = {"env::var", "env::var_os"}
    while True:
        call = "|".join(readers)
        new = {n for n, p, b in bodies if re.search(rf"(?<!\.)\b(?:{call})\(\s*&?{p}\b", b)}
        # `set`/`contains`/`get` name too many unrelated functions to follow.
        new -= readers | {"set", "contains", "get", "lookup", "set_var"}
        if not new:
            return readers
        readers |= new


def scan(files: dict[str, str]) -> dict[str, list[tuple[str, int, str]]]:
    """Variable name -> its reads as (file, line, when)."""
    sources = {f: s for f, s in files.items() if f.endswith(".rs")}
    readers = "|".join(sorted(find_readers(sources) | {"var", "var_os", "std_var_os", "getenv"}))
    read = re.compile(
        rf"(?:(?<!\.)\b(?:{readers})\((?:\s*&\w+,)?|\b(?P<build>(?:option_)?env)!\s*[(\[{{])"
        rf'\s*(?:[bc]?r?#*"(?P<name>{NAME})"|(?:\w+::)*(?P<const>[A-Z][A-Z0-9_]+)\b)'
    )
    constant = re.compile(rf'\b(?:const|static)\s+(\w+)\s*:[^=;]*=\s*"({NAME})"')
    shared: dict[str, set[str]] = defaultdict(set)
    local: dict[tuple[str, str], str] = {}
    for f, s in sources.items():
        for m in constant.finditer(s):
            shared[m[1]].add(m[2])
            local[f, m[1]] = m[2]
    found: dict[str, list[tuple[str, int, str]]] = defaultdict(list)

    def add(name: str, f: str, s: str, at: int, build: bool = False) -> None:
        when = "build" if build or f.endswith("build.rs") else (
            "compile" if COMPILER_CRATES.match(f) else "run"
        )
        found[name].append((f, s.count("\n", 0, at) + 1, when))

    for f, s in files.items():
        if f in sources:
            for m in read.finditer(s):
                names = [m["name"]] if m["name"] else (
                    [local[f, m["const"]]] if (f, m["const"]) in local else shared.get(m["const"], ())
                )
                for n in names:
                    add(n, f, s, m.start(), bool(m["build"]))
            for m in LLVM_TOOL.finditer(s):
                add("PERRY_" + m[1].upper().replace("-", "_"), f, s, m.start())
        if f in INDIRECT:
            hits = list(re.finditer(INDIRECT[f].replace("{N}", NAME), s))
            if not hits:
                raise SystemExit(f"env_variables: the INDIRECT pattern of {f} matches nothing")
            for m in hits:
                add(m[1], f, s, m.start())
    return {n: at for n, at in found.items() if not n.startswith("PERRY_TEST_")}


def production_sources() -> dict[str, str]:
    out = {}
    for f in git_files("crates"):
        if TEST_FILE.search(f) or not (f.endswith(".rs") or f in INDIRECT):
            continue
        s = text(f)
        if not f.endswith(".rs"):
            out[f] = s
        elif "PERRY_" in s or "env::var" in s or "find_llvm_tool" in s:
            out[f] = without_tests(strip(s))
    return out


def documented() -> dict[str, tuple[str, str, str]]:
    """Variable -> (kind, values, description), from the rows of the two pages."""
    rows = {}
    for page in (USER_PAGE, DEV_PAGE):
        kind = "user"
        for heading, name, values, what in ROW.findall(text(page)):
            if heading:
                if page == DEV_PAGE:
                    kind = "switch" if heading.endswith(": switches") else "tool"
            elif name in rows:
                raise SystemExit(f"env_variables: {name} has two rows")
            else:
                rows[name] = (kind, values, what)
    return rows


def problems(reads: set[str], rows: dict[str, str], claims: dict[str, set[str]], known: set[str]) -> list[str]:
    out = [f"{n}: the code reads it, but neither {USER_PAGE} nor {DEV_PAGE} has its row" for n in sorted(reads - set(rows))]
    out += [f"{n}: it has a row, but no code reads it" for n in sorted(set(rows) - reads)]
    out += [f"{n}: {', '.join(sorted(claims[n]))} names it, but nothing in the repository has it" for n in sorted(set(claims) - known - set(rows))]
    return out


def check(reads: dict) -> int:
    claims: dict[str, set[str]] = defaultdict(set)
    for f in git_files("docs/src", "README.md"):
        if f.endswith(".md") and f != HISTORICAL:
            for n in WORD.findall(text(f)):
                claims[n].add(f)
    known = set(reads)
    for f in git_files("crates", "scripts", "tests", "benchmarks", ".github", "Makefile"):
        if not f.endswith((".md", ".pyc")) and f != "scripts/check/env_variables.py":
            known.update(WORD.findall(text(f)))
    found = problems(set(reads), {n: r[0] for n, r in documented().items()}, claims, known)
    for p in found:
        print(p, file=sys.stderr)
    if found:
        return 1
    print(f"env_variables: {len(reads)} variables, each on one page")
    return 0


def named_by() -> dict[str, set[str]]:
    kinds = {
        "docs": ("docs/src", "README.md", "CONTRIBUTING.md"),
        "scripts": ("scripts",),
        "tests": ("tests", "benchmarks"),
        "CI": (".github",),
    }
    out: dict[str, set[str]] = defaultdict(set)
    for kind, paths in kinds.items():
        for f in git_files(*paths):
            if f not in (USER_PAGE, DEV_PAGE, "scripts/check/env_variables.py"):
                for n in WORD.findall(text(f)):
                    out[n].add(kind)
    for f in git_files("crates"):
        if f.endswith(".rs") and TEST_FILE.search(f):
            for n in WORD.findall(text(f)):
                out[n].add("tests")
    return out


def table(reads: dict, only: list[str]) -> None:
    rows, others = documented(), named_by()
    print("| Variable | Kind | Read at | When | Named by | Values, default | What it does |")
    print("|---|---|---|---|---|---|---|")
    for n in only or sorted(reads):
        kind, values, what = rows.get(n, ("-", "-", "-"))
        where = "<br>".join(sorted({f"{f}:{l}" for f, l, _ in reads.get(n, [])}))
        when = ", ".join(sorted({w for _, _, w in reads.get(n, [])}))
        print(f"| `{n}` | {kind} | {where} | {when} | {', '.join(sorted(others[n]))} | {values} | {what} |")


def self_test() -> int:
    source = strip(
        """
        // env::var("PERRY_COMMENT")
        fn switch(name: &str) -> bool { std::env::var(name).is_ok() }
        fn indirect(name: &str) -> bool { switch(name) }
        const NAMED: &str = "PERRY_NAMED";
        fn all() { env::var_os("PERRY_DIRECT"); indirect("PERRY_INDIRECT"); env::var(NAMED);
            option_env!("PERRY_BUILD"); find_llvm_tool("llvm-nm");
            cmd.env("PERRY_WRITTEN", "1"); log("env::var(\\"PERRY_QUOTED\\")"); }
        #[cfg(test)]
        mod tests { fn t() { env::var("PERRY_IN_TEST"); } }
        """
    )
    got = scan({"crates/perry-runtime/src/a.rs": without_tests(source)})
    want = {"PERRY_DIRECT", "PERRY_INDIRECT", "PERRY_NAMED", "PERRY_BUILD", "PERRY_LLVM_NM"}
    assert set(got) == want, sorted(got)
    assert got["PERRY_BUILD"][0][2] == "build" and got["PERRY_DIRECT"][0][2] == "run"
    assert not problems({"PERRY_A"}, {"PERRY_A": "p"}, {"PERRY_A": {"d"}}, {"PERRY_A"})
    assert len(problems({"PERRY_A"}, {"PERRY_B": "p"}, {"PERRY_C": {"d"}}, {"PERRY_A"})) == 3
    print("env_variables --self-test passed")
    return 0


def main(argv: list[str]) -> int:
    sys.stdout.reconfigure(encoding="utf-8")
    if argv == ["--self-test"]:
        return self_test()
    reads = scan(production_sources())
    if argv == ["--check"]:
        return check(reads)
    table(reads, argv)
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
