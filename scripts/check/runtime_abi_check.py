#!/usr/bin/env python3
"""Compare codegen's runtime declarations with the runtime's real signatures.

Generated code calls into perry-runtime (and perry-stdlib, the ext crates, the
UI crates) through `module.declare_function("name", RET, &[PARAMS])` in
perry-codegen. Nothing ties those declarations to the `#[no_mangle] extern "C"`
definitions they name, and a mismatch is silent: the call compiles and returns
garbage (runtime_decls/mod.rs: "Mismatch is silent and deadly").

This script reads both sides as source text and classifies every parameter and
return by ABI class, then reports each disagreement in one category:

  on every target (real bugs today)
    class          float vs integer/pointer (different registers)
    width          integer widths disagree (i32 vs i64, bool read as i32, a
                   pointer passed as i32, ...)
    arity          parameter counts disagree
    ret_missing    codegen reads a return value the runtime never produces

  on wasm32 only (the #11378 worklist)
    ptrw_as_i64    runtime takes/returns a pointer or usize, codegen says i64
                   (right on LP64, wrong wherever pointers are 32-bit)
    i64_as_ptr     runtime takes/returns a 64-bit integer, codegen says ptr
    stub_signature the only definition is a link stub whose signature differs
                   from the declaration. Harmless on native C ABIs (the stub
                   ignores its arguments and its result is a dummy), but wasm
                   requires every call to match its callee's type exactly.

    ret_ignored    codegen declares void over a value-returning function
                   (the result is simply dropped on native targets)

  bookkeeping
    unresolved     no `extern "C"` definition found (C source, macro-generated,
                   or a dead declaration)
    unclassified   a runtime type this script cannot reduce to an ABI class
    decl_conflict  two codegen call sites declare one symbol differently.
                   `declare_function` keeps whichever runs first in a module,
                   so which shape a call gets depends on emission order; every
                   distinct shape is also compared against the runtime.
    def_conflict   two runtime crates define one symbol with different ABIs

Usage:
  scripts/check/runtime_abi_check.py                  # summary
  scripts/check/runtime_abi_check.py --list width     # entries in one category
  scripts/check/runtime_abi_check.py --json out.json  # full report
  scripts/check/runtime_abi_check.py --self-test
  scripts/check/runtime_abi_check.py --check-native   # required native ABI gate
  scripts/check/runtime_abi_check.py --check-wasm-abi --check-native  # one runtime scan
"""

from __future__ import annotations

import argparse
import json
import pathlib
import re
import sys
from collections import defaultdict
from dataclasses import dataclass, field

ROOT = pathlib.Path(__file__).resolve().parents[2]
CODEGEN_SRC = ROOT / "crates/perry-codegen/src"
CRATES = ROOT / "crates"

EVERY_TARGET = ("class", "width", "arity", "ret_missing")
ILP32_ONLY = ("ptrw_as_i64", "i64_as_ptr", "stub_signature", "ret_ignored")
BOOKKEEPING = (
    "unresolved",
    "unclassified",
    "decl_conflict",
    "def_conflict",
)
CATEGORIES = EVERY_TARGET + ILP32_ONLY + BOOKKEEPING

# ---------------------------------------------------------------------------
# ABI classes
# ---------------------------------------------------------------------------
F64, F32, I64, I32, I16, I8, BOOL, PTRW, VOID, NEVER, PTR = (
    "f64", "f32", "i64", "i32", "i16", "i8", "bool", "ptrw", "void", "never", "ptr",
)

CODEGEN_TYPES = {
    "DOUBLE": F64, "double": F64,
    "F32": F32, "float": F32,
    "I64": I64, "i64": I64,
    "I32": I32, "i32": I32,
    "I16": I16, "i16": I16,
    "I8": I8, "i8": I8,
    "I1": BOOL, "i1": BOOL,
    "PTR": PTR, "ptr": PTR,
    "VOID": VOID, "void": VOID,
}

RUST_SCALARS = {
    "f64": F64, "c_double": F64,
    "f32": F32, "c_float": F32,
    "i64": I64, "u64": I64, "c_longlong": I64, "c_ulonglong": I64,
    "i32": I32, "u32": I32, "c_int": I32, "c_uint": I32, "char": I32,
    "i16": I16, "u16": I16, "c_short": I16, "c_ushort": I16,
    "i8": I8, "u8": I8, "c_char": I8, "c_schar": I8, "c_uchar": I8,
    "bool": BOOL,
    # Pointer-width integers. `c_long` is 64-bit on LP64 Unix and 32-bit on
    # wasm32, i.e. it tracks the pointer width on every target this matters for.
    "usize": PTRW, "isize": PTRW, "size_t": PTRW, "ssize_t": PTRW,
    "uintptr_t": PTRW, "intptr_t": PTRW, "c_long": PTRW, "c_ulong": PTRW,
    "()": VOID, "!": NEVER,
}


def split_top(text: str, sep: str = ",") -> list[str]:
    """Split on `sep` outside (), [], <>, {} and string literals."""
    out, depth, cur, i, in_str = [], 0, [], 0, False
    while i < len(text):
        ch = text[i]
        if in_str:
            cur.append(ch)
            if ch == "\\" and i + 1 < len(text):
                cur.append(text[i + 1])
                i += 2
                continue
            if ch == '"':
                in_str = False
        elif ch == '"':
            in_str = True
            cur.append(ch)
        elif ch in "([{<":
            depth += 1
            cur.append(ch)
        elif ch in ")]}>":
            # `->` inside a fn-pointer type is not a closing bracket.
            if ch == ">" and i > 0 and text[i - 1] == "-":
                cur.append(ch)
            else:
                depth -= 1
                cur.append(ch)
        elif ch == sep and depth == 0:
            out.append("".join(cur).strip())
            cur = []
        else:
            cur.append(ch)
        i += 1
    tail = "".join(cur).strip()
    if tail:
        out.append(tail)
    return out


def balanced(text: str, start: int, open_: str = "(", close: str = ")") -> int:
    """Index just past the bracket matching text[start] == open_."""
    depth, i, in_str = 0, start, False
    while i < len(text):
        ch = text[i]
        if in_str:
            if ch == "\\":
                i += 2
                continue
            if ch == '"':
                in_str = False
        elif ch == '"':
            in_str = True
        elif ch == open_:
            depth += 1
        elif ch == close:
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    return -1


RUST_SPECIAL = re.compile(r"""//[^\n]*|/\*|(?:br|r)(#*)"|['"]""")
BLOCK_MARK = re.compile(r"/\*|\*/")
STRING_TAIL = re.compile(r'[^"\\]*(?:\\.[^"\\]*)*"', re.S)
CHAR_LITERAL = re.compile(r"'(?:\\u\{[0-9a-fA-F]+\}|\\.|[^'\\\n])'")


def strip_comments(text: str) -> str:
    """Lex Rust source once and blank everything that is not code or an
    ordinary string literal: comments, char/byte literals, raw strings.
    Offsets and newlines are kept, so line numbers stay exact, and the
    bracket matching below only ever has to understand plain strings."""
    out = []
    start = pos = 0
    while m := RUST_SPECIAL.search(text, pos):
        i, pos = m.span()
        if text.startswith("/*", i):
            depth = 1
            while depth and (mark := BLOCK_MARK.search(text, pos)):
                depth += 1 if mark[0] == "/*" else -1
                pos = mark.end()
            if depth:
                pos = len(text)
        elif text[i] == "'":
            char = CHAR_LITERAL.match(text, i, i + 12)
            if not char:
                continue  # a lifetime
            if i and text[i - 1] == "b":
                i -= 1
            pos = char.end()
        elif (m[1] is not None and pos - i <= 70
              and (not i or not (text[i - 1].isalnum() or text[i - 1] == "_"))):
            close = '"' + m[1]
            end = text.find(close, pos)
            pos = len(text) if end < 0 else end + len(close)
        elif text[i] != "/":
            tail = STRING_TAIL.match(text, pos)
            pos = tail.end() if tail else len(text)
            continue
        out.append(text[start:i])
        span = text[i:pos]
        out.append(" " * len(span) if "\n" not in span else re.sub(r"[^\n]", " ", span))
        start = pos
    out.append(text[start:])
    return "".join(out)


CFG_TEST_RE = re.compile(r"#\[cfg\(test\)\]")


