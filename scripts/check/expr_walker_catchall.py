#!/usr/bin/env python3
"""Ratchet hand-written HIR `Expr` walkers that end in a catch-all (#10654).

A recursive walker that matches on `Expr` and ends in `_ => {}` (or
`_ => false`, `_ => None`, ...) compiles unchanged when a variant is added,
and then silently skips that variant's children. The symptom shows up far from
the cause, as a runtime `undefined` or a miscompile (#10445, #10654).
`perry_hir::walker::walk_expr_children(_mut)` is the exhaustive descent: a
walker whose catch-all delegates to it cannot miss a child.

This gate lists every function in perry-hir / perry-transform / perry-codegen
that
  * calls itself (a walker, not a one-level classifier),
  * names at least four HIR `Expr::` variants,
  * has a `_ =>` arm, and
  * never mentions a shared descent helper (DELEGATES below).
Many of these are fine: a predicate whose catch-all is the conservative answer
("not provably numeric" -> false) loses only an optimization. The list is a
DEBT COUNTER, not a proof. It is meaningful because it can only shrink: a new
walker gets an exhaustive match or delegates to the shared walker.

Entries are keyed by function name with a count, not by path, so moving a
function to another file does not touch the baseline.

Usage:
    scripts/check/expr_walker_catchall.py                   # fail if above the baseline
    scripts/check/expr_walker_catchall.py --update          # rewrite the baseline (only down)
    scripts/check/expr_walker_catchall.py --no-raise-vs REF # baseline may not exceed REF's
    scripts/check/expr_walker_catchall.py --self-test
"""
import collections, pathlib, re, subprocess, sys, tempfile

from baseline_path import path_at
from rust_params import blank_param_braces

ROOT = pathlib.Path(__file__).resolve().parents[2]
BASELINE = "scripts/check/baselines/expr_walker_catchall_baseline.txt"
CRATES = ["crates/perry-hir/src", "crates/perry-transform/src", "crates/perry-codegen/src"]
SKIP_DIRS = ("/walker/", "/stable_hash/", "/tests/")
DELEGATES = re.compile(
    r"\b(walk_expr_children(_mut)?|any_expr_child|all_expr_children|map_expr_children|for_each_expr_in|for_each_expr_stmt_deep|stmt_any_expr)\b"
)
TEST_MOD = re.compile(r"#\[cfg\(test\)\]\s*(pub(\([^)]*\))?\s+)?mod\s+\w+\s*\{")
HIR_VARIANT = re.compile(r"(?<![\w:])(?:perry_hir::|crate::ir::)?Expr::([A-Z]\w*)")
CATCH_ALL = re.compile(r"^\s*_\s*(if\b[^=]*)?=>", re.M)


def strip(src):
    """Blank comments, strings and char literals, keeping offsets."""
    out = list(src)
    i, n = 0, len(src)

    def blank(a, b):
        for k in range(a, min(b, n)):
            if out[k] != "\n":
                out[k] = " "

    while i < n:
        c = src[i]
        if src.startswith("//", i):
            j = src.find("\n", i)
            j = n if j < 0 else j
            blank(i, j)
            i = j
        elif src.startswith("/*", i):
            j = src.find("*/", i + 2)
            j = n if j < 0 else j + 2
            blank(i, j)
            i = j
        elif c == "r" and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_")) and re.match(r'r#*"', src[i:i + 8]):
            hashes = re.match(r'r(#*)"', src[i:i + 8]).group(1)
            end = '"' + hashes
            j = src.find(end, i + 2 + len(hashes))
            j = n if j < 0 else j + len(end)
            blank(i, j)
            i = j
        elif c == '"':
            j = i + 1
            while j < n and src[j] != '"':
                j += 2 if src[j] == "\\" else 1
            blank(i, j + 1)
            i = j + 1
        elif c == "'" and re.match(r"'(\\.|[^\\'])'|'\\u\{[0-9a-fA-F]+\}'", src[i:i + 12]):
            m = re.match(r"'(\\.|[^\\'])'|'\\u\{[0-9a-fA-F]+\}'", src[i:i + 12])
            blank(i, i + len(m.group(0)))
            i += len(m.group(0))
        else:
            i += 1
    return "".join(out)


def body_end(s, b):
    depth = 0
    for j in range(b, len(s)):
        if s[j] == "{":
            depth += 1
        elif s[j] == "}":
            depth -= 1
            if depth == 0:
                return j
    return len(s)


