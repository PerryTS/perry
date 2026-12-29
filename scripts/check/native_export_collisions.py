#!/usr/bin/env python3
"""Ratchet duplicate unmangled exports in runtime, stdlib and native bindings.

Source inventory (all features/targets), not a claim that every recorded pair
co-links. Existing feature-gated providers are recorded by symbol AND location;
a new provider or a baseline increase fails. `macro_rules!` invocations that can
declare an export are expanded; one that cannot be expanded is an error.
No build products, runtime storage, or dependency resolution are changed.
"""
from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

from baseline_path import path_at

ROOT = Path(__file__).resolve().parents[2]
BASELINE = "scripts/check/baselines/native_export_collisions.json"
# Block comments nest; a deeper one leaves its `/*` behind and fails below.
_COMMENT = r"/\*(?:[^*/]|\*(?!/)|/(?!\*))*\*/"
for _ in range(3):
    _COMMENT = r"/\*(?:[^*/]|\*(?!/)|/(?!\*)|" + _COMMENT + r")*\*/"
# Strings remain indivisible tokens so prose cannot manufacture attributes, and
# punctuation is joined as rustc joins it, because one `tt` binds one token.
TOKEN = re.compile(
    r"\s+|//[^\n]*|" + _COMMENT
    + r"""|(?P<token>(?:b|c)?r(?P<h>\#*)"[\s\S]*?"(?P=h)|(?:b|c)?"(?:[^"\\]|\\[\s\S])*\""""
    + r"""|b?'(?:[^'\\]|\\(?:u\{[0-9A-Fa-f_]+\}|x[0-9A-Fa-f]{2}|[\s\S]))'|'[^\W\d]\w*"""
    + r"""|(?:r\#)?[^\W\d]\w*|\d[\d_]*(?:\.\d[\d_]*)?(?:[eE][+-]?\d[\d_]*)?\w*"""
    + r"""|\.\.[.=]|<<=|>>=|::|=>|->|\.\.|&&|\|\||<<|>>|[-+*/%^&|=!<>]=|\S)""")
IDENT = re.compile(r"(?:r#)?[^\W\d]\w*")
LITERAL = re.compile(r"""(?:b|c)?(?:r\#*)?"|b?'.*'$|\d|(?:true|false)$""", re.S)
ITEMS = ("const", "static", "use", "type", "fn", "struct", "enum", "union", "mod", "trait", "impl", "extern",
         "macro_rules")
ENDS = {"(": ")", "[": "]", "{": "}"}
MAX_DEPTH = 256  # the highest `recursion_limit` of the scanned crates


def tokens(source):
    out, end = [], 0
    for m in TOKEN.finditer(source):
        if m.start() != end:
            raise ValueError(f"cannot tokenize source at {end}")
        end = m.end()
        token = m.group("token")
        if token is not None:
            if token == "/" and source.startswith("/*", m.start()):
                raise ValueError("unsupported block comment")
            out.append(token)
    return out


def pairs(ts):
    """The index of each opening delimiter's closing one."""
    out, stack = {}, []
    for i, t in enumerate(ts):
        if t in ENDS:
            stack.append(i)
        elif t in (")", "]", "}"):
            if not stack or ENDS[ts[stack[-1]]] != t:
                raise ValueError("unbalanced token tree")
            out[stack.pop()] = i
    if stack:
        raise ValueError("unterminated token tree")
    return out


def split_top_level(ts, sep=","):
    close, parts, start, i = pairs(ts), [], 0, 0
    while i < len(ts):
        if ts[i] == sep:
            parts.append(ts[start:i])
            start = i + 1
        i = close.get(i, i) + 1
    return parts + [ts[start:]] if start < len(ts) else parts


def cfg_without_tests(expr):
    """Three-valued cfg evaluation: test=false, platform/features unknown."""
    if expr == ["test"]:
        return False
    if len(expr) >= 3 and expr[1] == "(" and expr[-1] == ")":
        parts = [cfg_without_tests(part) for part in split_top_level(expr[2:-1])]
        if expr[0] == "not" and len(parts) == 1:
            return None if parts[0] is None else not parts[0]
        if expr[0] == "all":
            return False if False in parts else (True if all(v is True for v in parts) else None)
        if expr[0] == "any":
            return True if True in parts else (False if all(v is False for v in parts) else None)
    return None


def production_tokens(ts):
    """Remove cfg(test) items, including inline modules and test-only stubs.

    Also returns the out-of-line test modules as (name, `#[path]` or None)."""
    close, out, test_modules, i = pairs(ts), [], [], 0
    attributes = []  # where the run of attributes ending `out` starts each one
    while i < len(ts):
        if ts[i] == "#" and ts[i + 1:i + 2] == ["["]:
            end = close[i + 1]
            if ts[i + 2:i + 4] == ["cfg", "("] and cfg_without_tests(ts[i + 4:end - 1]) is False:
                # The item's other attributes may sit on either side of the cfg.
                j, module_path = end + 1, None
                for start in reversed(attributes):
                    if out[start + 2:start + 4] == ["path", "="]:
                        module_path = json.loads(out[start + 4])
                    del out[start:]
                attributes, in_item = [], None
                while j < len(ts):
                    if ts[j] == "#" and ts[j + 1] == "[":
                        if ts[j + 2:j + 4] == ["path", "="]:
                            module_path = json.loads(ts[j + 4])
                        j = close[j + 1] + 1
                        continue
                    if ts[j] == "mod" and ts[j + 2:j + 3] == [";"]:
                        test_modules.append((ts[j + 1], module_path))
                    if ts[j] in ("}", ")", "]"):
                        break  # a trailing expression or match arm
                    if in_item is None:
                        in_item = ts[j] in ITEMS or ts[j] in ("pub", "unsafe", "async")
                    done = ts[j] in (";", "{") or ts[j] == "," and not in_item
                    j = close.get(j, j) + 1
                    if done:
                        break
                i = j
                continue
            attributes.append(len(out))
            out += ts[i:end + 1]
            i = end + 1
            continue
        attributes = []
        out.append(ts[i])
        i += 1
    return out, test_modules