def strip_test_items(text: str) -> str:
    """Blank `#[cfg(test)]` items (inline test modules, test-only fns): their
    declarations and calls never reach a link. Offsets and newlines are kept."""
    if "#[cfg(test)]" not in text:
        return text
    out = list(text)
    for m in CFG_TEST_RE.finditer(text):
        brace = text.find("{", m.end())
        semi = text.find(";", m.end())
        if brace < 0 or (0 <= semi < brace):
            continue  # `#[cfg(test)] use ...;` / `mod x;` — nothing inline
        end = balanced(text, brace, "{", "}")
        if end < 0:
            continue
        for k in range(m.start(), end):
            if out[k] != "\n":
                out[k] = " "
    return "".join(out)


def line_of(text: str, offset: int) -> int:
    return text.count("\n", 0, offset) + 1


# ---------------------------------------------------------------------------
# Runtime side
# ---------------------------------------------------------------------------
@dataclass
class RustFn:
    name: str
    params: list[str]
    ret: str
    where: str


ALIAS_RE = re.compile(r"\btype\s+(\w+)\s*=\s*([^;]+);")
TRANSPARENT_RE = re.compile(
    r"#\[repr\(transparent\)\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?struct\s+(\w+)"
    r"\s*(?:\(\s*(?:pub(?:\([^)]*\))?\s+)?([^)]+?)\s*\)\s*;|\{\s*(?:pub(?:\([^)]*\))?\s+)?\w+\s*:\s*([^,}]+?)\s*,?\s*\})"
)
# A fieldless `#[repr(<int>)]` enum is that integer at the C ABI (for example
# `NapiTypedarrayType`, passed by value to `napi_create_typedarray`).
REPR_INT_ENUM_RE = re.compile(
    r"#\[repr\(\s*([iu](?:8|16|32|64|size))\s*\)\]\s*(?:#\[[^\]]*\]\s*)*"
    r"(?:pub(?:\([^)]*\))?\s+)?enum\s+(\w+)\s*\{"
)
EXTERN_FN_RE = re.compile(r'extern\s+"C(?:-unwind)?"\s+fn\s+(\w+)\s*\(')
EXPORT_NAME_RE = re.compile(r'#\[(?:unsafe\()?export_name\s*=\s*"([^"]+)"')


def codegen_sources() -> list[pathlib.Path]:
    # Codegen's own unit tests declare throwaway symbols; they never reach a link.
    return sorted(
        p
        for p in CODEGEN_SRC.rglob("*.rs")
        if not (p.name == "tests.rs" or p.name.endswith("_tests.rs") or "/tests/" in p.as_posix())
    )


def rust_sources() -> list[pathlib.Path]:
    return sorted(
        p
        for p in CRATES.rglob("*.rs")
        if "/target/" not in p.as_posix() and "/tests/fixtures/" not in p.as_posix()
    )


def parse_rust(files: dict[str, str]) -> tuple[dict[str, list[RustFn]], dict[str, set[str]]]:
    defs: dict[str, list[RustFn]] = defaultdict(list)
    aliases: dict[str, set[str]] = defaultdict(set)
    for path, raw in files.items():
        # Blanking comments and test items cannot introduce an ABI marker.
        # Alias-only files still contribute to signatures in other modules.
        if not (any(k in raw for k in ("#[repr(", "no_mangle", "export_name", "macro_rules!", "kind_entry!", "_entries!"))
                or ("type" in raw and re.search(r"\btype\b", raw))):
            continue
        text = strip_test_items(strip_comments(raw))
        for m in ALIAS_RE.finditer(text):
            aliases[m.group(1)].add(" ".join(m.group(2).split()))
        for m in TRANSPARENT_RE.finditer(text):
            inner = m.group(2) or m.group(3)
            if inner:
                aliases[m.group(1)].add(" ".join(inner.split()))
        for m in REPR_INT_ENUM_RE.finditer(text):
            close = balanced(text, m.end() - 1, "{", "}")
            body = text[m.end() : close - 1] if close > 0 else "("
            if "(" not in body and "{" not in body:
                aliases[m.group(2)].add(m.group(1))
        if "extern" in text:
            scan_extern_fns(text, lambda off: f"{path}:{line_of(text, off)}", defs)
        macros = expand_macros(text) if "macro_rules!" in text else []
        if any(k in text for k in ("kind_entry!", "_entries!", "closure_call_entry", "closure_call_text_entry")):
            macros.extend(expand_signature_macros(text))
        for where_off, expanded in macros:
            scan_extern_fns(expanded, lambda _off: f"{path}:{line_of(text, where_off)}", defs)
    return defs, aliases


def scan_extern_fns(text: str, where, defs: dict[str, list[RustFn]]) -> None:
    for m in EXTERN_FN_RE.finditer(text):
        # Attributes: the text between the previous item boundary and here.
        head_start = max(text.rfind("}", 0, m.start()), text.rfind(";", 0, m.start()))
        head = text[head_start + 1 : m.start()]
        export = EXPORT_NAME_RE.search(head)
        if not export and "no_mangle" not in head:
            continue
        name = export.group(1) if export else m.group(1)
        open_paren = m.end() - 1
        close = balanced(text, open_paren)
        if close < 0:
            continue
        params = []
        for p in split_top(text[open_paren + 1 : close - 1]):
            if ":" in p:
                params.append(" ".join(p.split(":", 1)[1].split()))
        rest = text[close : close + 400]
        rm = re.match(r"\s*->\s*(.+?)\s*(?:\{|where\b|;)", rest, re.S)
        ret = " ".join(rm.group(1).split()) if rm else "()"
        defs[name].append(RustFn(name, params, ret, where(m.start())))


MACRO_DEF_RE = re.compile(r"\bmacro_rules!\s*(\w+)\s*\{")
METAVAR_RE = re.compile(r"\$(\w+):(\w+)")
# `$( … )*` / `$( … ),*` repetitions: attribute pass-through in every macro
# this has to read, dropped from both the pattern and the expansion.
REPETITION_RE = re.compile(r"\$\((?:[^()]|\([^()]*\))*\)\s*[,;]?\s*[*+?]")


def macro_arms(text: str, body_start: int, body_end: int) -> list[tuple[str, str]]:
    """`(pattern) => { body }` arms of one `macro_rules!` body."""
    arms, i = [], body_start
    while True:
        m = re.compile(r"\s*[(\[{]").match(text, i)
        if not m or m.end() > body_end:
            return arms
        opener = text[m.end() - 1]
        closer = {"(": ")", "[": "]", "{": "}"}[opener]
        pat_end = balanced(text, m.end() - 1, opener, closer)
        arrow = re.compile(r"\s*=>\s*([(\[{])").match(text, pat_end)
        if pat_end < 0 or not arrow:
            return arms
        bo = arrow.group(1)
        body_close = balanced(text, arrow.end() - 1, bo, {"(": ")", "[": "]", "{": "}"}[bo])
        if body_close < 0:
            return arms
        arms.append((text[m.end() : pat_end - 1], text[arrow.end() : body_close - 1]))
        i = body_close
        semi = re.compile(r"\s*;").match(text, i)
        if semi:
            i = semi.end()


def arm_regex(pattern: str) -> re.Pattern | None:
    pattern = REPETITION_RE.sub(" ", pattern)
    out, pos = [], 0
    for m in METAVAR_RE.finditer(pattern):
        out.append(r"\s*".join(re.escape(t) for t in pattern[pos : m.start()].split()))
        # Identifiers cannot absorb commas/whitespace. Besides being more
        # accurate, bounding them avoids exponential backtracking when an
        # invocation has unsupported repeated arguments or long doc comments.
        fragment = r"[A-Za-z_]\w*" if m.group(2) == "ident" else r".+?"
        out.append(rf"\s*(?P<{m.group(1)}>{fragment})\s*")
        pos = m.end()
    out.append(r"\s*".join(re.escape(t) for t in pattern[pos:].split()))
    try:
        return re.compile(r"^\s*" + "".join(out) + r"\s*,?\s*$", re.S)
    except re.error:
        return None