def scan_text(text, module=None):
    """Yield (fn_name, line) for each catch-all walker in one file's text."""
    s = blank_param_braces(strip(text))
    for test_mod in TEST_MOD.finditer(s):
        end = body_end(s, test_mod.end() - 1)
        s = s[: test_mod.start()] + re.sub(r"[^\n]", " ", s[test_mod.start(): end + 1]) + s[end + 1:]
    for m in re.finditer(r"\bfn\s+(\w+)\s*(<[^{;]*?>)?\s*\(", s):
        name = m.group(1)
        b = s.find("{", m.end())
        semi = s.find(";", m.end())
        if b < 0 or 0 <= semi < b:
            continue
        body = s[b:body_end(s, b)]
        if "ast::" in body or "swc_" in body:
            continue
        if len(set(HIR_VARIANT.findall(body))) < 4:
            continue
        # A fully qualified call to a sibling module is not a self-call.
        # Keep bare, relative, method and same-module calls conservative.
        direct = re.compile(r"\b((?:crate::(?:\w+::)+)?)" + re.escape(name) + r"\s*\(")
        calls_self = any(
            not call[1] or module is None or call[1].startswith(module) for call in direct.finditer(body)
        )
        # A parameter with the method's name shadows it in argument position.
        shadowed = re.search(r"\b" + re.escape(name) + r"\s*:(?!:)", s[m.end():b])
        callback = re.search(r"\.\w+\(\s*" + re.escape(name) + r"\s*\)", body)
        if not calls_self and (shadowed or not callback):
            continue
        if not CATCH_ALL.search(body) or DELEGATES.search(body):
            continue
        yield name, s.count("\n", 0, m.start()) + 1


def scan(root):
    found = collections.defaultdict(list)
    for crate in CRATES:
        for path in sorted((root / crate).rglob("*.rs")):
            rel = path.relative_to(root).as_posix()
            if any(d in "/" + rel for d in SKIP_DIRS) or rel.endswith("tests.rs"):
                continue
            parts = path.relative_to(root / crate).with_suffix("").parts
            if parts[-1] in ("mod", "lib", "main"):
                parts = parts[:-1]
            module = "crate::" + "".join(part + "::" for part in parts)
            for name, line in scan_text(path.read_text(encoding="utf-8"), module):
                found[name].append(f"{rel}:{line}")
    return found


def parse_baseline(text):
    counts = {}
    for raw in text.splitlines():
        line = raw.split("#", 1)[0].strip()
        if line:
            count, name = line.split()
            counts[name] = int(count)
    return counts


def render(found):
    lines = [
        "# Catch-all HIR Expr walkers that do not delegate to perry_hir::walker.",
        "# Generated by scripts/check/expr_walker_catchall.py --update; may only shrink.",
    ]
    for name in sorted(found):
        lines.append(f"{len(found[name])} {name}  # {found[name][0]}")
    return "\n".join(lines) + "\n"


def check(root):
    path = root / BASELINE
    baseline = parse_baseline(path.read_text()) if path.exists() else {}
    found = scan(root)
    errors = []
    for name, sites in sorted(found.items()):
        allowed = baseline.get(name, 0)
        if len(sites) > allowed:
            errors.append(
                f"new catch-all Expr walker `{name}` ({len(sites)} > {allowed}): "
                + ", ".join(sites)
            )
    for name, allowed in sorted(baseline.items()):
        if len(found.get(name, [])) < allowed:
            errors.append(
                f"`{name}` is below its baseline ({len(found.get(name, []))} < {allowed}): "
                "run scripts/check/expr_walker_catchall.py --update to lock the reduction in"
            )
    total = sum(len(v) for v in found.values())
    if errors:
        print("\n".join(errors), file=sys.stderr)
        print(
            "A recursive Expr walker must not end in a catch-all that skips children: "
            "make the match exhaustive or delegate the catch-all to "
            "perry_hir::walker::walk_expr_children(_mut) or map_expr_children.",
            file=sys.stderr,
        )
        return 1
    print(f"expr_walker_catchall: {total} catch-all walkers, at baseline")
    return 0


def update(root):
    path = root / BASELINE
    baseline = parse_baseline(path.read_text()) if path.exists() else None
    found = scan(root)
    if baseline is not None:
        raised = [n for n, v in found.items() if len(v) > baseline.get(n, 0)]
        if raised:
            print("refusing to raise the baseline for: " + ", ".join(sorted(raised)), file=sys.stderr)
            return 1
    path.write_text(render(found))
    print(f"wrote {BASELINE}: {sum(len(v) for v in found.values())} walkers")
    return 0


def no_raise_vs(root, ref):
    try:
        base_text = subprocess.run(
            ["git", "show", f"{ref}:{path_at(ref, BASELINE, root)}"], cwd=root, check=True,
            capture_output=True, text=True,
        ).stdout
    except subprocess.CalledProcessError as err:
        if "does not exist" in err.stderr or "exists on disk, but not in" in err.stderr:
            print(f"{BASELINE} is new relative to {ref}; nothing to compare")
            return 0
        print(f"cannot read {BASELINE} at {ref}: {err.stderr.strip()}", file=sys.stderr)
        return 1
    base = parse_baseline(base_text)
    head = parse_baseline((root / BASELINE).read_text())
    raised = [f"{n} ({base.get(n, 0)} -> {c})" for n, c in sorted(head.items()) if c > base.get(n, 0)]
    if raised:
        print("baseline raised relative to " + ref + ": " + ", ".join(raised), file=sys.stderr)
        return 1
    print(f"expr_walker_catchall baseline does not exceed {ref}")
    return 0