class Macro:
    """One `macro_rules!` definition; `arms` parses on first expansion."""

    def __init__(self, crate, path, body, shared=False, origin=None, local=False):
        self.crate, self.path, self.body, self.shared = crate, path, body, shared
        self.local = local  # defined in a function, so visible in its file only
        self.origin = origin or (crate, path)  # a rename's `crate` and `path` are those of its `use`
        self._arms = None

    @property
    def arms(self):
        if self._arms is None:
            ts, close, arms, i = self.body, pairs(self.body), [], 0
            while i < len(ts):
                end = close.get(i)
                if end is None or ts[end + 1:end + 2] != ["=>"] or end + 2 not in close:
                    raise ValueError(f"{self.path}: unsupported macro arm")
                arms.append((parse_matcher(ts[i + 1:end]), parse_body(ts[end + 3:close[end + 2]])))
                i = close[end + 2] + 1
                if ts[i:i + 1] == [";"]:
                    i += 1
            self._arms = arms
        return self._arms


def macro_definitions(ts, crate="", path=""):
    """The macros `ts` defines, by name, and `ts` without their definitions."""
    definitions, rest, i, close, blocks = defaultdict(list), [], 0, None, []
    while i < len(ts):
        if ts[i] == "macro_rules" and ts[i + 1] == "!":
            close = close or pairs(ts)
            end = close[i + 3]
            item = next((k for k in range(len(rest), 0, -1) if rest[k - 1] in (";", "{", "}")), 0)
            shared = "macro_export" in rest[item:]
            definitions[ts[i + 2]].append(Macro(crate, path, ts[i + 4:end], shared, local=not all(blocks)))
            rest.append(";")
            i = end + 1
        else:
            if ts[i] == "{":
                blocks.append(i > 1 and ts[i - 2] == "mod")
            elif ts[i] == "}" and blocks:
                blocks.pop()
            rest.append(ts[i])
            i += 1
    return definitions, rest


def repetition(ts, end):
    """(separator, operator, next index) after a `$( ... )` closing at `end`."""
    k, sep = end + 1, None
    if ts[k:k + 1] and ts[k] not in ("*", "+", "?"):
        sep, k = ts[k], k + 1
    if ts[k:k + 1] not in (["*"], ["+"], ["?"]):
        raise ValueError("unsupported macro repetition")
    return sep, ts[k], k + 1


def parse_matcher(ts):
    """A macro_rules matcher as nodes: ("lit", tok), ("frag", name, kind),
    ("group", open, nodes) and ("rep", nodes, separator, op)."""
    close, nodes, i = pairs(ts), [], 0
    while i < len(ts):
        if ts[i] == "$" and ts[i + 1:i + 2] == ["("]:
            end = close[i + 1]
            sep, op, after = repetition(ts, end)
            nodes.append(("rep", parse_matcher(ts[i + 2:end]), sep, op))
            i = after
        elif ts[i] == "$" and ts[i + 2:i + 3] == [":"]:
            if ts[i + 3] not in FRAGMENTS:
                raise ValueError(f"unsupported macro fragment {ts[i + 3]}")
            nodes.append(("frag", ts[i + 1], ts[i + 3]))
            i += 4
        elif ts[i] == "$":
            raise ValueError("unsupported macro matcher")
        elif i in close:
            nodes.append(("group", ts[i], parse_matcher(ts[i + 1:close[i]])))
            i = close[i] + 1
        else:
            nodes.append(("lit", ts[i]))
            i += 1
    return nodes


def parse_body(ts):
    """A macro_rules body as tokens, ("var", name) and
    ("rep", nodes, separator, variables it repeats over)."""
    close, nodes, i = pairs(ts), [], 0
    while i < len(ts):
        if ts[i] == "$" and ts[i + 1] == "(":
            end = close[i + 1]
            sep, _, after = repetition(ts, end)
            inner = parse_body(ts[i + 2:end])
            names = {n for node in inner if not isinstance(node, str)
                     for n in ([node[1]] if node[0] == "var" else node[3])}
            nodes.append(("rep", inner, sep, names))
            i = after
        elif ts[i] == "$":
            nodes.append(("var", ts[i + 1]))
            i += 2
        else:
            nodes.append(ts[i])
            i += 1
    return nodes


def scan_expr(ts, close, i, end):
    start = i
    while i < end and ts[i] not in (",", ";", "=>"):
        operand = i == start or not (IDENT.fullmatch(ts[i - 1]) or LITERAL.match(ts[i - 1])
                                     or ts[i - 1] in (")", "]", "}", "?")) or ts[i - 1] in ("move", "return")
        if ts[i] == "|" and operand:  # closure parameters
            i += 1
            while i < end and ts[i] != "|":
                i = close.get(i, i) + 1
            i += 1
        elif ts[i] == "::" and ts[i + 1:i + 2] == ["<"]:
            i = scan_angles(ts, close, i + 1, end)
            if i is None:
                return None
        else:
            i = close.get(i, i) + 1
    return i if start < i <= end else None


def scan_angles(ts, close, i, end):
    depth = 0
    while i < end:
        depth += {"<": 1, "<<": 2, ">": -1, ">>": -2}.get(ts[i], 0)
        i = close.get(i, i) + 1
        if depth <= 0:
            return i
    return None