def expand_macros(text: str) -> list[tuple[int, str]]:
    """Expand the local `macro_rules!` whose bodies define `extern "C" fn`s.

    Only the simple shape the runtime uses: literal tokens and `$name:frag`
    metavariables, matched against each invocation's argument text. Returns
    (invocation offset, expanded body) pairs."""
    out = []
    for md in MACRO_DEF_RE.finditer(text):
        body_end = balanced(text, md.end() - 1, "{", "}")
        if body_end < 0:
            continue
        arms = [(arm_regex(p), b, repeated_arm(p, b)) for p, b in macro_arms(text, md.end(), body_end - 1)]
        arms = [(rx, b, rep) for rx, b, rep in arms
                if (rx or rep) and ("no_mangle" in b or "export_name" in b)
                and EXTERN_FN_RE.search(b.replace("$", ""))]
        if not arms:
            continue
        for inv in re.finditer(rf"\b{md.group(1)}!\s*([(\[{{])", text):
            if inv.start() == md.start():
                continue
            o = inv.group(1)
            close = balanced(text, inv.end() - 1, o, {"(": ")", "[": "]", "{": "}"}[o])
            if close < 0:
                continue
            args = re.sub(r"#\[[^\]]*\]", " ", text[inv.end() : close - 1])
            for rx, body, rep in arms:
                if rep:
                    # `($($item),* $(,)?) => {$( body )*}`: one expansion per item.
                    item_rx, item_body = rep
                    items = [a for a in split_top_level(args) if a.strip()]
                    matches = [item_rx.match(a) for a in items]
                    if items and all(matches):
                        for am in matches:
                            out.append((inv.start(), substitute(item_body, am)))
                        break
                    continue
                am = rx.match(args) if rx else None
                if not am:
                    continue
                out.append((inv.start(), substitute(body, am)))
                break
    return out


def substitute(body: str, am: re.Match) -> str:
    expanded = REPETITION_RE.sub(" ", body)
    for var, val in sorted(am.groupdict().items(), key=lambda kv: -len(kv[0])):
        expanded = expanded.replace(f"${var}", val)
    return expanded


# An arm whose whole pattern is one comma-separated repetition, with an optional
# trailing `$(,)?`, and whose whole body repeats per item (`{$( … )*}`).
WHOLE_REPETITION_RE = re.compile(r"^\s*\$\((?P<item>.*)\)\s*,\s*\*\s*(?:\$\(\s*,\s*\)\s*\?)?\s*$", re.S)
WHOLE_BODY_REPETITION_RE = re.compile(r"^\s*\$\((?P<body>.*)\)\s*\*\s*$", re.S)


def repeated_arm(pattern: str, body: str) -> tuple[re.Pattern, str] | None:
    pm, bm = WHOLE_REPETITION_RE.match(pattern), WHOLE_BODY_REPETITION_RE.match(body)
    if not pm or not bm:
        return None
    item_rx = arm_regex(pm.group("item"))
    return (item_rx, bm.group("body")) if item_rx else None


def split_top_level(args: str) -> list[str]:
    """Split an invocation's argument text at commas outside brackets."""
    parts, depth, cur = [], 0, []
    for ch in args:
        if ch in "([{":
            depth += 1
        elif ch in ")]}":
            depth -= 1
        if ch == "," and depth == 0:
            parts.append("".join(cur)); cur = []
        else:
            cur.append(ch)
    parts.append("".join(cur))
    return parts


# One row of an array_entries!/string_entries! list:
#   `js_x_m_name / js_x_b_name = b"name", [own|any,] recv(a, ...) => body;`
PROTO_ENTRY_RE = re.compile(
    r"\b(\w+)\s*/\s*(\w+)\s*=\s*b\"[^\"]*\"\s*,\s*(?:(?:own|any)\s*,\s*)?\w+\(([^)]*)\)\s*=>"
)


def expand_signature_macros(text: str) -> list[tuple[int, str]]:
    """Read the two exported-entry forms the simple local expander cannot.

    kind_entry! carries its full signature at each (often cross-file) use.
    closure_call_entry! forwards to an @define arm and repeats typed args;
    derive those types from that arm, not a second hardcoded ABI signature.
    """
    out = []
    # array_entries!/string_entries! define a `$m / $b` pair of exported
    # entries per row, `$recv: f64` plus one `f64` per listed argument, `-> f64`
    # (fixed by the macro definitions; the rows carry only the argument names).
    for inv in re.finditer(r"\b(?:array|string)_entries!\s*\{", text):
        end = balanced(text, inv.end() - 1, "{", "}")
        if end < 0:
            raise ValueError("unterminated prototype-entry invocation")
        for row in PROTO_ENTRY_RE.finditer(text[inv.end():end - 1]):
            params = ", ".join(["recv: f64"] + [f"{a.strip()}: f64" for a in row.group(3).split(",") if a.strip()])
            for name in (row.group(1), row.group(2)):
                out.append((inv.start(), f'#[no_mangle] pub extern "C" fn {name}({params}) -> f64 {{}}'))

    for inv in re.finditer(r"\bkind_entry!\s*([({])", text):
        opener = inv.group(1)
        end = balanced(text, inv.end() - 1, opener, {"(": ")", "{": "}"}[opener])
        if end < 0:
            raise ValueError("unterminated kind_entry! invocation")
        args = text[inv.end():end - 1]
        # `kind_entry! { <exported name>, <Kind>, fn(<receiver>: ..) -> ret { body } }`
        match = re.match(r"\s*(\w+)\s*,\s*\w+\s*,\s*fn\s*(\(.*)", args, re.S)
        if match:
            out.append((inv.start(), '#[no_mangle] pub extern "C" fn ' + match.group(1) + match.group(2)))

    for md in MACRO_DEF_RE.finditer(text):
        if md.group(1) not in ("closure_call_entry", "closure_call_text_entry"):
            continue
        macro_name = md.group(1)
        end = balanced(text, md.end() - 1, "{", "}")
        arms = macro_arms(text, md.end(), end - 1)
        bodies = [b for p, b in arms if p.lstrip().startswith("@define")]
        if len(bodies) != 1:
            raise ValueError(f"{macro_name}! must have one signature-bearing @define arm")
        for inv in re.finditer(rf"\b{macro_name}!\s*\(", text):
            if md.start() <= inv.start() < end:
                continue  # internal forwarding arms, not exported entries
            close = balanced(text, inv.end() - 1)
            args = re.sub(r"#\[[^\]]*\]", " ", text[inv.end():close - 1])
            if macro_name == "closure_call_text_entry":
                match = re.fullmatch(r"\s*(\w+)\s*,\s*(\w+)\s*;\s*(.*?)\s*", args, re.S)
                if not match:
                    raise ValueError("unrecognized closure_call_text_entry! invocation")
                entry, slow, arg_text = match.groups()
                dispatch = slow
                names = [a.strip() for a in arg_text.split(",") if a.strip()]
            else:
                match = re.fullmatch(
                    r"\s*(?:unwind\s+)?(\w+)\s*,\s*(\w+)\s*,\s*(\w+)\s*,\s*(\d+)\s*;\s*(.*?)\s*", args, re.S)
                if not match:
                    raise ValueError("unrecognized closure_call_entry! invocation")
                entry, slow, dispatch, count, arg_text = match.groups()
                names = [a.strip() for a in arg_text.split(",") if a.strip()]
                if len(names) != int(count):
                    raise ValueError(f"{entry}: closure arity disagrees with argument list")
            body = bodies[0]
            # Expand the typed argument repetition before dropping attributes
            # and non-signature repetitions from the implementation body.
            body = re.sub(r"\$\(,\s*\$a:\s*([^$()]+)\)\*",
                          lambda m: "".join(f", {a}: {m.group(1).strip()}" for a in names), body)
            body = REPETITION_RE.sub(" ", body)
            for key, val in (("abi", '\"C\"'), ("entry", entry), ("slow", slow), ("dispatch", dispatch), ("plain", slow)):
                body = body.replace("$" + key, val)
            out.append((inv.start(), body))
    return out


PTR_PREFIX_RE = re.compile(r"^(\*\s*(mut|const)\b|&)")
FN_PTR_RE = re.compile(r'^(unsafe\s+)?(extern\s+"[^"]+"\s+)?fn\s*\(')


def classify(ty: str, aliases: dict[str, set[str]], depth: int = 0) -> str:
    t = " ".join(ty.split())
    if depth > 8:
        return f"?{t}"
    if t in RUST_SCALARS:
        return RUST_SCALARS[t]
    if PTR_PREFIX_RE.match(t) or FN_PTR_RE.match(t):
        return PTRW
    m = re.match(r"^(?:[\w:]+::)?(Option|NonNull|Box)\s*<(.+)>$", t)
    if m:
        if m.group(1) in ("NonNull", "Box"):
            return PTRW
        inner = classify(m.group(2), aliases, depth + 1)
        # Option<&T> / Option<NonNull<T>> / Option<fn> are pointer-sized by the
        # null-pointer optimization; any other Option is not an FFI scalar.
        return PTRW if inner == PTRW else f"?{t}"
    last = t.split("::")[-1]
    if last in RUST_SCALARS:
        return RUST_SCALARS[last]
    targets = aliases.get(last)
    if targets:
        classes = {classify(x, aliases, depth + 1) for x in targets}
        if len(classes) == 1:
            return classes.pop()
    return f"?{t}"


