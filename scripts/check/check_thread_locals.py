#!/usr/bin/env python3
"""Keep `thread_local!` from silently reintroducing `_tlv_get_addr` cost (#7469).

WHY THIS EXISTS
===============

On Darwin every `thread_local!` access is an out-of-line call to
`_tlv_get_addr` in libdyld, and the runtime resolves thread-locals often enough
that the call was the single largest symbol in the worst-performing program in
the corpus (20.5% of `asyncpipe`). `crates/perry-runtime/src/tls_hot.rs` fixes
the *mechanism*; this script fixes the *policy*.

The mechanism has been fixed three times and regressed three times, because
coverage was an opt-in allowlist of sixteen hand-wired fields curated against
whichever workload was profiled last. `churn` — the profiled one — read 0%
forever. Every path the list did not anticipate paid full price, silently,
because forgetting to add a field produces a *working slow path* rather than a
build error.

`crate::perry_thread_local!` inverts that: a declaration written with it is on
the fast path with no wiring, no hand-written test and no list. This script is
what makes that the default rather than a suggestion — a new raw `thread_local!`
is a build error unless it is deliberately recorded here as cold.

THIS CHECK IS DESIGNED TO BE ABLE TO FAIL
=========================================

* A file gaining a raw `thread_local!` fails (the regression this exists for).
* A file *losing* one also fails: a stale allowlist entry is an entry nobody
  has to justify any more, and the `gc_root_dominance_allowlist.json` rule
  applies — an entry that matches nothing must be deleted, not left to rot.
* `--self-test` runs both directions against synthetic trees, so the checker
  itself cannot quietly stop being able to say no.

`#[cfg(test)]` DECLARATIONS ARE OUT OF SCOPE BY CONSTRUCTION
===========================================================

A `thread_local!` that only exists under `#[cfg(test)]` cannot cost
`_tlv_get_addr` in a shipping build, because it is not in one. Recording such a
declaration as "cold" would be recording the wrong fact — it is not cold, it is
*absent* — and it would spend the allowlist's credibility on entries no one can
ever act on. Three gated shapes are therefore not counted at all:

* `#[cfg(test)]` immediately above the block,
* the block nested inside a `#[cfg(test)] mod … { … }` in the same file,
* the block's whole FILE being a test module, i.e. some `lib.rs`/`mod.rs`
  declares it `#[cfg(test)] mod <stem>;`.

This is a *static* fact the scan can see, unlike hot-vs-cold. It is also the
direction that can go wrong quietly, so `--self-test` checks that removing the
gate makes the same declaration fail again.

WHAT IT DOES NOT DO
===================

It cannot tell a hot cold-listed declaration from a genuinely cold one. That is
what the runtime budget gate (`scripts/test/tls_budget_gate.sh`, measuring
`_tlv_get_addr`'s share of two programs whose paths are deliberately *not* in
the sixteen named slots) is for. This one is the fast, hermetic half.

USAGE
=====

    scripts/check/check_thread_locals.py            # verify (CI)
    scripts/check/check_thread_locals.py --update   # rewrite the allowlist
    scripts/check/check_thread_locals.py --self-test
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
import tempfile
import tomllib
from pathlib import Path, PurePath, PureWindowsPath

REPO = Path(__file__).resolve().parents[2]
ALLOWLIST = REPO / "scripts/check/baselines" / "thread_local_cold_allowlist.json"
RUNTIME = "perry-runtime"


def runtime_linked_crates(root: Path) -> list[str]:
    """`src` dirs of the runtime and every workspace member that reaches it by normal deps.

    Those crates are linked into the user's program, so their thread-locals sit
    on its paths; dev- and build-only edges do not link anything. Read from the
    manifests, not `cargo metadata`: the pinned nightly would be installed just
    to answer this, and the checker job has only Python.
    """
    workspace = tomllib.loads(read_source(root / "Cargo.toml"))["workspace"]
    members = [p for m in workspace["members"] for p in sorted(root.glob(m))]
    deps: dict[str, set[str]] = {}
    dirs: dict[str, str] = {}
    for member in members:
        manifest = tomllib.loads(read_source(member / "Cargo.toml"))
        tables = [manifest.get("dependencies", {})]
        tables += [t.get("dependencies", {}) for t in manifest.get("target", {}).values()]
        name = manifest["package"]["name"]
        dirs[name] = repo_relative(member / "src", root)
        deps[name] = {
            spec.get("package", key) if isinstance(spec, dict) else key
            for table in tables
            for key, spec in table.items()
        }
    linked = {RUNTIME}
    grew = True
    while grew:
        grown = {n for n, d in deps.items() if d & linked} - linked
        linked |= grown
        grew = bool(grown)
    return sorted(dirs[n] for n in linked if n in dirs)

# A raw declaration: `thread_local!` or `std::thread_local!` at the start of a
# statement. `crate::perry_thread_local! {` does not match, and neither does the
# one inside the macro's own expansion in tls_hot.rs (excluded by path below).
RAW_RE = re.compile(r"(?m)^[ \t]*(?:std::)?thread_local!\s*\{")
HOT_RE = re.compile(r"(?m)^[ \t]*(?:crate::)?perry_thread_local!\s*\{")
# One `static NAME: Ty = …;` inside a block.
DECL_RE = re.compile(
    r"(?m)^\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?static\s+[A-Za-z_0-9]+\s*:"
)

# A raw NATIVE thread-local: `#[thread_local] static NAME: …`, with any other
# attributes before or after the `#[thread_local]` line. On ELF it is one
# thread-pointer-relative access, on Darwin a `_tlv_get_addr` call per function
# that names it, exactly like `thread_local!`. One read through
# `crate::native_tls_addr!(NAME, …)` takes the hot cache instead, so a static
# named that way in its own file is not counted.
NATIVE_RE = re.compile(
    r"(?m)^((?:[ \t]*#\[[^\]\n]*\][ \t]*\n)*)[ \t]*#\[thread_local\][ \t]*\n"
    r"((?:[ \t]*#\[[^\]\n]*\][ \t]*\n)*)"
    r"[ \t]*(?:pub(?:\([^)]*\))?\s+)?static\s+([A-Za-z_0-9]+)\s*:"
)
ROUTED_RE = re.compile(r"native_tls_addr!\(\s*(?:[A-Za-z_0-9]+::)*([A-Za-z_0-9]+)\s*,")

# `tls_hot.rs` defines the mechanism: its own `thread_local!`s are the cache
# itself and the macro's expansion target, so they cannot be written with the
# macro without infinite regress.
EXCLUDED = {"crates/perry-runtime/src/tls_hot.rs"}


def repo_relative(path: PurePath, root: PurePath) -> str:
    """Return a stable repository-relative key on every host platform."""
    return path.relative_to(root).as_posix()


def read_source(path: Path) -> str:
    """Read a repository file as UTF-8 on every host (#7977).

    A bare `Path.read_text()` decodes with `locale.getencoding()`, which is
    cp1252 on a GitHub Windows runner. Fifteen files under
    `crates/perry-runtime/src` carry a byte that cp1252 has no mapping for
    (0x81/0x8d/0x8f/0x90/0x9d), so the walk died on `i18n.rs` with a
    `UnicodeDecodeError` before the checker examined a single declaration —
    taking the whole `windows-build` job, and the eleven steps behind it,
    down with it. The sources are UTF-8; say so.
    """
    return path.read_text(encoding="utf-8")


def write_source(path: Path, text: str) -> None:
    """Write a file as UTF-8 with LF endings on every host (#7977).

    `newline=""` suppresses Windows' `\\n` -> `\\r\\n` translation so
    `--update` produces the same allowlist bytes everywhere.
    """
    path.write_text(text, encoding="utf-8", newline="")


# `mod <stem>;` with the attributes above it: the edges of the module tree.
# `#[cfg(test)]` anywhere in those attributes makes the whole file a test
# module. It may be separated from its `mod` by further attributes --
# `#[path = "tests.rs"]` is the spelling 58 declarations in perry-runtime use.
# Requiring the two to be adjacent made every one of those files read as
# shipping code, so a `thread_local!` in one was counted against a build it
# cannot appear in. Intervening attributes only ever NARROW the cfg, so a block
# reached through them is still test-only.
_ATTRS = r"(?:[ \t]*#\[[^\]\n]*\]\s*\n)*"
MOD_ITEM_RE = re.compile(r"mod\s+([A-Za-z_0-9]+)\s*;")
MOD_DECL_RE = re.compile(
    r"(?m)^(" + _ATTRS + r")[ \t]*(?:pub(?:\([^)]*\))?\s+)?" + MOD_ITEM_RE.pattern
)
CFG_TEST_ATTR_RE = re.compile(r"#\[cfg\(test\)\]")


class _CfgParser:
    """Parse Rust cfg predicates without interpreting unknown keys as false."""

    def __init__(self, text: str):
        self.text = text
        self.pos = 0

    def _space(self) -> None:
        while self.pos < len(self.text) and self.text[self.pos].isspace():
            self.pos += 1

    def _ident(self) -> str:
        self._space()
        start = self.pos
        if self.pos < len(self.text) and (
            "A" <= self.text[self.pos] <= "Z"
            or "a" <= self.text[self.pos] <= "z"
            or self.text[self.pos] == "_"
        ):
            self.pos += 1
            while self.pos < len(self.text) and (
                "A" <= self.text[self.pos] <= "Z"
                or "a" <= self.text[self.pos] <= "z"
                or "0" <= self.text[self.pos] <= "9"
                or self.text[self.pos] == "_"
            ):
                self.pos += 1
        if start == self.pos:
            raise ValueError("expected cfg identifier")
        return self.text[start:self.pos]

    def _string(self) -> str:
        self._space()
        if self.pos >= len(self.text) or self.text[self.pos] != '"':
            raise ValueError("expected quoted cfg value")
        self.pos += 1
        out = []
        while self.pos < len(self.text):
            ch = self.text[self.pos]
            self.pos += 1
            if ch == '"':
                return "".join(out)
            if ch == "\\":
                if self.pos >= len(self.text):
                    raise ValueError("unfinished cfg string escape")
                escaped = self.text[self.pos]
                self.pos += 1
                if escaped not in ('\\', '"'):
                    raise ValueError("unsupported cfg string escape")
                out.append(escaped)
            else:
                out.append(ch)
        raise ValueError("unterminated cfg string")

    def _expr(self):
        key = self._ident()
        self._space()
        if self.pos < len(self.text) and self.text[self.pos] == "(":
            self.pos += 1
            args = []
            self._space()
            if self.pos < len(self.text) and self.text[self.pos] == ")":
                self.pos += 1
                if key not in ("all", "any"):
                    raise ValueError("empty not operator")
                return (key, args)
            while self.pos < len(self.text) and self.text[self.pos] != ")":
                args.append(self._expr())
                self._space()
                if self.pos < len(self.text) and self.text[self.pos] == ",":
                    self.pos += 1
                    self._space()
                    continue
                if self.pos >= len(self.text) or self.text[self.pos] != ")":
                    raise ValueError("expected comma or closing parenthesis")
            if self.pos >= len(self.text):
                raise ValueError("unclosed cfg operator")
            self.pos += 1
            if key not in ("all", "any", "not") or (key == "not" and len(args) != 1):
                raise ValueError("unsupported cfg operator")
            return (key, args)
        if self.pos < len(self.text) and self.text[self.pos] == "=":
            self.pos += 1
            return ("eq", key, self._string())
        return ("flag", key)

    def parse(self):
        result = self._expr()
        self._space()
        if self.pos != len(self.text):
            raise ValueError("trailing cfg input")
        return result


def _cfg_value(expr):
    """Return bool or None (unknown), treating malformed/unsupported as unknown."""
    kind = expr[0]
    if kind == "flag":
        return False if expr[1] == "test" else None
    if kind == "eq":
        return None
    values = [_cfg_value(child) for child in expr[1]]
    if kind == "not":
        return None if values[0] is None else not values[0]
    if kind == "all":
        return False if False in values else (True if all(v is True for v in values) else None)
    if kind == "any":
        return True if True in values else (False if all(v is False for v in values) else None)
    return None


def cfg_is_provably_false(text: str) -> bool:
    try:
        return _cfg_value(_CfgParser(text).parse()) is False
    except ValueError:
        return False


def cfg_attributes(attrs: str) -> list[str]:
    """Extract only complete, direct cfg attributes from an attribute run."""
    found = []
    i = 0
    while i < len(attrs):
        start = attrs.find("#[", i)
        if start < 0:
            break
        j = start + 2
        square_depth = 1
        quoted = False
        escaped = False
        while j < len(attrs) and square_depth:
            ch = attrs[j]
            if quoted:
                if escaped:
                    escaped = False
                elif ch == "\\":
                    escaped = True
                elif ch == '"':
                    quoted = False
            elif ch == '"':
                quoted = True
            elif ch == "[":
                square_depth += 1
            elif ch == "]":
                square_depth -= 1
            j += 1
        # An incomplete attribute makes its cfg status unknown; stop here so
        # cfg-looking text inside malformed string content cannot be promoted.
        if square_depth:
            found.append("<malformed>")
            return found
        content = attrs[start + 2:j - 1].strip()
        match = re.fullmatch(r"cfg\s*\((.*)\)", content, flags=re.DOTALL)
        if match:
            found.append(match.group(1))
        i = j
    return found


def has_proven_false_cfg(attrs: str) -> bool:
    return any(cfg_is_provably_false(expr) for expr in cfg_attributes(attrs))
# `#[path = "x.rs"]` names the file outright, relative to the directory of the
# declaring file. If the checker resolved such a `mod` by its stem alone, a
# test file whose name differs from its module would read as shipping code.
PATH_ATTR_RE = re.compile(r'#\[path\s*=\s*"([^"]+)"\]')
# `#[cfg(test)] mod <name> {` — an inline test module, whose body is skipped.
CFG_TEST_INLINE_MOD_RE = re.compile(
    r"(?m)^[ \t]*#\[cfg\(test\)\]\s*\n" + _ATTRS
    + r"[ \t]*(?:pub(?:\([^)]*\))?\s+)?mod\s+[A-Za-z_0-9]+\s*\{"
)


def block_bodies(src: str, pattern: re.Pattern[str]) -> list[str]:
    """Bodies of every macro block `pattern` starts, brace-matched."""
    bodies = []
    for m in pattern.finditer(src):
        i = src.index("{", m.start())
        depth = 0
        j = i
        while j < len(src):
            if src[j] == "{":
                depth += 1
            elif src[j] == "}":
                depth -= 1
                if depth == 0:
                    break
            j += 1
        bodies.append(src[i + 1 : j])
    return bodies


def brace_span(src: str, start: int) -> tuple[int, int]:
    """`(open, close)` offsets of the brace-matched block opening at/after `start`."""
    i = src.index("{", start)
    depth = 0
    j = i
    while j < len(src):
        if src[j] == "{":
            depth += 1
        elif src[j] == "}":
            depth -= 1
            if depth == 0:
                break
        j += 1
    return i, j


def cfg_test_module_files(root: Path, declares: dict[str, list[tuple[Path, bool]]]) -> set[str]:
    """Files whose entire module cannot exist in a shipping build.

    Seeded from every `#[cfg(test)] mod <stem>;`, then closed transitively: a
    plain `mod y;` inside an already-test-only file is test-only too, which is
    what makes `gc/tests/mod.rs` carry its whole subtree. A `mod x;` in `a/b.rs`
    (or `a/b/mod.rs`) resolves to `a/b/x.rs` or `a/b/x/mod.rs`; both spellings
    are recorded, and a miss is simply a file that stays in scope. A `mod x;`
    under `#[path = "p.rs"]` resolves to `p.rs` beside the declaring file.
    """
    test_only = set()
    pending = [path for edges in declares.values() for path, gated in edges if gated]
    while pending:
        path = pending.pop()
        if not path.exists():
            continue
        rel = repo_relative(path.resolve(), root)
        if rel not in test_only:
            test_only.add(rel)
            pending.extend(child for child, _ in declares.get(rel, ()))
    return test_only


def scan(root: Path, crates: list[str]) -> tuple[dict[str, int], dict[str, int], int]:
    """Collect module edges and declaration counts in a single walk."""
    declares: dict[str, list[tuple[Path, bool]]] = {}
    raw: dict[str, int] = {}
    native: dict[str, int] = {}
    hot = 0
    for crate in crates:
        base = root / crate
        for dirpath, _dirs, files in os.walk(base):
            for name in sorted(files):
                if not name.endswith(".rs"):
                    continue
                path = Path(dirpath) / name
                src = read_source(path)
                if "perry_thread_local!" in src:
                    hot += sum(len(DECL_RE.findall(body)) for body in block_bodies(src, HOT_RE))
                if "thread_local!" in src and (count := shipping_raw_declarations(src)):
                    raw[repo_relative(path, root)] = count
                if "#[thread_local]" in src and (count := shipping_native_declarations(src)):
                    native[repo_relative(path, root)] = count
                if not MOD_ITEM_RE.search(src):
                    continue
                parent = path.parent if name in ("lib.rs", "mod.rs") else path.with_suffix("")
                edges = []
                for attrs, stem in MOD_DECL_RE.findall(src):
                    gated = bool(CFG_TEST_ATTR_RE.search(attrs))
                    named = PATH_ATTR_RE.search(attrs)
                    if named:
                        candidates = (path.parent / named.group(1),)
                    else:
                        candidates = (parent / f"{stem}.rs", parent / stem / "mod.rs")
                    edges.extend((candidate, gated) for candidate in candidates)
                declares[repo_relative(path, root)] = edges

    # Hot slots must fit even in a test build. Only cold and native
    # declarations are restricted to shipping modules.
    for rel in EXCLUDED | cfg_test_module_files(root.resolve(), declares):
        raw.pop(rel, None)
        native.pop(rel, None)
    return raw, native, hot


def shipping_raw_declarations(src: str) -> int:
    """Raw `thread_local!` DECLARATIONS that survive into a non-test build.

    Skips a block carrying `#[cfg(test)]` directly above it, and any block
    inside an inline `#[cfg(test)] mod … { … }`.

    Declarations, not blocks. `_tlv_get_addr` is paid per *declaration* read,
    and `thread_local! { … }` holds any number of them, so a block-denominated
    ratchet cannot see the thing it exists to bound. Measured on this
    repository at `d36a1af0c`: the 122 recorded cold BLOCKS were **339 cold
    declarations**, `gc/policy.rs` alone recorded as 6 while declaring 28 —
    and a `static` added to an already-recorded block passed the gate in
    silence, which is how the allocation path re-accumulated the cost #7469
    removed. Counting declarations also makes the two halves of the report
    commensurable: the hot side was already counted in declarations, so
    "318 hot / 122 cold" was comparing unlike units and read as a 2.6:1
    majority for the mechanism when cold was in fact the larger number.
    """
    gated_spans = None
    count = 0
    for m in RAW_RE.finditer(src):
        if gated_spans is None:
            gated_spans = [brace_span(src, g.start()) for g in CFG_TEST_INLINE_MOD_RE.finditer(src)]
        if any(open_at < m.start() < close_at for open_at, close_at in gated_spans):
            continue
        preceding = src[: m.start()].rstrip() + "\n"
        if preceding.endswith("]\n"):
            attrs_match = re.search(r"(?m)^((?:[ \t]*#\[[^\]\n]*\][ \t]*\n)+)[ \t]*\Z", preceding)
            if attrs_match and has_proven_false_cfg(attrs_match.group(1)):
                continue
        open_at, close_at = brace_span(src, m.start())
        count += len(DECL_RE.findall(src[open_at + 1 : close_at]))
    return count


def shipping_native_declarations(src: str) -> int:
    """Raw `#[thread_local]` statics that survive into a non-test build and
    that no `crate::native_tls_addr!` in the same file reads.

    The same `#[cfg(test)]` scope rules as [`shipping_raw_declarations`]: an
    inline `#[cfg(test)] mod`, or a proven-false `cfg` among the static's own
    attributes (above or below `#[thread_local]`).
    """
    gated_spans = [brace_span(src, m.start()) for m in CFG_TEST_INLINE_MOD_RE.finditer(src)]
    routed = set(ROUTED_RE.findall(src))
    count = 0
    for m in NATIVE_RE.finditer(src):
        if any(open_at < m.start() < close_at for open_at, close_at in gated_spans):
            continue
        if has_proven_false_cfg(m.group(1) + m.group(2)):
            continue
        if m.group(3) in routed:
            continue
        count += 1
    return count


def hot_slot_capacity(root: Path) -> int:
    src = read_source(root / "crates/perry-runtime/src/tls_hot.rs")
    m = re.search(r"pub const HOT_SLOT_CAPACITY: usize = (\d+);", src)
    if not m:
        raise SystemExit("could not read HOT_SLOT_CAPACITY from tls_hot.rs")
    return int(m.group(1))


def verify(root: Path, crates: list[str], allowlist_path: Path, *, summary=False) -> list[str]:
    raw, native, hot_declarations = scan(root, crates)
    allowlist = json.loads(read_source(allowlist_path))
    recorded = allowlist["files"]
    problems = []

    for rel, count in sorted(raw.items()):
        if rel not in recorded:
            problems.append(
                f"{rel}: {count} raw `thread_local!` declaration(s), none allowed.\n"
                f"    Use `crate::perry_thread_local!` (`perry_runtime::perry_thread_local!` "
                f"outside perry-runtime) — same syntax, same "
                f"`.with()` at every call site, and the address lands in this "
                f"thread's hot cache instead of costing a `_tlv_get_addr` call "
                f"(#7469). If the declaration really is cold, record it:\n"
                f"      scripts/check/check_thread_locals.py --update"
            )
        elif recorded[rel] != count:
            direction = "gained" if count > recorded[rel] else "lost"
            problems.append(
                f"{rel}: {direction} raw `thread_local!` declarations "
                f"({recorded[rel]} recorded, {count} found). "
                f"Convert it, or run --update to re-record."
            )

    for rel in sorted(recorded):
        if rel not in raw:
            problems.append(
                f"{rel}: recorded as having {recorded[rel]} cold "
                f"`thread_local!` declaration(s), but has none. A stale entry is one "
                f"nobody has to justify — delete it with --update."
            )

    recorded_native = allowlist["native_files"]
    for rel, count in sorted(native.items()):
        if rel not in recorded_native:
            problems.append(
                f"{rel}: {count} raw `#[thread_local]` static(s) read directly, none allowed.\n"
                f"    On Darwin each function that names one calls `_tlv_get_addr`. "
                f"Give it a `HotTls` address field and read it through "
                f"`crate::native_tls_addr!` (crates/perry-runtime/src/tls_hot.rs). "
                f"If it really is cold, record it:\n"
                f"      scripts/check/check_thread_locals.py --update"
            )
        elif recorded_native[rel] != count:
            direction = "gained" if count > recorded_native[rel] else "lost"
            problems.append(
                f"{rel}: {direction} directly read `#[thread_local]` statics "
                f"({recorded_native[rel]} recorded, {count} found). "
                f"Route it, or run --update to re-record."
            )
    for rel in sorted(recorded_native):
        if rel not in native:
            problems.append(
                f"{rel}: recorded as having {recorded_native[rel]} directly read "
                f"`#[thread_local]` static(s), but has none. Delete it with --update."
            )

    capacity = hot_slot_capacity(root)
    if hot_declarations >= capacity:
        problems.append(
            f"{hot_declarations} `perry_thread_local!` declarations vs "
            f"HOT_SLOT_CAPACITY {capacity}. Slot exhaustion is *correct* but "
            f"silent — the declarations past the ceiling fall back to "
            f"`_tlv_get_addr` forever. Raise HOT_SLOT_CAPACITY."
        )
    if summary and not problems:
        print(
            f"thread-local policy OK: {hot_declarations} hot declarations, "
            f"{sum(raw.values())} cold declarations in {len(raw)} recorded files, "
            f"capacity {capacity}, {len(crates)} runtime-linked crates"
        )
    return problems


def write_allowlist(root: Path, crates: list[str], allowlist_path: Path) -> None:
    raw, native, hot_declarations = scan(root, crates)
    write_source(allowlist_path, 
        json.dumps(
            {
                "_comment": (
                    "Files still declaring raw `thread_local!`. The count is the "
                    "number of DECLARATIONS that survive into a shipping build — "
                    "each one pays `_tlv_get_addr` per read on Darwin — and it is a "
                    "ratchet, so adding a `static` to an already-listed file fails "
                    "whether or not it opens a new block. "
                    "New code should use `crate::perry_thread_local!` — see "
                    "crates/perry-runtime/src/tls_hot.rs. Regenerate with "
                    "scripts/check/check_thread_locals.py --update."
                ),
                "_hot_declarations": hot_declarations,
                "files": dict(sorted(raw.items())),
                "_native_comment": (
                    "Files whose raw `#[thread_local]` statics are read directly "
                    "(not through `crate::native_tls_addr!`): the same per-read "
                    "`_tlv_get_addr` on Darwin, the same ratchet."
                ),
                "native_files": dict(sorted(native.items())),
            },
            indent=2,
        )
        + "\n"
    )


SELF_TEST_CRATES = ["crates/perry-runtime/src"]


def self_test() -> int:
    """Prove the checker can say no, in both directions."""
    from unittest.mock import patch

    failures = []
    windows_root = PureWindowsPath(r"C:\perry")
    if repo_relative(windows_root / "crates" / "runtime.rs", windows_root) != "crates/runtime.rs":
        failures.append("repository-relative keys are not normalized on Windows")
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        src_dir = root / "crates/perry-runtime/src"
        src_dir.mkdir(parents=True)
        write_source(src_dir / "tls_hot.rs", 
            "pub const HOT_SLOT_CAPACITY: usize = 768;\n"
            "thread_local! { static HOT: u8 = const { 0 }; }\n"
        )
        write_source(src_dir / "cold.rs", "thread_local! { static A: u8 = const { 0 }; }\n")
        write_source(src_dir / "hot.rs", 
            "crate::perry_thread_local! { static B: u8 = const { 0 }; }\n"
        )
        allowlist = root / "allow.json"

        write_allowlist(root, SELF_TEST_CRATES, allowlist)
        recorded = json.loads(read_source(allowlist))
        if "crates/perry-runtime/src/tls_hot.rs" in recorded["files"]:
            failures.append("tls_hot.rs must be excluded from the allowlist")
        if recorded["_hot_declarations"] != 1:
            failures.append(
                f"expected 1 hot declaration, counted {recorded['_hot_declarations']}"
            )
        with patch(__name__ + ".read_source", wraps=read_source) as read:
            if verify(root, SELF_TEST_CRATES, allowlist):
                failures.append("a freshly written allowlist must verify clean")
            reads = [call.args[0] for call in read.call_args_list]
            if reads.count(src_dir / "cold.rs") != 1 or reads.count(allowlist) != 1:
                failures.append("verification must read declarations and allowlist only once")

        # 1. A new raw declaration in an unlisted file must fail.
        write_source(src_dir / "new.rs", "thread_local! { static C: u8 = const { 0 }; }\n")
        if not verify(root, SELF_TEST_CRATES, allowlist):
            failures.append("a new raw `thread_local!` in an unlisted file passed")
        (src_dir / "new.rs").unlink()

        # 2. A second raw declaration in an already-listed file must fail —
        #    in a NEW block…
        write_source(src_dir / "cold.rs", 
            "thread_local! { static A: u8 = const { 0 }; }\n"
            "thread_local! { static D: u8 = const { 0 }; }\n"
        )
        if not verify(root, SELF_TEST_CRATES, allowlist):
            failures.append("a raw `thread_local!` block added to a listed file passed")

        # 2b. …and, the half a block-denominated ratchet could not see, inside
        #     the block that is ALREADY recorded. This is how the allocation
        #     path re-accumulated the cost #7469 removed: `gc/policy.rs`
        #     declared 28 cold thread-locals while the allowlist read "6", and
        #     every one after the first was free to add.
        write_source(src_dir / "cold.rs", 
            "thread_local! {\n"
            "    static A: u8 = const { 0 };\n"
            "    static D: u8 = const { 0 };\n"
            "}\n"
        )
        if not verify(root, SELF_TEST_CRATES, allowlist):
            failures.append(
                "a raw `static` added to a listed file's EXISTING block passed"
            )

        # 3. A stale entry must fail.
        write_source(src_dir / "cold.rs", 
            "crate::perry_thread_local! { static A: u8 = const { 0 }; }\n"
        )
        if not verify(root, SELF_TEST_CRATES, allowlist):
            failures.append("a stale allowlist entry passed")

        # 4. Blowing the slot ceiling must fail.
        write_allowlist(root, SELF_TEST_CRATES, allowlist)
        write_source(src_dir / "hot.rs", 
            "crate::perry_thread_local! {\n"
            + "".join(f"    static H{i}: u8 = const {{ 0 }};\n" for i in range(800))
            + "}\n"
        )
        if not any("HOT_SLOT_CAPACITY" in p for p in verify(root, SELF_TEST_CRATES, allowlist)):
            failures.append("exceeding HOT_SLOT_CAPACITY passed")
        write_source(src_dir / "hot.rs", 
            "crate::perry_thread_local! { static B: u8 = const { 0 }; }\n"
        )

        # 5. The three `#[cfg(test)]` shapes are out of scope — and, the half
        #    that can go wrong quietly, REMOVING the gate puts them back in it.
        write_source(src_dir / "cold.rs", "thread_local! { static A: u8 = const { 0 }; }\n")
        write_allowlist(root, SELF_TEST_CRATES, allowlist)
        gated = {
            "attribute": "#[cfg(test)]\nthread_local! { static G: u8 = const { 0 }; }\n",
            "compound all": (
                '#[cfg(all(test, target_vendor = "apple"))]\n'
                'thread_local! { static G: u8 = const { 0 }; }\n'
            ),
            "nested all any": (
                '#[cfg(all(test, any(target_env = "gnu", target_os = "macos")))]\n'
                'thread_local! { static G: u8 = const { 0 }; }\n'
            ),
            "attribute with blank lines": (
                "#[cfg(test)]\n\nthread_local! { static G: u8 = const { 0 }; }\n"
            ),
            "inline mod": (
                "#[cfg(test)]\nmod t {\n"
                "    thread_local! { static G: u8 = const { 0 }; }\n"
                "}\n"
            ),
        }
        for shape, body in gated.items():
            write_source(src_dir / "gated.rs", body)
            if any("gated.rs" in p for p in verify(root, SELF_TEST_CRATES, allowlist)):
                failures.append(f"a `#[cfg(test)]` {shape} declaration was counted")
            write_source(src_dir / "gated.rs", re.sub(r"#\[cfg\([^\n]*\)\]\n", "", body, count=1))
            if not verify(root, SELF_TEST_CRATES, allowlist):
                failures.append(f"an UNGATED {shape} declaration passed")
        (src_dir / "gated.rs").unlink()

        # 5b. Only proven-false expressions are skipped. Unknown/unsupported,
        #     disjunctions that can be true, and cfg_attr fail closed.
        negative = {
            "any test": '#[cfg(any(test, target_vendor = "apple"))]\n',
            "not test": "#[cfg(not(test))]\n",
            "feature named test": '#[cfg(feature = "test")]\n',
            "unsupported key": "#[cfg(target_os = \"macos\")]\n",
            "malformed": "#[cfg(all(test))] junk\n",
            "test key-value": '#[cfg(test = "enabled")]\n',
            "quoted doc text": '#[doc = "#[cfg(test)"]\n',
            "trailing attribute text": "#[cfg(test) junk]\n",
            "invalid identifier": "#[cfg(all(test, 123abc))]\n",
            "cfg_attr": '#[cfg_attr(test, cfg(target_os = "macos"))]\n',
            "nested cfg text in cfg_attr": '#[cfg_attr(feature = "x", doc = "#[cfg(test)")]\n',
            "unterminated quoted doc": '#[doc = "#[cfg(test)]\n',
            "non-ascii identifier": "#[cfg(all(test, a²))]\n",
        }
        for shape, attr in negative.items():
            write_source(src_dir / "gated.rs", attr + "thread_local! { static G: u8 = const { 0 }; }\n")
            if not any("gated.rs" in p for p in verify(root, SELF_TEST_CRATES, allowlist)):
                failures.append(f"a fail-closed `{shape}` cfg passed")
        (src_dir / "gated.rs").unlink()

        # Empty operators and whitespace follow Rust cfg truth tables.
        truth_cases = {
            "all()": False,
            "any()": True,
            "all( test )": True,
            "all(test,)": True,
            "not(not(test))": True,
            'not(any(not(test), target_os = "wasi"))': True,
            'not(all(not(test), target_os = "wasi"))': False,
        }
        for expr, skipped in truth_cases.items():
            write_source(src_dir / "gated.rs", f"#[cfg({expr})]\nthread_local! {{ static G: u8 = const {{ 0 }}; }}\n")
            problems = verify(root, SELF_TEST_CRATES, allowlist)
            counted = any("gated.rs" in p for p in problems)
            if counted == skipped:
                failures.append(f"cfg({expr}) produced the wrong shipping classification")
        (src_dir / "gated.rs").unlink()

        # 6. A whole file declared `#[cfg(test)] mod <stem>;` is out of scope,
        #    and drops back in when the parent stops gating it.
        write_source(src_dir / "probes.rs", 
            "thread_local! { static G: u8 = const { 0 }; }\n"
        )
        write_source(src_dir / "lib.rs", "#[cfg(test)]\nmod probes;\n")
        if verify(root, SELF_TEST_CRATES, allowlist):
            failures.append("a `#[cfg(test)] mod <stem>;` file was counted")
        write_source(src_dir / "lib.rs", "mod probes;\n")
        if not verify(root, SELF_TEST_CRATES, allowlist):
            failures.append("an ungated `mod <stem>;` file passed")

        # A module with no TLS can still make a child's declarations test-only.
        write_source(src_dir / "lib.rs", "#[cfg(test)]\nmod middle;\n")
        write_source(src_dir / "middle.rs", '#[path = "probes.rs"]\nmod nested;\n')
        write_source(src_dir / "probes.rs",
                     "thread_local! { static COLD: u8 = 0; }\n"
                     "#[thread_local]\nstatic NATIVE: u8 = 0;\n"
                     "perry_thread_local! { static HOT: u8 = 0; }\n")
        write_allowlist(root, SELF_TEST_CRATES, allowlist)
        gated_record = json.loads(read_source(allowlist))
        if (gated_record["_hot_declarations"] != 2 or gated_record["native_files"]
                or "crates/perry-runtime/src/probes.rs" in gated_record["files"]):
            failures.append("transitive test modules must count hot slots but not shipping TLS")
        (src_dir / "middle.rs").unlink()
        write_source(src_dir / "lib.rs", "mod probes;\n")

        # 7. `#[cfg(test)]` need not be ADJACENT to its `mod`. `#[path = ...]`
        #    between the two is the spelling 58 declarations in perry-runtime
        #    use, and requiring adjacency made every one of those files read as
        #    shipping code — a `thread_local!` in one was counted against a
        #    build it cannot appear in. Still gated when the attributes are
        #    reordered, and still back in scope when `#[cfg(test)]` goes away.
        write_source(src_dir / "probes.rs",
            "thread_local! { static G: u8 = const { 0 }; }\n"
        )
        separated = {
            "cfg then path": '#[cfg(test)]\n#[path = "probes.rs"]\nmod probes;\n',
            "path then cfg": '#[path = "probes.rs"]\n#[cfg(test)]\nmod probes;\n',
            "cfg then unrelated attr": '#[cfg(test)]\n#[allow(dead_code)]\nmod probes;\n',
        }
        for shape, decl in separated.items():
            write_source(src_dir / "lib.rs", decl)
            if verify(root, SELF_TEST_CRATES, allowlist):
                failures.append(
                    f"a `#[cfg(test)]` file declared `{shape}` was counted"
                )
            write_source(src_dir / "lib.rs",
                         decl.replace("#[cfg(test)]\n", ""))
            if not verify(root, SELF_TEST_CRATES, allowlist):
                failures.append(f"an UNGATED `{shape}` file passed")

        # 8. `#[path]` may name a file that differs from the module's stem,
        #    beside a declaring file that is not `mod.rs`. Resolving by stem
        #    alone would miss it, so its `thread_local!` would be counted.
        (src_dir / "probes.rs").unlink()
        write_source(src_dir / "lib.rs", "mod streams;\n")
        write_source(src_dir / "streams_gc_tests.rs",
            "thread_local! { static G: u8 = const { 0 }; }\n"
        )
        renamed = '#[cfg(test)]\n#[path = "streams_gc_tests.rs"]\nmod gc_tests;\n'
        write_source(src_dir / "streams.rs", renamed)
        if verify(root, SELF_TEST_CRATES, allowlist):
            failures.append("a `#[cfg(test)]` file named by `#[path]` was counted")
        write_source(src_dir / "streams.rs", renamed.replace("#[cfg(test)]\n", ""))
        if not verify(root, SELF_TEST_CRATES, allowlist):
            failures.append("an UNGATED file named by `#[path]` passed")

        # Compound external-module predicates remain in shipping scope in this
        # narrow repair. Preserve the legacy literal-cfg(test) behavior.
        write_source(src_dir / "probes.rs", "thread_local! { static G: u8 = const { 0 }; }\n")
        write_source(src_dir / "lib.rs", '#[cfg(all(test, target_os = "wasi"))]\nmod probes;\n')
        if not any("probes.rs" in p for p in verify(root, SELF_TEST_CRATES, allowlist)):
            failures.append("a compound external-module cfg was treated as test-only")
        write_source(src_dir / "lib.rs", "// #[cfg(test)]\nmod probes;\n")
        if not any("probes.rs" in p for p in verify(root, SELF_TEST_CRATES, allowlist)):
            failures.append("a commented cfg attribute hid a shipping module file")
        write_source(src_dir / "lib.rs", "mod probes;\n")

        # A cfg-looking comment immediately before a macro is not an attribute.
        write_source(src_dir / "gated.rs", "// #[cfg(test)]\nthread_local! { static G: u8 = const { 0 }; }\n")
        if not any("gated.rs" in p for p in verify(root, SELF_TEST_CRATES, allowlist)):
            failures.append("a commented cfg attribute hid a shipping declaration")
        (src_dir / "gated.rs").unlink()

    # Raw `#[thread_local]` statics: a new directly read one fails, one read
    # through `native_tls_addr!` passes, a `#[cfg(test)]` one is out of scope,
    # and a stale record fails.
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        src_dir = root / "crates/perry-runtime/src"
        src_dir.mkdir(parents=True)
        write_source(src_dir / "tls_hot.rs", "pub const HOT_SLOT_CAPACITY: usize = 768;\n")
        write_source(src_dir / "dirs.rs", "#[thread_local]\nstatic D: u8 = 0;\n")
        allowlist = root / "allow.json"
        write_allowlist(root, SELF_TEST_CRATES, allowlist)
        if json.loads(read_source(allowlist))["native_files"] != {"crates/perry-runtime/src/dirs.rs": 1}:
            failures.append("a directly read `#[thread_local]` static was not recorded")
        if verify(root, SELF_TEST_CRATES, allowlist):
            failures.append("a freshly written native record must verify clean")
        write_source(src_dir / "new_native.rs",
            '#[cfg_attr(not(windows), unsafe(no_mangle))]\n#[thread_local]\npub static N: u8 = 0;\n')
        if not any("new_native.rs" in p for p in verify(root, SELF_TEST_CRATES, allowlist)):
            failures.append("a new directly read `#[thread_local]` static passed")
        write_source(src_dir / "new_native.rs",
            "#[thread_local]\nstatic N: u8 = 0;\n"
            "fn n() -> *const u8 { crate::native_tls_addr!(N, u8, |hot| hot.n) }\n")
        if any("new_native.rs" in p for p in verify(root, SELF_TEST_CRATES, allowlist)):
            failures.append("a `#[thread_local]` static read through native_tls_addr! was counted")
        write_source(src_dir / "new_native.rs", "#[cfg(test)]\n#[thread_local]\nstatic N: u8 = 0;\n")
        if any("new_native.rs" in p for p in verify(root, SELF_TEST_CRATES, allowlist)):
            failures.append("a `#[cfg(test)]` `#[thread_local]` static was counted")
        (src_dir / "new_native.rs").unlink()
        write_source(src_dir / "dirs.rs",
            "#[thread_local]\nstatic D: u8 = 0;\n"
            "fn d() -> *const u8 { crate::native_tls_addr!(D, u8, |hot| hot.d) }\n")
        if not any("dirs.rs" in p for p in verify(root, SELF_TEST_CRATES, allowlist)):
            failures.append("a stale native record passed")

    # Scope: normal and target deps reach the runtime, transitively; dev-deps do not.
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        crates = {
            "perry-runtime": "",
            "direct": 'perry-runtime = { workspace = true }\n',
            "renamed": 'rt = { package = "perry-runtime", path = "../perry-runtime" }\n',
            "transitive": 'direct = { path = "../direct" }\n',
            "dev-only": "",
        }
        for name, dep in crates.items():
            (root / "crates" / name).mkdir(parents=True)
            extra = '[dev-dependencies]\nperry-runtime = "1"\n' if name == "dev-only" else ""
            write_source(root / "crates" / name / "Cargo.toml",
                f'[package]\nname = "{name}"\n[dependencies]\n{dep}{extra}')
        (root / "crates/target").mkdir()
        write_source(root / "crates/target/Cargo.toml",
            "[package]\nname = \"target\"\n"
            "[target.'cfg(unix)'.dependencies]\nperry-runtime = \"1\"\n")
        write_source(root / "Cargo.toml", '[workspace]\nmembers = ["crates/*"]\n')
        got = runtime_linked_crates(root)
        want = [f"crates/{n}/src" for n in ("direct", "perry-runtime", "renamed", "target", "transitive")]
        if got != want:
            failures.append(f"runtime-linked scope: expected {want}, got {got}")

    for f in failures:
        print(f"SELF-TEST FAILED: {f}", file=sys.stderr)
    if failures:
        return 1
    print("self-test: the checker can fail in all tested directions")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--update", action="store_true", help="rewrite the allowlist")
    ap.add_argument("--self-test", action="store_true", help="prove the checker can fail")
    args = ap.parse_args()

    if args.self_test:
        return self_test()
    crates = runtime_linked_crates(REPO)
    if args.update:
        write_allowlist(REPO, crates, ALLOWLIST)
        print(f"wrote {ALLOWLIST.relative_to(REPO).as_posix()}")
        return 0

    problems = verify(REPO, crates, ALLOWLIST, summary=True)
    if problems:
        print("thread-local policy check FAILED:\n", file=sys.stderr)
        for p in problems:
            print(f"  {p}\n", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