def scan_type(ts, close, i, end):
    """A `ty` or `path` fragment: up to a token rustc lets follow one."""
    start = i
    while i < end and ts[i] not in (",", ";", "=", "=>", "|", ":", ">", ">>", "{", "as", "where", "$"):
        complete = i > start and (ts[i - 1] in (")", "]", ">", ">>") or
                                  bool(IDENT.fullmatch(ts[i - 1])) and ts[i - 1] not in ("const", "mut", "dyn"))
        if ts[i] == "[" and complete or complete and ts[i - 1] != "extern" and LITERAL.match(ts[i]):
            break
        i = scan_angles(ts, close, i, end) if ts[i] == "<" else close.get(i, i) + 1
        if i is None:
            return None
    return i if i > start else None


def scan_item(ts, close, i, end):
    start = i
    while i < end and ts[i] == "#" and ts[i + 1] == "[":
        i = close[i + 1] + 1
    # The value of these items may itself contain a braced block.
    semicolon = None
    while i < end:
        if semicolon is None and ts[i] in ITEMS:
            if not (ts[i] == "const" and ts[i + 1] in ("fn", "unsafe", "extern")):
                semicolon = ts[i] in ("const", "static", "use", "type")
        done = ts[i] == ";" or ts[i] == "{" and not semicolon
        i = close.get(i, i) + 1
        if done:
            return i if i > start else None
    return None


def scan_until(*stops):
    def scan(ts, close, i, end):
        start = i
        while i < end and ts[i] not in stops:
            i = close.get(i, i) + 1
        return i if i > start else None
    return scan


def scan_vis(ts, close, i, end):
    if i < end and ts[i] == "pub":
        i += 1
        if i < end and ts[i] == "(" and ts[i + 1] in ("crate", "super", "self", "in"):
            i = close[i] + 1
    return i


def scan_one(accept):
    return lambda ts, close, i, end: close.get(i, i) + 1 if i < end and accept(ts[i]) else None


def scan_literal(ts, close, i, end):
    k = i + 1 if ts[i:i + 1] == ["-"] else i
    return k + 1 if k < end and LITERAL.match(ts[k]) else None


# Each fragment kind maps to a scanner returning the index after it, or None.
FRAGMENTS = {
    "ident": scan_one(lambda t: IDENT.fullmatch(t) and t != "_"),
    "lifetime": scan_one(lambda t: re.fullmatch(r"'\w+", t)),
    "tt": scan_one(lambda t: True),
    "block": scan_one(lambda t: t == "{"),
    "literal": scan_literal,
    "expr": scan_expr, "expr_2021": scan_expr,
    "ty": scan_type, "path": scan_type,
    "item": scan_item, "vis": scan_vis,
    "meta": scan_until(","), "stmt": scan_until(";"),
    "pat": scan_until(",", "=", "=>", "if", "in"),
    "pat_param": scan_until(",", "=", "=>", "|", "if", "in"),
}


class Opaque(str):
    """A one-token path, expression or type a macro captured: a later macro
    sees a fragment there, not the keyword it spells (`builtin!(export, 1)`)."""


def match_nodes(nodes, ts, close, i, end, binds):
    """Match `nodes` against ts[i:end]; the index after the match, or None.

    A fragment binds its token list and a repetition the list of its rounds'
    bindings. Repetitions are greedy without backtracking, as rustc rejects
    the ambiguity that would need it.
    """
    for node in nodes:
        kind = node[0]
        if kind == "lit":
            if i >= end or ts[i] != node[1] or isinstance(ts[i], Opaque):
                return None
            i += 1
        elif kind == "frag":
            j = FRAGMENTS[node[2]](ts, close, i, end)
            if j is None:
                return None
            opaque = j - i == 1 and node[2] in ("path", "expr", "expr_2021", "ty")
            binds[node[1]] = [Opaque(ts[i])] if opaque else ts[i:j]
            i = j
        elif kind == "group":
            if i >= end or ts[i] != node[1] or match_nodes(node[2], ts, close, i + 1, close[i], binds) != close[i]:
                return None
            i = close[i] + 1
        else:
            _, inner, sep, op = node
            rounds, at = [], i
            while at < end:
                trial = {}
                j = match_nodes(inner, ts, close, at, end, trial)
                if j is None or j == at:
                    break
                rounds.append(trial)
                i = at = j
                if op == "?":
                    break
                if sep is not None:
                    if at >= end or ts[at] != sep:
                        break
                    at += 1
            if op == "+" and not rounds:
                return None
            for name in fragment_names(inner):
                binds[name] = ("rounds", [r[name] for r in rounds])
    return i


def fragment_names(nodes):
    for node in nodes:
        if node[0] == "frag":
            yield node[1]
        elif node[0] in ("group", "rep"):
            yield from fragment_names(node[2] if node[0] == "group" else node[1])


def transcribe(nodes, binds, crate, out):
    for node in nodes:
        if isinstance(node, str):
            out.append(node)
        elif node[0] == "var":
            value = binds.get(node[1])
            if node[1] == "crate":
                out.append("$crate=" + crate)
            elif value is None:
                out += ["$", node[1]]  # belongs to a macro this body defines
            elif isinstance(value, tuple):
                raise ValueError(f"${node[1]} is still repeating")
            else:
                out += value
        else:
            _, inner, sep, names = node
            repeated = {n: binds[n][1] for n in names if isinstance(binds.get(n), tuple)}
            counts = {len(rounds) for rounds in repeated.values()}
            if len(counts) != 1:
                raise ValueError("unsupported repetition in a macro body")
            for k in range(counts.pop()):
                if k and sep is not None:
                    out.append(sep)
                transcribe(inner, {**binds, **{n: rounds[k] for n, rounds in repeated.items()}}, crate, out)
    return out