# ---------------------------------------------------------------------------
# Codegen side
# ---------------------------------------------------------------------------
@dataclass
class Decl:
    name: str
    params: list[str]
    ret: str
    where: str
    origin: str = "declare"


DECL_RE = re.compile(r"\.declare_function(?:_with_ret_attrs)?\s*\(")
PENDING_RE = re.compile(r"pending_declares\s*\.push\s*\(\s*\(")
CALL_RE = re.compile(r"\.call(_void)?\s*\(")
NATIVE_SIG_RE = re.compile(r"NativeModSig\s*\{")
NAME_LIT = re.compile(r'"([\w.$]+)"')

# `NativeModSig` kinds, as `lower_call/native_module_dispatch.rs` lowers them.
NATIVE_ARG = {
    "NA_F64": F64,
    "NA_F64_OR_HOLE": F64,
    "NA_STR": I64,
    "NA_PTR": I64,
    "NA_JSV": I64,
    "NA_VARARGS": I64,
}
NATIVE_RET = {
    "NR_GCPTR": I64, "NR_NULLABLE_GCPTR": I64, "NR_HANDLE_ID": I64, "NR_REFERENCE": I64,
    "NR_JS_VALUE": I64, "NR_PROMISE": I64, "NR_STR": I64,
    "NR_OBJ_FROM_JSON_STR": I64, "NR_BIGINT": I64, "NR_F64": F64,
    "NR_I32": I32, "NR_VOID": VOID, "NR_BOOL_I1": BOOL, "NR_BOOL_I32": I32,
}


def codegen_type(expr: str) -> str:
    e = expr.strip().strip('"').split("::")[-1]
    return CODEGEN_TYPES.get(e, f"?{expr.strip()}")


def type_list(text: str, at: int, expr: str) -> list[str] | None:
    """Types of `&[A, B]` / `vec![A, B]`, or of a `let x = &[..]` bound earlier."""
    expr = expr.strip()
    m = re.fullmatch(r"(?:&\s*|vec!\s*)\[(.*)\]", expr, re.S)
    if m:
        repeated = split_top(m.group(1), ";")
        if len(repeated) == 2:
            ty, count = repeated
            return [codegen_type(ty)] * int(count) if re.fullmatch(r"\d+", count) else None
        return [codegen_type(p) for p in split_top(m.group(1))]
    if re.fullmatch(r"\w+", expr):
        lets = list(re.finditer(rf"let\s+{expr}\s*(?::[^=]+)?=\s*(&\s*\[[^\]]*\])\s*;", text[max(0, at - 3000):at]))
        if lets:
            return type_list(text, at, lets[-1].group(1))
    return None


def names_for(text: str, at: int, expr: str) -> list[str] | None:
    """A literal name, or the literals of an enclosing `for f in [..]` loop."""
    expr = expr.strip()
    m = re.fullmatch(r'"([\w.$]+)"', expr)
    if m:
        return [m.group(1)]
    if re.fullmatch(r"\w+", expr):
        loops = list(re.finditer(rf"for\s+&?{expr}\s+in\s+&?\[([^\]]*)\]", text[max(0, at - 4000):at]))
        if loops:
            names = NAME_LIT.findall(loops[-1].group(1))
            if names:
                return names
    return None


def parse_codegen(files: dict[str, str]) -> tuple[list[Decl], dict[str, int]]:
    decls: list[Decl] = []
    skipped: dict[str, int] = defaultdict(int)
    # Read dispatcher-supplied trailing arguments from the emitter itself.
    # Today findPackageJSON adds source arity, which is not a JS argument slot.
    extra_params: dict[str, list[str]] = {}
    for raw in files.values():
        if "arg_types.push" not in raw:
            continue
        text = strip_test_items(strip_comments(raw))
        for match in re.finditer(r'if sig\.runtime == "(\w+)"\s*\{', text):
            end = balanced(text, match.end() - 1, "{", "}")
            body = text[match.end():end - 1] if end > 0 else ""
            types = re.findall(r"arg_types\.push\((\w+)\)", body)
            if types:
                extra_params[match.group(1)] = [codegen_type(t) for t in types]

    def add(origin, names, params, ret, where):
        for n in names:
            decls.append(Decl(n, params, ret, where, origin))

    for path, raw in files.items():
        if not any(k in raw for k in (".declare_function", "pending_declares", ".call", "NativeModSig")):
            continue
        text = strip_test_items(strip_comments(raw))
        for m in DECL_RE.finditer(text):
            o = m.end() - 1
            c = balanced(text, o)
            args = split_top(text[o + 1 : c - 1]) if c > 0 else []
            names = names_for(text, m.start(), args[0]) if len(args) >= 3 else None
            params = type_list(text, m.start(), args[2]) if len(args) >= 3 else None
            if not names or params is None:
                skipped["declare"] += 1
                continue
            add("declare", names, params, codegen_type(args[1]), f"{path}:{line_of(text, m.start())}")
        for m in PENDING_RE.finditer(text):
            o = m.end() - 1
            c = balanced(text, o)
            args = split_top(text[o + 1 : c - 1]) if c > 0 else []
            if len(args) < 3:
                skipped["pending_declare"] += 1
                continue
            nm = re.fullmatch(r'"([\w.$]+)"(?:\s*\.\s*to_string\(\)|\s*\.\s*into\(\))?', args[0].strip())
            params = type_list(text, m.start(), args[2])
            if not nm or params is None:
                skipped["pending_declare"] += 1
                continue
            add("pending_declare", [nm.group(1)], params, codegen_type(args[1]), f"{path}:{line_of(text, m.start())}")
        for m in CALL_RE.finditer(text):
            o = m.end() - 1
            c = balanced(text, o)
            args = split_top(text[o + 1 : c - 1]) if c > 0 else []
            void = m.group(1) is not None
            if void:
                if len(args) != 2:
                    skipped["call"] += 1
                    continue
                ret, name_expr, arg_expr = VOID, args[0], args[1]
            else:
                if len(args) != 3:
                    skipped["call"] += 1
                    continue
                ret, name_expr, arg_expr = codegen_type(args[0]), args[1], args[2]
            nm = re.fullmatch(r'"([\w.$]+)"', name_expr.strip())
            am = re.fullmatch(r"&\s*\[(.*)\]", arg_expr.strip(), re.S)
            if not nm or not am:
                skipped["call"] += 1
                continue
            params = []
            for tup in split_top(am.group(1)):
                tm = re.fullmatch(r"\(\s*(.*)\)", tup.strip(), re.S)
                parts = split_top(tm.group(1)) if tm else []
                params.append(codegen_type(parts[0]) if parts else f"?{tup}")
            add("call", [nm.group(1)], params, ret, f"{path}:{line_of(text, m.start())}")
        for m in NATIVE_SIG_RE.finditer(text):
            c = balanced(text, m.end() - 1, "{", "}")
            body = text[m.end() : c - 1] if c > 0 else ""
            rt = re.search(r'runtime:\s*"(\w+)"', body)
            ar = re.search(r"args:\s*&\s*\[([^\]]*)\]", body)
            rr = re.search(r"ret:\s*(\w+)", body)
            recv = re.search(r"has_receiver:\s*(true|false)", body)
            if not (rt and ar and rr and recv):
                skipped["native_table"] += 1
                continue
            params = [NATIVE_ARG.get(a.strip(), f"?{a.strip()}") for a in split_top(ar.group(1))]
            if recv.group(1) == "true":
                params = [I64] + params
            params.extend(extra_params.get(rt.group(1), []))
            add(
                "native_table", [rt.group(1)], params,
                NATIVE_RET.get(rr.group(1), f"?{rr.group(1)}"), f"{path}:{line_of(text, m.start())}",
            )
    return decls, skipped