WALKER = """
fn {name}(e: &Expr, out: &mut Vec<u32>) {{
    match e {{
        Expr::LocalSet(id, v) => {{ out.push(*id); {name}(v, out) }}
        Expr::Binary {{ left, right, .. }} => {{ {name}(left, out); {name}(right, out) }}
        Expr::Unary {{ operand, .. }} => {name}(operand, out),
        Expr::Call {{ args, .. }} => for a in args {{ {name}(a, out) }},
        _ => {tail},
    }}
}}
"""


def self_test():
    for code, kept in (
        ("fn f(S { a }: S) { x }", "{ x }"),
        ("fn r#gen(S { a }: S) { x }", "{ x }"),
        ("fn f<T: Fn(u8) -> u8, const N: usize>(\n    S {\n        a,\n    }: S<T>,\n) { x }", "{ x }"),
        ("fn f(S { a }: S", ""),
        ("fn f() { x } fn g(", "{ x } fn g("),
    ):
        read = blank_param_braces(code)
        assert len(read) == len(code) and read[read.find("{"):] == kept if kept else "{" not in read, code
    fixture = WALKER.format(name="checks", tail="{}")
    destructured = fixture.replace("fn checks(", "fn checks(S { a }: S, ")
    assert destructured != fixture and list(scan_text(destructured))
    sibling = fixture.replace("checks(", "crate::other::checks(").replace("fn crate::other::", "fn ")
    assert not list(scan_text(sibling, "crate::here::"))
    assert list(scan_text(sibling, "crate::other::"))
    shadow = """
fn target(&mut self, target: &Expr) {
    match target {
        Expr::A | Expr::B | Expr::C | Expr::D => self.part(target),
        _ => {}
    }
}
"""
    assert not list(scan_text(shadow))
    assert list(scan_text(shadow.replace("self.part(target)", "self.target(target)")))
    for helper in ("all_expr_children", "any_expr_child"):
        fixture = WALKER.format(name="checks", tail=f"{helper}(e, |child| checks(child, out))")
        assert not list(scan_text(fixture))
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        src = root / "crates/perry-hir/src"
        src.mkdir(parents=True)
        (root / BASELINE).parent.mkdir(parents=True)
        (src / "a.rs").write_text(
            WALKER.format(name="skips", tail="{}")
            + WALKER.format(name="delegates", tail="walk_expr_children(e, &mut |c| delegates(c, out))")
            + WALKER.format(name="maps", tail="map_expr_children(e, &mut |c| maps(c, out))")
            + WALKER.format(name="skips", tail="{}").replace("fn skips", "fn not_recursive").replace("skips(", "other(")
            + "fn swc(e: &ast::Expr) { match e { Expr::A => swc(e), Expr::B => {} Expr::C => {} Expr::D => {} _ => {} } }\n"
            + "// fn commented(e: &Expr) { match e { Expr::A => commented(e), _ => {} } }\n"
            + "#[cfg(test)]\nmod tests {\n" + WALKER.format(name="in_tests", tail="{}") + "}\n"
            + "fn after_tests(e: &Expr) -> bool { match e { Expr::A(v) => v.iter().all(after_tests), "
            + "Expr::B => true, Expr::C => true, Expr::D => true,\n_ => false } }\n"
        )
        assert dict(scan(root)) == {"skips": ["crates/perry-hir/src/a.rs:2"], "after_tests": ["crates/perry-hir/src/a.rs:56"]}, dict(scan(root))
        assert check(root) == 1, "a walker missing from the baseline must fail"
        assert update(root) == 0 and check(root) == 0
        (src / "b.rs").write_text(WALKER.format(name="skips", tail="false"))
        assert check(root) == 1, "a second walker of a listed name must fail"
        assert update(root) == 1, "--update must refuse to raise"
        (src / "b.rs").unlink()
        (src / "a.rs").write_text("")
        assert check(root) == 1, "a stale baseline must fail until --update"
        assert update(root) == 0 and check(root) == 0
    print("expr_walker_catchall self-test: ok")
    return 0


def main(argv):
    if argv[1:] == ["--self-test"]:
        return self_test()
    if argv[1:] == ["--update"]:
        return update(ROOT)
    if len(argv) == 3 and argv[1] == "--no-raise-vs":
        return no_raise_vs(ROOT, argv[2])
    if len(argv) == 1:
        return check(ROOT)
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