def expand(macro, args):
    """The first matching arm's transcription, or None when no arm matches."""
    close = pairs(args)
    for matcher, body in macro.arms:
        binds = {}
        if match_nodes(matcher, args, close, 0, len(args), binds) == len(args):
            return transcribe(body, binds, macro.origin[0], [])
    return None


def invocations(ts):
    """Every `path::name!` as (index of name, qualifying segments)."""
    for i in range(len(ts) - 2):
        if ts[i + 1] == "!" and ts[i + 2] in ENDS and IDENT.fullmatch(ts[i]):
            segments, k = [], i
            while k >= 2 and ts[k - 1] == "::":
                segments.insert(0, ts[k - 2])
                k -= 2
            yield i, segments


# Macros from outside the workspace that never invoke an argument by its name,
# and the keywords that may precede `!(`.
INERT = frozenset("""
    addr_of addr_of_mut asm assert assert_eq assert_ne concat dbg debug_assert debug_assert_eq debug_assert_ne eprint
    eprintln format format_args json matches offset_of panic print println stringify thread_local todo unimplemented
    unreachable vec write writeln if in match return while
""".split())


def renames(ts):
    """The (name, other) of each `use name as other`."""
    in_use = False
    for i, token in enumerate(ts):
        in_use = token == "use" or in_use and token != ";"
        if in_use and token == "as":
            yield ts[i - 1], ts[i + 1]


EXPORT = re.compile(r"\b(?:no_mangle|export_name)\b")
ALIAS = re.compile(r"\buse\s+(?:::)?(\w+)\s+as\s+(\w+)")