# ---------------------------------------------------------------------------
# Comparison
# ---------------------------------------------------------------------------
def compare_slot(cg: str, rt: str, is_ret: bool) -> str | None:
    """Category for one parameter/return pair, or None when they agree."""
    if rt.startswith("?") or cg.startswith("?"):
        return "unclassified"
    if rt == NEVER:
        rt = VOID
    if is_ret and cg == VOID and rt != VOID:
        return "ret_ignored"
    if is_ret and cg != VOID and rt == VOID:
        return "ret_missing"
    if cg == rt:
        return None
    if cg == PTR and rt == PTRW:
        return None
    if cg == I64 and rt == PTRW:
        return "ptrw_as_i64"
    if cg == PTR and rt == I64:
        return "i64_as_ptr"
    floats = {F64, F32}
    if (cg in floats) != (rt in floats) or (cg in floats and rt in floats):
        return "class"
    # bool travels as i1 or i8 on every C ABI; anything wider reads undefined bits.
    if rt == BOOL and cg in (I8, BOOL):
        return None
    return "width"


@dataclass
class Report:
    entries: dict[str, list[dict]] = field(default_factory=lambda: defaultdict(list))
    declared: int = 0
    skipped: dict[str, int] = field(default_factory=dict)

    def add(self, cat: str, **info) -> None:
        self.entries[cat].append(info)


def definition_rank(where: str) -> tuple[int, int]:
    path = where.split(":", 1)[0]
    stub = 1 if "stub" in pathlib.PurePosixPath(path).name else 0
    order = ("perry-runtime/", "perry-stdlib/", "perry-ext-")
    crate = next((i for i, c in enumerate(order) if f"crates/{c}" in path), len(order))
    return (stub, crate)


def judge(rep: "Report", name: str, d: "Decl", shapes: dict) -> None:
    """Compare one declared shape of `name` against its runtime definitions."""
    # Several crates may define the symbol (a real implementation plus
    # link-only stubs for hosts that lack the feature). Any definition that
    # agrees is the one generated code links against in that build;
    # otherwise judge against the real one: non-stub first, runtime crates
    # before UI/host crates.
    if any(
        len(sp[0]) == len(d.params)
        and compare_slot(d.ret, sp[1], True) is None
        and all(compare_slot(c, r, False) is None for c, r in zip(d.params, sp[0]))
        for sp in shapes
    ):
        return
    def candidate_rank(item):
        (params, ret), definition = item
        # A platform implementation can agree on native targets yet still have
        # the pointer-width mismatch tracked by the wasm worklist. Prefer that
        # implementation over a different platform's genuinely incompatible ABI
        # (e.g. the ext-net i64 handle versus the legacy runtime f64 handle).
        native_agrees = len(params) == len(d.params) and all(
            category not in EVERY_TARGET
            for category in [compare_slot(d.ret, ret, True)]
            + [compare_slot(c, r, False) for c, r in zip(d.params, params)]
        )
        stub, crate = definition_rank(definition.where)
        return (stub, not native_agrees, crate)

    (rparams, rret), rf = min(shapes.items(), key=candidate_rank)
    base = dict(symbol=name, origin=d.origin, codegen=d.where, runtime=rf.where)
    if definition_rank(rf.where)[0] == 1:
        rep.add(
            "stub_signature",
            **base,
            detail=f"codegen {d.ret}({', '.join(d.params)}), "
            f"stub {rret}({', '.join(rparams)})",
        )
        return
    if len(d.params) != len(rparams):
        rep.add(
            "arity",
            **base,
            detail=f"codegen {len(d.params)} params, runtime {len(rparams)}",
        )
        return
    seen = set()
    cat = compare_slot(d.ret, rret, True)
    if cat:
        seen.add(cat)
        rep.add(cat, **base, detail=f"return: codegen {d.ret}, runtime {rf.ret} ({rret})")
    for i, (cg, rt) in enumerate(zip(d.params, rparams)):
        cat = compare_slot(cg, rt, False)
        if cat and cat not in seen:
            seen.add(cat)
            rep.add(cat, **base, detail=f"param {i}: codegen {cg}, runtime {rf.params[i]} ({rt})")


def check(codegen_files: dict[str, str], rust_files: dict[str, str]) -> Report:
    return check_declarations(codegen_files, *parse_rust(rust_files))


def check_declarations(codegen_files, defs, aliases) -> Report:
    decls, skipped = parse_codegen(codegen_files)
    rep = Report(skipped=dict(skipped))

    by_name: dict[str, list[Decl]] = defaultdict(list)
    for d in decls:
        by_name[d.name].append(d)
    rep.declared = len(by_name)

    for name, ds in sorted(by_name.items()):
        if name.startswith("llvm."):
            continue  # LLVM intrinsics: lowered by the backend, not linked
        decl_like = [d for d in ds if d.origin in ("declare", "pending_declare")]
        first = decl_like[0] if decl_like else ds[0]
        for other in decl_like[1:]:
            if (other.params, other.ret) != (first.params, first.ret):
                rep.add(
                    "decl_conflict",
                    symbol=name,
                    first=f"{first.ret}({', '.join(first.params)}) @ {first.where}",
                    other=f"{other.ret}({', '.join(other.params)}) @ {other.where}",
                )
        rfs = defs.get(name)
        if not rfs:
            rep.add("unresolved", symbol=name, codegen=first.where)
            continue
        shapes = {
            (tuple(classify(p, aliases) for p in rf.params), classify(rf.ret, aliases)): rf
            for rf in rfs
        }
        if len(shapes) > 1:
            rep.add(
                "def_conflict",
                symbol=name,
                definitions=[f"{s[1]}({', '.join(s[0])}) @ {rf.where}" for s, rf in shapes.items()],
            )
        # Every distinct shape is live somewhere: whichever declaration runs
        # first in a module wins, and each call instruction carries its own
        # function type (opaque pointers), so each one is judged.
        shapes_seen = []
        for d in ds:
            if (d.params, d.ret) in shapes_seen:
                continue
            shapes_seen.append((d.params, d.ret))
            judge(rep, name, d, shapes)
    return rep


# ---------------------------------------------------------------------------
# wasm32 runtime ABI table (#11378): the runtime's real signatures, as the
# wasm32 lowering needs them to adapt codegen's call sites.
# ---------------------------------------------------------------------------
WASM_ABI_TABLE = ROOT / "crates/perry-codegen/src/wasm32/runtime_abi.tsv"
# Crates linked into a WASI program. UI/host-only crates never are.
WASM_ABI_CRATES = ("perry-runtime/", "perry-runtime-static/", "perry-stdlib/", "perry-updater/", "perry-ext-")

SIGNED_BASES = {"i64", "i32", "i16", "i8", "isize", "c_int", "c_long", "c_longlong",
                "c_short", "c_schar", "ssize_t", "intptr_t", "c_char"}


def base_type(ty: str, aliases: dict[str, set[str]], depth: int = 0) -> str:
    """The Rust scalar a type reduces to (`*` for any pointer-like)."""
    t = " ".join(ty.split())
    if depth > 8:
        return t
    if PTR_PREFIX_RE.match(t) or FN_PTR_RE.match(t) or re.match(r"^(?:[\w:]+::)?(Option|NonNull|Box)\s*<", t):
        return "*"
    last = t.split("::")[-1]
    if last in RUST_SCALARS:
        return last
    targets = aliases.get(last)
    if targets:
        # One name may have several spellings (`type S = c_int;` in one module,
        # `#[repr(i32)] enum S` in another): they agree when their scalars do.
        bases = {base_type(x, aliases, depth + 1) for x in targets}
        if len(bases) == 1:
            return bases.pop()
        if "*" not in bases and len({b in SIGNED_BASES for b in bases}) == 1:
            return min(bases)
    return t


def wasm_token(ty: str, aliases: dict[str, set[str]]) -> str | None:
    """wasm32 ABI token for one runtime type, or None if unclassifiable.

    Tokens carry what an adapter needs: the IR type and, for integers that
    are narrower than codegen's i64, how to widen them back."""
    cls = classify(ty, aliases)
    if cls.startswith("?"):
        return None
    base = base_type(ty, aliases)
    if cls == PTRW:
        if base == "*":
            return "ptr"
        return "isize" if base in SIGNED_BASES else "usize"
    if cls in (I32, I16, I8):
        return f"{cls}{'s' if base in SIGNED_BASES else 'u'}"
    if cls == NEVER:
        return "void"
    return cls  # f64, f32, i64, bool, void


def emit_wasm_abi(rust_files: dict[str, str]) -> str:
    return wasm_abi_table(*parse_rust(rust_files))