class Workspace:
    """The macros of every crate, and which of them can declare an export."""

    def __init__(self, crates):
        """`crates` maps a crate name to its {path: source}."""
        self.crates, self.by_name, self.aliases = crates, defaultdict(list), defaultdict(dict)
        self.resolved = {}
        self.idents = {name.replace("-", "_"): name for name in crates}
        for crate, sources in crates.items():
            for path, source in sources.items():
                for target, alias in ALIAS.findall(source) if " as " in source else ():
                    if target in self.idents:
                        self.aliases[crate][alias] = self.idents[target]
                if "macro_rules" in source:
                    for name, macros in macro_definitions(production_tokens(tokens(source))[0], crate, path)[0].items():
                        self.by_name[name] += macros
        self.define_renames()
        # A macro can export when its body has an export attribute, or names a
        # macro that can: to invoke it, or to pass it on.
        users, self.exporting, self.exporting_names, pending = defaultdict(list), set(), set(), []
        for name, macros in self.by_name.items():
            for macro in macros:
                named = {t for i, t in enumerate(macro.body) if not i or macro.body[i - 1] != "$"}
                if named & {"no_mangle", "export_name"}:
                    pending.append((name, macro))
                for used in named & self.by_name.keys():
                    users[used].append((name, macro))
        while pending:
            name, macro = pending.pop()
            self.exporting.add(macro)
            if name not in self.exporting_names:
                self.exporting_names.add(name)
                pending += users[name]
        self.names = re.compile(r"\b(?:%s)\b" % "|".join(sorted(self.exporting_names) or ["(?!)"]))

    def define_renames(self):
        """Define each macro also under the names a `use` gives it."""
        found = [(crate, path, *pair) for crate, sources in self.crates.items() for path, source in sources.items()
                 if any(name in self.by_name for name in re.findall(r"(\w+)\s+as\s", source))
                 for pair in renames(tokens(source))]
        seen, size = set(), -1
        while size != len(seen):  # a renamed macro can be renamed again
            size = len(seen)
            for crate, path, name, other in found:
                for m in list(self.by_name.get(name, ())):
                    key = (path, other, m.origin, id(m.body))
                    if (m.crate == crate or m.shared) and key not in seen:
                        seen.add(key)
                        self.by_name[other].append(Macro(crate, path, m.body, m.shared, m.origin))

    def resolve(self, name, segments, contexts):
        """The definitions `name!` may mean, nearest scope first."""
        if name not in self.by_name:
            return []
        key = (name, *segments, *contexts)
        if key not in self.resolved:
            self.resolved[key] = self.lookup(name, segments, contexts)
        return self.resolved[key]

    def lookup(self, name, segments, contexts):
        macros = self.by_name[name]
        for crate, path in contexts:
            for segment in segments:
                if segment.startswith("$crate="):
                    crate = segment[7:]
                else:
                    crate = self.aliases[crate].get(segment) or self.idents.get(segment) or crate
            local = [m for m in macros if m.crate == crate and (m.path == path or not m.local)]
            if not segments:
                scope = Path(path).with_suffix("")
                for parent in (scope, *scope.parents):
                    near = [m for m in local if m.path == path or
                            Path(m.path).with_suffix("") in (parent, parent / "mod", parent / "lib")]
                    if near:
                        return near
            if local:
                return local
        return [m for m in macros if m.shared]

    def exports(self, crate):
        """The crate's exported symbols, each with the paths declaring it."""
        sources, parsed, excluded = self.crates[crate], {}, set()
        for path, source in sources.items():
            exporting = EXPORT.search(source) or self.names.search(source)
            if not exporting and not ("test" in source and re.search(r"\bmod\s+\w+\s*;", source)):
                continue
            ts, test_modules = production_tokens(tokens(source))
            if exporting:
                parsed[path] = ts
            parent = Path(path).parent if Path(path).stem in ("lib", "mod") else Path(path).with_suffix("")
            for name, module_path in test_modules:
                file = parent / f"{name}.rs"
                if module_path is not None:
                    file = Path(os.path.normpath(Path(path).parent / module_path))
                module = file.parent if file.stem == "mod" else file.with_suffix("")
                excluded.update(p for p in sources
                                if p == file.as_posix() or p.startswith(f"{module.as_posix()}/"))
        out = defaultdict(set)
        for path, ts in parsed.items():
            if path not in excluded:
                try:
                    self.scan(macro_definitions(ts)[1], [(crate, path)], out, 0)
                except ValueError as exc:
                    raise ValueError(f"{path}: {exc}" if path not in str(exc) else str(exc)) from exc
        return out

    def expansions(self, name, segments, args, contexts):
        """Each candidate's expansion of `name!(args)`; at least one matches."""
        found = []
        for macro in self.resolve(name, segments, contexts):
            body = expand(macro, args)
            if body is not None:
                found.append((body, macro))
        if not found:
            raise ValueError(f"unsupported invocation of {name}")
        return found

    def scan(self, ts, contexts, out, depth):
        """Record the exports of `ts`, expanding macros that can declare one."""
        if depth > MAX_DEPTH:
            raise ValueError("macro recursion limit reached")
        close, i, export, path = pairs(ts), 0, None, contexts[0][1]
        calls = dict(invocations(ts))
        while i < len(ts):
            token = ts[i]
            if token == "#" and ts[i + 1:i + 2] == ["["]:
                end = close[i + 1]
                export = self.attribute(ts[i + 2:end], contexts) or export
                i = end + 1
                continue
            if i in calls:
                end, segments = close[i + 2], calls[i]
                macros = self.resolve(token, segments, contexts)
                args = ts[i + 3:end]
                if not macros and token in self.exporting_names:
                    raise ValueError(f"cannot find the definition of {token}")
                if not macros and token not in INERT:
                    for arg, after in zip(args, args[1:] + [""]):
                        if arg in self.exporting_names and after != "!":
                            raise ValueError(f"cannot find the definition of {token}, which receives {arg}, the name of an export macro")
                if self.exporting.intersection(macros) or macros and self.exporting_names.intersection(args):
                    for body, macro in self.expansions(token, segments, args, contexts):
                        nested, body = macro_definitions(production_tokens(body)[0])
                        if any(EXPORT.search(t) or t in self.exporting_names for ms in nested.values() for m in ms for t in m.body):
                            raise ValueError(f"{token} defines an export macro")
                        if any(name in self.exporting_names for name, _ in renames(body)):
                            raise ValueError(f"{token} renames an export macro")
                        self.scan(body, contexts if macro.origin in contexts else contexts + [macro.origin], out, depth + 1)
                    i = end + 1
                    continue
            if export is not None and token in ("fn", "static"):
                name = ts[i + 2] if ts[i + 1] == "mut" else ts[i + 1]
                if export is True and not IDENT.fullmatch(name):
                    raise ValueError(f"unexpanded export {name}")
                out[name.removeprefix("r#") if export is True else export].add(path)
                export = None
            elif token in (";", "{", "}"):
                export = None
            i += 1

    def attribute(self, attr, contexts):
        """True for no_mangle, the symbol for export_name, None otherwise."""
        if attr[:2] == ["cfg_attr", "("]:
            condition, *attrs = split_top_level(attr[2:-1])
            if cfg_without_tests(condition) is False:
                return None
            return next(filter(None, (self.attribute(a, contexts) for a in attrs)), None)
        if attr[:2] == ["unsafe", "("]:
            attr = attr[2:-1]
        if attr == ["no_mangle"]:
            return True
        if attr[:2] == ["export_name", "="]:
            return self.text(attr[2:], contexts, 0)
        if "no_mangle" in attr or "export_name" in attr:
            raise ValueError(f"unsupported export attribute {' '.join(attr)[:80]}")
        return None

    def text(self, ts, contexts, depth):
        """The string a constant `concat!`-style expression evaluates to."""
        if len(ts) == 1 and LITERAL.match(ts[0]):
            return literal_text(ts[0])
        calls = dict(invocations(ts))
        at = next(iter(calls), None)
        if at is None or pairs(ts)[at + 2] != len(ts) - 1 or at > 2 * len(calls[at]) + 1 or depth > MAX_DEPTH:
            raise ValueError(f"unsupported export name {' '.join(ts)[:80]}")
        name, args = ts[at], ts[at + 3:-1]
        if name == "concat":
            return "".join(self.text(part, contexts, depth + 1) for part in split_top_level(args))
        if name == "stringify":
            return " ".join(args)
        if name == "env" and args == ['"CARGO_PKG_NAME"']:
            return contexts[0][0]
        results = {self.text(body, contexts + [macro.origin], depth + 1)
                   for body, macro in self.expansions(name, calls[at], args, contexts)}
        if len(results) != 1:
            raise ValueError(f"ambiguous export name from {name}")
        return results.pop()


def literal_text(token):
    raw = re.fullmatch(r'r(#*)"([\s\S]*)"\1', token)
    if raw:
        return raw.group(2)
    if token.startswith('"') and "\\" not in token:
        return token[1:-1]
    if token.startswith('"'):
        return json.loads(token)
    if re.fullmatch(r"\d+|true|false", token):
        return token
    raise ValueError(f"unsupported literal {token} in an export name")


def source_exports(sources):
    """The exports of one crate whose macros are all its own."""
    return Workspace({"test-crate": sources}).exports("test-crate")