def wasm_abi_table(defs, aliases) -> str:
    lines = [
        "# GENERATED by scripts/check/runtime_abi_check.py --emit-wasm-abi; do not edit.",
        "# The runtime's real extern \"C\" signatures as wasm32 sees them",
        "# (#11378): symbol<TAB>return<TAB>comma-separated params.",
    ]
    for name in sorted(defs):
        rfs = [rf for rf in defs[name] if any(f"crates/{c}" in rf.where for c in WASM_ABI_CRATES)]
        if not rfs:
            continue
        rf = min(rfs, key=lambda r: definition_rank(r.where))
        toks = [wasm_token(p, aliases) for p in rf.params]
        ret = wasm_token(rf.ret, aliases)
        if ret is None or any(t is None for t in toks):
            continue  # unclassifiable: the lowering leaves such calls alone
        lines.append(f"{name}\t{ret}\t{','.join(toks)}")
    if len(lines) == 3:
        raise ValueError("no WASI runtime ABI symbols found; refusing to emit an empty table")
    table = "\n".join(lines) + "\n"
    validate_wasm_abi_table(table)
    return table


TOKEN_IR = {
    "f64": "double", "f32": "float", "i64": "i64", "i32s": "i32", "i32u": "i32",
    "i16s": "i16", "i16u": "i16", "i8s": "i8", "i8u": "i8", "bool": "i1",
    "ptr": "ptr", "usize": "i32", "isize": "i32", "void": "void",
}


def validate_wasm_abi_table(table: str) -> None:
    """Reject tokens the wasm lowering cannot parse before writing the table."""
    for line in table.splitlines():
        if not line or line.startswith("#"):
            continue
        columns = line.split("\t")
        if len(columns) != 3:
            raise ValueError(f"runtime_abi.tsv: malformed generated line {line!r}")
        name, ret, params = columns
        for token in (ret, *(params.split(",") if params else ())):
            if token not in TOKEN_IR:
                raise ValueError(f"runtime_abi.tsv: unsupported token {token!r} for {name}")
IR_CALL_RE = re.compile(
    r"(?:^|\s)(?:(?:tail|musttail|notail) )?(?:call|invoke) (?:[a-z_]+cc |cc \d+ )?(\S+) @([\w.$]+)\("
)
IR_DECL_RE = re.compile(r"^declare (?:[^@]* )?(\S+) @([\w.$]+)\((.*?)\)", re.M)
IR_DEFINE_RE = re.compile(r"^define [^@]*@([\w.$\"]+)\(", re.M)


def check_ir(paths: list[pathlib.Path]) -> int:
    """Verify emitted wasm32 IR: every call/declare of a runtime symbol uses
    the runtime's real types (the adapter pass's invariant), and report
    external callees the table does not cover."""
    table = {}
    for line in WASM_ABI_TABLE.read_text().splitlines():
        if line and not line.startswith("#"):
            name, ret, params = (line.split("\t") + [""])[:3]
            table[name] = (TOKEN_IR[ret], [TOKEN_IR[p] for p in params.split(",") if p])
    bad, uncovered, calls = [], defaultdict(set), 0
    for path in paths:
        text = path.read_text(errors="replace")
        defined = {d.strip('"') for d in IR_DEFINE_RE.findall(text)}
        for m in IR_DECL_RE.finditer(text):
            ret, name, params = m.groups()
            if name in table:
                got = (ret, [p.strip() for p in split_top(params)] if params.strip() else [])
                if got != (table[name][0], table[name][1]):
                    bad.append(f"{path.name}: declare {name}: {got} vs runtime {table[name]}")
        for line in text.splitlines():
            for m in IR_CALL_RE.finditer(line):
                ret, name = m.groups()
                if name.startswith("llvm.") or name in defined:
                    continue
                if name not in table:
                    uncovered[name].add(path.name)
                    continue
                calls += 1
                o = line.index("(", m.end() - 1)
                c = balanced(line, o)
                args = [a.strip().split(" ", 1)[0] for a in split_top(line[o + 1 : c - 1])] if c > 0 else None
                if (ret, args) != table[name]:
                    bad.append(f"{path.name}: call {name}: {ret}({', '.join(args or [])}) vs runtime {table[name]}")
    print(f"runtime_abi_check --ir: {len(paths)} modules, {calls} runtime calls checked, "
          f"{len(bad)} mismatched, {len(uncovered)} external callees not in the table")
    for b in bad[:40]:
        print("  MISMATCH " + b)
    for name, files in sorted(uncovered.items()):
        print(f"  uncovered {name} ({len(files)} modules)")
    return 1 if bad else 0


def load(paths) -> dict[str, str]:
    out = {}
    for p in paths:
        try:
            # These keys feed crate-prefix and stub-ranking checks which
            # intentionally use '/'. Native Windows separators otherwise
            # make --emit-wasm-abi silently emit an empty signature table.
            out[p.relative_to(ROOT).as_posix()] = p.read_text(errors="replace")
        except OSError:
            pass
    return out


def summary(rep: Report) -> str:
    lines = [
        f"runtime_abi_check: {rep.declared} symbols named by codegen "
        f"(declarations, call sites, pending declares, native tables)",
        "  not checkable statically (non-literal name or types): "
        + ", ".join(f"{k} {v}" for k, v in sorted(rep.skipped.items())),
    ]
    for title, cats in (
        ("wrong on every target", EVERY_TARGET),
        ("wrong on wasm32 only", ILP32_ONLY),
        ("bookkeeping", BOOKKEEPING),
    ):
        lines.append(f"  {title}:")
        for c in cats:
            lines.append(f"    {c:<14} {len(rep.entries.get(c, [])):>5}")
    return "\n".join(lines)