def inventory(root=ROOT):
    owners = defaultdict(set)
    crates, scanned = {}, []
    for crate in sorted((root / "crates").iterdir()):
        sources = {p.relative_to(root).as_posix(): p.read_text() for p in sorted((crate / "src").rglob("*.rs"))}
        if crate.name in ("perry-runtime", "perry-stdlib", "perry-ffi") or crate.name.startswith("perry-ext-"):
            scanned.append(crate.name)
        else:  # contributes only the macros it shares
            sources = {p: s for p, s in sources.items() if "macro_export" in s or "pub use " in s and " as " in s}
        crates[crate.name] = sources
    workspace = Workspace(crates)
    count = 0
    for crate in scanned:
        exports = workspace.exports(crate)
        count += len(exports)
        for symbol, paths in exports.items():
            owners[symbol].update(paths)
    # Only cross-crate collisions. Target-specific implementations within one
    # crate are not the extension-vs-stdlib link-order hazard (#10678).
    duplicates = {s: sorted(paths) for s, paths in sorted(owners.items())
                  if len({Path(p).parts[1] for p in paths}) > 1}
    return duplicates, count, len(scanned)


def check(actual, baseline):
    errors = []
    for symbol in sorted(actual.keys() | baseline.keys()):
        if actual.get(symbol) != baseline.get(symbol):
            errors.append(f"{symbol}: inventoried {actual.get(symbol, [])}; recorded {baseline.get(symbol, [])}")
    return errors


def no_raise(baseline, previous):
    return [symbol for symbol, paths in baseline.items()
            if not set(paths) <= set(previous.get(symbol, []))]