# ---------------------------------------------------------------------------
# Self-test: every category must be reachable, and agreement must be silent.
# ---------------------------------------------------------------------------
def self_test() -> int:
    import contextlib
    import io
    import tempfile
    from unittest.mock import patch

    codegen = {
        "cg.rs": """
        fn d(m: &mut LlModule) {
            m.declare_function("ok_ptr", PTR, &[I64, DOUBLE]);
            m.declare_function("ok_alias", DOUBLE, &[PTR]);
            m.declare_function("class_bug", I64, &[I64]);
            m.declare_function("width_bug", I32, &[]);
            m.declare_function("arity_bug", VOID, &[I64]);
            m.declare_function("missing_ret", I32, &[]);
            m.declare_function("ignored_ret", VOID, &[]);
            m.declare_function("ptrw", I64, &[]);
            m.declare_function("i64ptr", VOID, &[PTR]);
            m.declare_function("nowhere", VOID, &[]);
            m.declare_function("odd", VOID, &[PTR]);
            m.declare_function("twice", VOID, &[I64]);
            m.declare_function("twice", VOID, &[I32]);
            m.declare_function("bool_ok", I8, &[]);
            m.declare_function("stubbed", I64, &[I64, I64]);
            m.declare_function(name, VOID, &[]);
            // m.declare_function("commented", VOID, &[]);
            for f in ["loop_a", "loop_b"] {
                m.declare_function(f, DOUBLE, &[DOUBLE]);
            }
            let shared = &[DOUBLE, DOUBLE];
            m.declare_function("let_bound", DOUBLE, shared);
            m.declare_function("macro_ok", DOUBLE, &[DOUBLE]);
            m.declare_function("macro_ptrw", I64, &[DOUBLE, DOUBLE]);
            m.declare_function("rep_two", I64, &[I64]);
            m.declare_function("rep_three", I64, &[I64]);
            ctx.pending_declares.push(("pend".to_string(), I64, vec![I64]));
            let r = blk.call(I64, "call_site", &[(DOUBLE, &x)]);
            blk.call_void("call_void_site", &[(I64, &h)]);
            blk.call(I64, dynamic_name, &args);
        }
        #[cfg(test)]
        mod tests {
            fn t(b: &mut Block) { let q = b'"'; let r = r#"a "} b"#; b.call_void("width_bug", &[(I64, "0")]); }
            fn u<'a>(x: &'a str) {}
        }
        const T: &[NativeModSig] = &[NativeModSig {
            module: "m", has_receiver: true, method: "x", class_filter: None,
            runtime: "native_row", args: &[NA_F64], ret: NR_F64,
        }];
        """,
    }
    rust = {
        "rt.rs": """
        #[repr(transparent)]
        pub struct JSValue { bits: u64 }
        pub type Handle = *mut u8;
        #[no_mangle] pub extern "C" fn ok_ptr(a: i64, b: f64) -> *mut Foo { todo!() }
        #[no_mangle] pub extern "C" fn ok_alias(h: Handle) -> f64 { 0.0 }
        #[no_mangle] pub extern "C" fn class_bug(v: JSValue) -> f64 { 0.0 }
        #[no_mangle] pub extern "C" fn width_bug() -> i64 { 0 }
        #[no_mangle] pub extern "C" fn arity_bug(a: i64, b: i64) {}
        #[no_mangle] pub extern "C" fn missing_ret() {}
        #[no_mangle] pub extern "C" fn ignored_ret() -> u32 { 0 }
        #[no_mangle] pub extern "C" fn ptrw() -> usize { 0 }
        #[unsafe(no_mangle)] pub unsafe extern "C" fn i64ptr(v: u64) {}
        #[no_mangle] pub extern "C" fn odd(v: SomeStruct) {}
        #[no_mangle] pub extern "C" fn twice(v: i64) {}
        #[no_mangle] pub extern "C" fn bool_ok() -> bool { true }
        #[no_mangle] pub extern "C" fn loop_a(v: f64) -> f64 { v }
        #[no_mangle] pub extern "C" fn loop_b(v: i64) -> f64 { 0.0 }
        #[no_mangle] pub extern "C" fn let_bound(a: f64, b: f64) -> f64 { a }
        #[no_mangle] pub extern "C" fn pend(v: *mut u8) -> usize { 0 }
        #[no_mangle] pub extern "C" fn call_site(v: f64) -> i64 { 0 }
        #[no_mangle] pub extern "C" fn call_void_site(v: i64) -> u32 { 0 }
        #[no_mangle] pub extern "C" fn native_row(h: i64, v: f64) -> f64 { 0.0 }
        pub extern "C" fn not_exported(v: f64) {}
        macro_rules! entry {
            ($(#[$meta:meta])* $name:ident => $target:path, $ret:ty) => {
                $(#[$meta])*
                #[no_mangle]
                pub extern "C" fn $name(a: f64, b: f64) -> $ret { $target(a, b) }
            };
        }
        entry!(
            /// a doc comment on the invocation
            macro_ptrw => super::join,
            *mut StringHeader
        );
        macro_rules! scalar { ($f:ident, $c:ident) => { #[no_mangle] pub extern "C" fn $f(v: f64) -> f64 { v } }; }
        scalar!(macro_ok, I8);
        macro_rules! fixed_entry {
            ($($name:ident = $n:literal),* $(,)?) => {$(
                /// one entry per count
                #[no_mangle]
                pub extern "C" fn $name(parts: *const u8) -> *mut StringHeader { fixed::<$n>(parts) }
            )*};
        }
        fixed_entry! {
            rep_two = 2,
            rep_three = 3,
        }
        """,
        "my_stubs.rs": """
        #[no_mangle] pub extern "C" fn stubbed() -> f64 { 0.0 }
        """,
        "rt2.rs": """
        #[no_mangle] pub extern "C" fn ignored_ret() -> u64 { 0 }
        """,
    }
    rep = check(codegen, rust)
    expect = {
        "class": {"class_bug", "loop_b"},
        "width": {"width_bug", "twice"},
        "arity": {"arity_bug"},
        "ret_missing": {"missing_ret"},
        "ret_ignored": {"ignored_ret", "call_void_site"},
        "ptrw_as_i64": {"ptrw", "pend", "macro_ptrw", "rep_two", "rep_three"},
        "i64_as_ptr": {"i64ptr"},
        "unresolved": {"nowhere"},
        "unclassified": {"odd"},
        "decl_conflict": {"twice"},
        "def_conflict": {"ignored_ret"},
        "stub_signature": {"stubbed"},
    }
    failures = []
    with patch(__name__ + ".strip_comments", wraps=strip_comments) as lex:
        check({"cg.rs": "fn unrelated() {}"}, {"rt.rs": "pub fn unrelated() {}"})
        if lex.called:
            failures.append("lexed files with no ABI syntax")

    kept = r'''extern "C" fn visible<'a>() { let s = "escaped \" // /*"; }'''
    for hidden in ("/* outer /* nested */\n tail */", 'br##"a "#\n"##', "b'\"'", r"'\u{1F600}'", "// line"):
        expected = "".join("\n" if c == "\n" else " " for c in hidden)
        if strip_comments(hidden + "\n" + kept) != expected + "\n" + kept:
            failures.append(f"Rust lexer changed offsets, newlines or following code after {hidden!r}")

    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        crates = root / "crates"
        cg = crates / "perry-codegen/src"
        rt = crates / "perry-runtime/src/lib.rs"
        cg.mkdir(parents=True)
        rt.parent.mkdir(parents=True)
        rt.write_text('#[no_mangle] pub extern "C" fn probe() -> u64 { 0 }')
        table = root / "runtime_abi.tsv"
        current = emit_wasm_abi({rt.relative_to(root).as_posix(): rt.read_text()})
        with patch.multiple(__name__, ROOT=root, CRATES=crates, CODEGEN_SRC=cg, WASM_ABI_TABLE=table), \
                patch.object(sys, "argv", ["abi", "--check-wasm-abi", "--check-native"]):
            for ret, stale in (("I64", False), ("I32", False), ("I64", True), ("I32", True)):
                (cg / "lib.rs").write_text(f'm.declare_function("probe", {ret}, &[]);')
                table.write_text("stale" if stale else current)
                err = io.StringIO()
                with patch(__name__ + ".parse_rust", wraps=parse_rust) as scan, \
                        contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(err):
                    status = main()
                if (scan.call_count != 1 or status != int(stale or ret == "I32")
                        or ("is stale" in err.getvalue()) != stale
                        or ('"probe"' in err.getvalue()) != (ret == "I32")):
                    failures.append(f"combined check: ret={ret}, stale={stale}, scans={scan.call_count}, {err.getvalue()}")
    try:
        validate_wasm_abi_table("probe\ti32\ti32\n")
        failures.append("unparseable wasm ABI tokens must fail table validation")
    except ValueError:
        pass
    for cat in CATEGORIES:
        got = {e["symbol"] for e in rep.entries.get(cat, [])}
        if got != expect.get(cat, set()):
            failures.append(f"{cat}: expected {sorted(expect.get(cat, set()))}, got {sorted(got)}")
    if rep.skipped != {"declare": 1, "call": 1}:
        failures.append(f"skipped: expected declare 1 + call 1, got {rep.skipped}")
    if rep.declared != 25:
        failures.append(f"declared: expected 25 symbols, got {rep.declared}")
    origins = {e["symbol"]: e["origin"] for c in CATEGORIES for e in rep.entries.get(c, []) if "origin" in e}
    for sym, origin in (("pend", "pending_declare"), ("call_void_site", "call"), ("loop_b", "declare")):
        if origins.get(sym) != origin:
            failures.append(f"origin of {sym}: expected {origin}, got {origins.get(sym)}")
    # A wasm-only pointer-width mismatch must not select a different host's
    # incompatible receiver and turn into a native register-class failure.
    platforms = check({"cg.rs": 'm.declare_function("address", I64, &[I64]);'}, {
        "crates/perry-runtime/src/net.rs":
            '#[no_mangle] pub extern "C" fn address(h: f64) -> *mut O {}',
        "crates/perry-ext-net/src/lib.rs":
            '#[no_mangle] pub extern "C" fn address(h: i64) -> *mut S {}',
    })
    if platforms.entries.get("class") or not platforms.entries.get("ptrw_as_i64"):
        failures.append("native-compatible platform must retain only the wasm pointer mismatch")

    rows = check({"cg.rs": """
        if sig.runtime == "js_module_find_package_json" {
            llvm_args.push((DOUBLE, double_literal(args.len() as f64)));
            arg_types.push(DOUBLE);
        }
        NativeModSig { runtime: "js_module_find_package_json", has_receiver: false,
                       args: &[NA_F64, NA_F64], ret: NR_F64 }
        NativeModSig { runtime: "rust_bool", has_receiver: true,
                       args: &[], ret: NR_BOOL_I1 }
        NativeModSig { runtime: "int_bool", has_receiver: true,
                       args: &[], ret: NR_BOOL_I32 }
    """}, {"rt.rs": """
        #[no_mangle] pub extern "C" fn js_module_find_package_json(a:f64,b:f64,n:f64)->f64 {}
        #[no_mangle] pub extern "C" fn rust_bool(h:i64)->bool {}
        #[no_mangle] pub extern "C" fn int_bool(h:i64)->i32 {}
    """})
    if any(rows.entries.values()):
        failures.append("native predicate widths and dispatcher-supplied source arity must agree")

    # Exercise Windows path spelling on EVERY host. A Linux-only test of a
    # real Path cannot catch str(relative_path) introducing backslashes.
    class WindowsSource:
        def relative_to(self, _root):
            return pathlib.PureWindowsPath(r"crates\perry-runtime\src\probe.rs")

        def read_text(self, **_kwargs):
            return '#[no_mangle] pub extern "C" fn js_path_probe(x: u64) -> u64 {}'

    loaded = load([WindowsSource()])
    if "crates/perry-runtime/src/probe.rs" not in loaded:
        failures.append("source keys must use forward slashes on Windows")
    else:
        table = emit_wasm_abi(loaded)
        if "js_path_probe\ti64\ti64\n" not in table:
            failures.append("Windows sources must contribute WASI ABI signatures")
    enums = emit_wasm_abi({"crates/perry-runtime/src/e.rs": """
        #[repr(i32)]
        #[derive(Clone, Copy)]
        pub enum Kind { A = 0, B = 1 }
        #[repr(u8)]
        pub enum Small { X, Y }
        #[repr(i32)]
        pub enum Payload { V(u64), W }
        #[no_mangle] pub unsafe extern "C" fn js_enum_probe(k: Kind, s: Small, n: usize) -> Kind {}
        #[no_mangle] pub unsafe extern "C" fn js_payload_probe(p: Payload) -> i32 {}
    """})
    if "js_enum_probe\ti32s\ti32s,i8u,usize\n" not in enums:
        failures.append("fieldless repr(int) enums must classify as their integer")
    twice = emit_wasm_abi({
        "crates/perry-runtime/src/a.rs": "pub type Status = c_int;",
        "crates/perry-runtime/src/b.rs": """
            #[repr(i32)]
            pub enum Status { Ok = 0 }
            #[no_mangle] pub extern "C" fn js_status_probe() -> Status {}
        """,
    })
    if "js_status_probe\ti32s\t\n" not in twice:
        failures.append("agreeing spellings of one integer type keep its signedness")
    if "js_payload_probe" in enums:
        failures.append("an enum with fields is not an FFI integer")
    try:
        emit_wasm_abi({})
        failures.append("empty WASI ABI emission must fail before overwriting the table")
    except ValueError:
        pass
    repeated = check({"cg.rs": 'm.declare_function("six", DOUBLE, &[DOUBLE; 6]);'}, {
        "rt.rs": '#[no_mangle] pub extern "C" fn six(a:f64,b:f64,c:f64,d:f64,e:f64,f:f64)->f64 {}',
    })
    if any(repeated.entries.values()):
        failures.append("repeated codegen types must retain their declared arity")
    if type_list("", 0, "&[I64; 0]") != [] or type_list("", 0, "&[I64; N]") is not None:
        failures.append("array repeats must handle zero and decline nonliteral counts")

    # Real macro sources are the contract: include their exported signatures,
    # and preserve the receiver's raw bits separately from the pointer width.
    macro_sources = load([
        CRATES / "perry-runtime/src/closure/dispatch/calln.rs",
        CRATES / "perry-runtime/src/closure/dispatch/calln_text.rs",
        CRATES / "perry-runtime/src/set.rs",
    ])
    macro_defs, _ = parse_rust(macro_sources)
    for arity in range(17):
        name = f"js_closure_call{arity}"
        entries = macro_defs.get(name, [])
        expected_params = ["*const ClosureHeader", "JsThis"] + ["f64"] * arity
        if len(entries) != 1 or entries[0].params != expected_params or entries[0].ret != "f64":
            failures.append(f"{name}: missing or incorrect macro signature: {entries}")
        text_name = f"{name}_text"
        text_entries = macro_defs.get(text_name, [])
        if (
            len(text_entries) != 1
            or text_entries[0].params != expected_params + ["*const std::ffi::c_char"]
            or text_entries[0].ret != "f64"
        ):
            failures.append(f"{text_name}: missing or incorrect macro signature: {text_entries}")
    for name, params, ret in (
        ("js_set_size__Set", ["*const SetHeader"], "u32"),
        ("js_set_has__Set", ["*const SetHeader", "f64"], "i32"),
    ):
        entries = macro_defs.get(name, [])
        if len(entries) != 1 or entries[0].params != params or entries[0].ret != ret:
            failures.append(f"{name}: incorrect kind-entry signature: {entries}")
    proto_defs, _ = parse_rust({"proto.rs": """
        array_entries! {
            js_array_m_probe0 / js_array_b_probe0 = b"probe", recv() => { UNDEFINED };
            js_array_m_probe2 / js_array_b_probe2 = b"probe", recv(a, b) => { UNDEFINED };
        }
        string_entries! {
            js_string_m_probe1 / js_string_b_probe1 = b"probe", own, recv(a) => probe(recv, a);
        }
    """})
    for name, arity in (("js_array_m_probe0", 0), ("js_array_b_probe0", 0), ("js_array_m_probe2", 2),
                        ("js_array_b_probe2", 2), ("js_string_m_probe1", 1), ("js_string_b_probe1", 1)):
        entries = proto_defs.get(name, [])
        if len(entries) != 1 or entries[0].params != ["f64"] * (1 + arity) or entries[0].ret != "f64":
            failures.append(f"{name}: incorrect prototype-entry signature: {entries}")
    if failures:
        print("runtime_abi_check self-test FAILED:", file=sys.stderr)
        for f in failures:
            print(f"  - {f}", file=sys.stderr)
        return 1
    print("runtime_abi_check self-test: OK (every category reachable, agreement silent)")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--list", metavar="CATEGORY", choices=CATEGORIES)
    ap.add_argument("--json", metavar="PATH")
    ap.add_argument("--self-test", action="store_true")
    ap.add_argument("--check-native", action="store_true",
                    help="fail on native ABI mismatches or unclassified signature types")
    ap.add_argument("--ir", nargs="+", metavar="LL",
                    help="verify emitted wasm32 .ll files against the runtime ABI table")
    ap.add_argument("--emit-wasm-abi", action="store_true",
                    help=f"regenerate {WASM_ABI_TABLE.relative_to(ROOT)}")
    ap.add_argument("--check-wasm-abi", action="store_true",
                    help="fail if the checked-in wasm32 ABI table is stale")
    args = ap.parse_args()
    if args.self_test:
        return self_test()
    if args.ir:
        return check_ir([pathlib.Path(p) for p in args.ir])
    defs, aliases = parse_rust(load(rust_sources()))
    stale = False
    if args.emit_wasm_abi or args.check_wasm_abi:
        table = wasm_abi_table(defs, aliases)
        if args.emit_wasm_abi:
            WASM_ABI_TABLE.parent.mkdir(parents=True, exist_ok=True)
            WASM_ABI_TABLE.write_text(table)
            print(f"wrote {WASM_ABI_TABLE.relative_to(ROOT)} ({table.count(chr(10)) - 3} symbols)")
            return 0
        current = WASM_ABI_TABLE.read_text() if WASM_ABI_TABLE.exists() else ""
        stale = current != table
        if stale:
            print(f"{WASM_ABI_TABLE.relative_to(ROOT)} is stale; regenerate with "
                  "scripts/check/runtime_abi_check.py --emit-wasm-abi", file=sys.stderr)
        else:
            print(f"{WASM_ABI_TABLE.relative_to(ROOT)} is current")
        if not args.check_native:
            return int(stale)
    rep = check_declarations(load(codegen_sources()), defs, aliases)
    print(summary(rep))
    if args.list:
        for e in rep.entries.get(args.list, []):
            print("  " + json.dumps(e))
    if args.json:
        pathlib.Path(args.json).write_text(
            json.dumps({c: rep.entries.get(c, []) for c in CATEGORIES}, indent=1) + "\n"
        )
    if args.check_native:
        failures = [e for category in (*EVERY_TARGET, "unclassified")
                    for e in rep.entries.get(category, [])]
        for entry in failures:
            print("  " + json.dumps(entry), file=sys.stderr)
        return int(stale or bool(failures))
    return 0


if __name__ == "__main__":
    sys.exit(main())