def self_test():
    plain = '#[no_mangle] pub extern "C" fn js_collision() {}'
    macro = 'macro_rules! entry { ($name:ident) => { #[no_mangle] pub extern "C" fn $name() {} }; } entry!(js_collision);'
    for body in (plain, macro, '#[unsafe(export_name = "js_collision")] pub extern "C" fn other() {}'):
        exports = source_exports({"crates/a/src/lib.rs": plain, "crates/b/src/lib.rs": body})
        assert len(exports["js_collision"]) == 2, exports
    assert not source_exports({"crates/a/src/lib.rs": '#[cfg(test)] mod tests; #[cfg(test)] #[no_mangle] fn test_stub() {}', "crates/a/src/tests.rs": plain})
    assert cfg_without_tests(tokens('all(test, not(feature = "runtime-link"))')) is False
    assert cfg_without_tests(tokens('any(test, feature = "runtime-link")')) is None
    assert tokens('"a\\\n b" br#"quoted \" token"# \'\\u{7b}\'') == ['"a\\\n b"', 'br#"quoted \" token"#', "'\\u{7b}'"]
    assert not source_exports({"x": '/* /* nested */ #[no_mangle] fn bogus() {} */ const DOC: &str = "#[no_mangle] fn bogus() {}"; extern "C" { fn js_import(); }'})
    callback = ('macro_rules! decls { ($c:ident) => { $c! { (S, "m", [(js_cb_one, "one", x y), (js_cb_two, "two", z)]), } }; } '
                'macro_rules! consume { ($(($s:ident, $m:literal, [$(($g:ident, $n:literal, $($i:tt)*)),* $(,)?])),* $(,)?) => '
                '{ $($(#[no_mangle] pub extern "C" fn $g() {})*)* }; } decls!(consume);')
    exports = source_exports({"crates/a/src/lib.rs": callback})
    assert set(exports) == {"js_cb_one", "js_cb_two"}, exports
    exports = source_exports({"crates/a/src/lib.rs": 'macro_rules! consume { ($(($n:literal, $g:ident)),*) => '
                              '{ $(#[no_mangle] pub extern "C" fn $g() {})* }; } consume!(("d", js_direct));'})
    assert set(exports) == {"js_direct"}, exports
    assert check({"s": ["a", "b"]}, {})
    assert not check({"s": ["a", "b"]}, {"s": ["a", "b"]})
    assert check({"s": ["a", "b", "c"]}, {"s": ["a", "b"]})
    assert check({}, {"s": ["a", "b"]})  # removed collision needs baseline pruning
    assert no_raise({"s": ["a", "b", "c"]}, {"s": ["a", "b"]})
    assert not no_raise({}, {"s": ["a", "b"]})
    pair = 'macro_rules! pair { ($( $m:ident / $b:ident = $n:literal; )*) => {$( #[no_mangle] pub extern "C" fn $m() {} #[no_mangle] pub extern "C" fn $b() {} )*}; } pair! { js_a / js_b = "x"; js_c / js_d = "y"; }'
    pairs = source_exports({"crates/a/src/lib.rs": pair})
    assert sorted(pairs) == ["js_a", "js_b", "js_c", "js_d"], pairs
    assert source_exports({"crates/a/src/lib.rs": plain.replace("js_collision", "js_b"), "crates/b/src/lib.rs": pair})["js_b"] == {"crates/a/src/lib.rs", "crates/b/src/lib.rs"}
    prefixed = 'macro_rules! atom { ($n:ident, $s:literal) => { #[export_name = concat!("perry_atom_", $s)] static $n: u8 = 0; }; } atom!(A, "x");'
    assert list(source_exports({"crates/a/src/lib.rs": prefixed})) == ["perry_atom_x"]
    named = 'macro_rules! img { ($n:ident, $e:literal) => { #[export_name = $e] static $n: u8 = 0; }; } img!(A, "perry_image_literal_0_61"); img!(B, "perry_image_literal_0_62");'
    assert sorted(source_exports({"crates/a/src/lib.rs": named})) == ["perry_image_literal_0_61", "perry_image_literal_0_62"]
    unsafe_named = named.replace("#[export_name = $e]", "#[unsafe(export_name = $e)]")
    assert sorted(source_exports({"crates/a/src/lib.rs": unsafe_named})) == ["perry_image_literal_0_61", "perry_image_literal_0_62"]
    second = 'macro_rules! entry { ($first:ident, $second:ident) => { #[no_mangle] pub extern "C" fn $second() {} }; } entry!(a, b);'
    assert set(source_exports({"x": second})) == {"b"}
    try:
        source_exports({"x": second.replace("$first:ident", "$first:frob")})
    except ValueError:
        pass
    else:
        raise AssertionError("unsupported export macro went unnoticed")
    # Each supported macro form, with the symbols its invocations declare.
    export = '#[unsafe(no_mangle)] pub extern "C" fn'
    forms = {
        "wrapper macro": (macro + 'macro_rules! outer { ($n:ident) => { entry!($n); }; } outer!(js_a);', ["js_a", "js_collision"]),
        "repeated wrapper": (macro + 'macro_rules! many { ($($n:ident),* $(,)?) => { $(entry!($n);)* }; } many!(js_a, js_b,);', ["js_a", "js_b", "js_collision"]),
        "keyword before the name, ty fragments, several arms": (
            'macro_rules! reexport { (fn $n:ident($($a:ident: $t:ty),*) -> $r:ty) => { ' + export + ' $n($($a: $t),*) -> $r {} };'
            ' (fn $n:ident($($a:ident: $t:ty),*)) => { ' + export + ' $n($($a: $t),*) {} }; }'
            " reexport!(fn js_a(p: Option<Vec<(i64, f64)>>, q: &'static [u8]) -> *const u8); reexport!(fn js_b(x: f64));", ["js_a", "js_b"]),
        "arm forwarding, meta and block fragments": (
            'macro_rules! gate { ($(#[$d:meta])* $n:ident $b:block) => { gate!(@define "C", $(#[$d])* $n $b); };'
            ' (@define $abi:literal, $(#[$d:meta])* $n:ident $b:block) => { #[no_mangle] pub extern $abi fn $n() $b }; }'
            ' gate!(#[allow(x, y)] js_a { a(); });', ["js_a"]),
        "expr, path, vis, item, lifetime, stmt and pat fragments": (
            'macro_rules! all { ($e:expr, $x:expr_2021, $p:path; $v:vis $l:lifetime $s:stmt; $m:pat => $i:item) => { #[no_mangle] $i }; }'
            " all!(|a, b| a + b, f::<A, B>(1), a::B<C>; pub(crate) 'a let x = 1; Some(1) | None => pub static JS_A: u8 = { 1 };);", ["JS_A"]),
        "a captured path that spells a keyword": (
            'macro_rules! m { (export $n:ident) => {}; ($b:path) => { ' + export + ' js_a() {} }; }'
            ' macro_rules! via { ($b:path) => { m!($b); }; } via!(export);', ["js_a"]),
        "macro name passed in a repetition": (
            macro + 'macro_rules! call { ($($c:ident)*) => { $($c)*!(js_a); }; } call!(entry);', ["js_a", "js_collision"]),
        "tt recursion": (
            'macro_rules! munch { () => {}; ($n:ident $op:tt $($rest:tt)*) => { ' + export + ' $n() {} munch!($($rest)*); }; } munch!(js_a && js_b << );', ["js_a", "js_b"]),
        "computed name": (
            'macro_rules! name { ($($b:ident)::+) => { concat!("p_", env!("CARGO_PKG_NAME"), $("::", stringify!($b)),+) }; }'
            ' macro_rules! rec { ($($b:ident)::+) => { #[unsafe(export_name = name!($($b)::+))] static INFO: u8 = 0; }; } rec!(a::b);', ["p_test-crate::a::b"]),
        "export behind cfg_attr": ('#[cfg_attr(not(test), unsafe(no_mangle))] fn js_a() {} #[cfg_attr(test, no_mangle)] fn js_b() {}', ["js_a"]),
        "test-only expansion": ('macro_rules! t { ($n:ident) => { #[cfg(test)] ' + export + ' $n() {} }; } t!(js_a);', []),
    }
    for form, (source, expected) in forms.items():
        assert sorted(source_exports({"x": source})) == expected, (form, source_exports({"x": source}))
    # An export macro reached under another name still exports.
    call = "macro_rules! call { ($($c:ident)*) => { $($c)*!(js_a); }; } "
    for form in ("use entry as e; e!(js_a);", "use crate::{x, entry as e}; use e as f; f! { js_a }",
                 call + "use entry as e; call!(e);", call + "macro_rules! both { () => { call!(entry); }; } both!();",
                 call + "use call as k; k!(entry);", call + "macro_rules! pass { ($c:ident) => { call!($c); }; } pass!(entry);"):
        assert set(source_exports({"x": macro + form})) == {"js_a", "js_collision"}, form
    # The arm that matches decides: a macro with an exporting arm may not export.
    arms = 'macro_rules! info { (export $n:ident) => { #[no_mangle] static $n: u8 = 0; }; ($n:path) => { $n }; } info!(a::b);'
    assert not source_exports({"x": arms}) and set(source_exports({"x": arms + "info!(export A);"})) == {"A"}
    # A macro shared by another crate, reached through an alias and `$crate`.
    shared = Workspace({
        "perry-abi": {"abi": '#[macro_export] macro_rules! decl { ($n:ident) => { $crate::decl!(@ $n); }; (@ $n:ident) => { #[no_mangle] fn $n() {} }; }'},
        "perry-a": {"a": "pub use perry_abi as rt; rt::decl!(js_a);"}, "perry-b": {"b": "perry_abi::decl! { js_a }"}})
    assert set(shared.exports("perry-a")) == set(shared.exports("perry-b")) == {"js_a"}
    entry = "#[macro_export] " + macro.replace(" entry!(js_collision);", "")
    for owner in ("perry-ffi", "perry-abi"):
        renamed = Workspace({owner: {"m": entry, "lib": "pub use crate::entry as e;"}, "perry-b": {"b": owner.replace("-", "_") + "::e!(js_a);"}})
        assert set(renamed.exports("perry-b")) == {"js_a"}
    # A function's own macro does not hide the `write!` of another file.
    hidden = {"a.rs": macro, "b.rs": "fn f() { macro_rules! write { ($a:ident) => {}; } }", "c.rs": 'fn g() { write!(f, "{}", entry); }'}
    assert set(source_exports(hidden)) == {"js_collision"}
    private = Workspace({"perry-a": {"a": macro}, "perry-b": {"b": "entry!(js_a);"}})
    try:
        private.exports("perry-b")
    except ValueError:
        pass
    else:
        raise AssertionError("an export macro without a visible definition went unnoticed")
    for form in ("entry!(a, b);", "entry!(1);",
                 'macro_rules! def { ($m:ident) => { macro_rules! $m { () => { #[no_mangle] fn x() {} }; } }; } def!(m);',
                 'macro_rules! def { ($m:ident) => { macro_rules! $m { () => { entry!(a); }; } }; } def!(m);',
                 'macro_rules! def { ($m:ident) => { macro_rules! $m { ($c:ident) => { $c!(a); }; } }; } def!(m); m!(entry);',
                 'macro_rules! def { () => { macro_rules! m { ($c:ident) => { $c!(a); }; } }; } def!(); m!(entry);',
                 'macro_rules! def { () => { macro_rules! m { ($c:ident) => { $c!(a); }; } }; } macro_rules! outer { () => { def!(); }; } outer!(); m!(entry);',
                 'macro_rules! imp { ($m:ident) => { use $m as e; e!(a); }; } imp!(entry);',
                 '#[export_name = some_const] fn x() {}', '#[wrap(no_mangle)] fn x() {}', "macro_rules! loops { ($n:ident) => { loops!($n); #[no_mangle] fn $n() {} }; } loops!(a);"):
        try:
            source_exports({"x": macro + form})
        except ValueError:
            pass
        else:
            raise AssertionError(f"unsupported export form went unnoticed: {form}")
    renamed = {"src/a.rs": '#[cfg(test)] #[path = "a_tests.rs"] mod tests; #[path = "b_tests.rs"] #[cfg(test)] mod more;',
               "src/a_tests.rs": plain, "src/b_tests.rs": plain}
    assert not source_exports(renamed)
    assert not source_exports({"x": macro.replace(" entry!(js_collision);", " use m::entry as e; fn f() { e(1); }")})
    assert not source_exports({"x": '#![allow(a)] #[cfg(test)] impl S<A, B> { #[no_mangle] fn js_a() {} }'})
    import tempfile
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        for crate, code in (("perry-runtime", plain), ("perry-ext-test", macro)):
            target = root / "crates" / crate / "src" / "lib.rs"
            target.parent.mkdir(parents=True)
            target.write_text(code)
        duplicates, count, _ = inventory(root)
        assert count == 2 and list(duplicates) == ["js_collision"]
        assert check(duplicates, {})
        # The rename lives in a crate that is read only for the macros it shares.
        for crate, code in (("perry-abi", "pub use crate::entry as e;"), ("perry-ext-test", "perry_abi::e!(js_collision);")):
            (root / "crates" / crate / "src").mkdir(parents=True, exist_ok=True)
            (root / "crates" / crate / "src/lib.rs").write_text(code)
        (root / "crates/perry-abi/src/entry.rs").write_text(entry)
        assert list(inventory(root)[0]) == ["js_collision"]
        (root / "crates/perry-ext-test/src/lib.rs").write_text('extern "C" { fn js_collision(); }')
        clean, _, _ = inventory(root)
        assert not clean and not check(clean, {})
    print("native export self-test: literal/renamed/macro collisions fail; comments/imports ignored; new providers and baseline increases fail")


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--inventory", action="store_true", help="print the current duplicate inventory")
    parser.add_argument("--no-raise-vs", metavar="REF")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0
    actual, count, crates = inventory()
    if count < 500 or crates < 3:
        raise ValueError("native export scan compared too little; run from a complete repository")
    if args.inventory:
        print(json.dumps(actual, indent=2))
        return 0
    baseline = json.loads((ROOT / BASELINE).read_text())["duplicates"]
    errors = check(actual, baseline)
    if args.no_raise_vs:
        result = subprocess.run(["git", "show", f"{args.no_raise_vs}:{path_at(args.no_raise_vs, BASELINE, ROOT)}"], cwd=ROOT, capture_output=True, text=True)
        if result.returncode:
            # First introduction still must not add collisions beyond the
            # baseline ref's actual sources; never grant a blanket exception.
            import tempfile
            with tempfile.TemporaryDirectory() as tmp:
                archive = subprocess.run(["git", "archive", args.no_raise_vs, "crates"], cwd=ROOT, capture_output=True, check=True)
                subprocess.run(["tar", "-xf", "-", "-C", tmp], input=archive.stdout, check=True)
                previous, previous_count, previous_crates = inventory(Path(tmp))
                if previous_count < 500 or previous_crates < 3:
                    raise ValueError("base ref does not contain a complete native export inventory")
        else:
            previous = json.loads(result.stdout)["duplicates"]
        errors += [f"{s}: duplicate baseline increased vs {args.no_raise_vs}" for s in no_raise(baseline, previous)]
    print(f"native exports: {count} names in {crates} crates; {len(actual)} recorded cross-crate collisions")
    for error in errors:
        print(f"error: {error}", file=sys.stderr)
    if errors:
        return 1
    print("native export collision inventory unchanged; no new provider")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, AssertionError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        sys.exit(1)
