#!/usr/bin/env python3
"""Measure how often `perry compile --emit-types` writes a correct annotation.

Each input is compiled from JavaScript and every `: T` the emitter inserted is
recovered by diffing the emitted `.ts` against that JavaScript.

* A `.ts` input is first erased with Node's `stripTypeScriptTypes`, which
  blanks types in place, so an insertion offset is also an offset into the
  original source: the annotation the author wrote there is the reference.
* A `.js` input (dependency code) has no reference. With `--tsc`, both the
  JavaScript and the emitted `.ts` are type-checked; an error present only in
  the emitted file is charged to an annotation on its line. It compiles where
  it is, so Perry may leave a `node_modules/.cache/perry` beside it.

    python3 scripts/bench/emit_types_accuracy.py tests/parity/typescript --perry target/perry-dev/perry
    python3 scripts/bench/emit_types_accuracy.py node_modules/dayjs/esm --tsc node_modules/.bin/tsc

`--self-test` checks the annotation reader without compiling anything.
"""

import argparse
import concurrent.futures
import json
import os
import re
import subprocess
import sys
import tempfile
from collections import Counter
from pathlib import Path

STRIP_JS = """
const {stripTypeScriptTypes} = require('node:module');
const fs = require('node:fs');
const out = {};
for (const p of JSON.parse(fs.readFileSync(0, 'utf8'))) {
  try { out[p] = stripTypeScriptTypes(fs.readFileSync(p, 'utf8'), {mode: 'strip'}); }
  catch (e) { out[p] = null; }
}
process.stdout.write(JSON.stringify(out));
"""

CLOSE = {"(": ")", "[": "]", "{": "}", "<": ">"}
# The extension `--emit-types` gives each JavaScript module it writes.
EMITTED_SUFFIX = {".js": ".ts", ".mjs": ".mts", ".cjs": ".cts", ".jsx": ".tsx"}


def read(path):
    """The file as written: Node and Perry keep CRLF, so no newline translation."""
    with open(path, encoding="utf-8", newline="") as f:
        return f.read()


def write(path, text):
    with open(path, "w", encoding="utf-8", newline="") as f:
        f.write(text)


def original_annotation(src, at):
    """The type annotation `src` carries at offset `at`, or None."""
    i = at
    while i < len(src) and src[i] in "?! \t":
        i += 1
    if i >= len(src) or src[i] != ":":
        return None
    i += 1
    stack, start = [], i
    while i < len(src):
        c = src[i]
        if c in "'\"`":
            end = src.find(c, i + 1)
            i = len(src) if end < 0 else end + 1
            continue
        if stack:
            if c in CLOSE:
                stack.append(CLOSE[c])
            elif c == stack[-1]:
                stack.pop()
        elif c == "=" and src[i + 1 : i + 2] == ">":
            i += 2
            continue
        elif c in "=,);\n" or (c == "{" and src[start:i].strip()):
            break
        elif c in CLOSE:
            stack.append(CLOSE[c])
        i += 1
    return src[start:i].strip()


def annotation_at_byte(original, at):
    """`original_annotation` at UTF-8 byte `at`: type stripping keeps byte
    offsets, not character ones (a non-ASCII type blanks to several spaces)."""
    head = original[:at].decode("utf-8")
    return original_annotation(original.decode("utf-8"), len(head))


def normalize(ty):
    ty = re.sub(r"\s+", " ", ty).strip()
    ty = re.sub(r"\s*([{}\[\]:;,|()<>])\s*", r"\1", ty)
    ty = re.sub(r"[;,]}", "}", ty)
    ty = re.sub(r"Array<(\w+)>", r"\1[]", ty)
    return ty.replace(";", ",")


def emitted_type_end(ts, j):
    """End of the type the emitter wrote at `ts[j:]` (`: T`): a name with
    optional `[]` suffixes, or a balanced `{ ... }` record type."""
    m = re.match(r": (?=[{\w$])", ts[j:])
    if not m:
        return None
    k = j + 2
    if ts[k] != "{":
        return re.match(r"[\w$]+(\[\])*", ts[k:]).end() + k
    depth = 0
    while k < len(ts):
        c = ts[k]
        if c == '"':
            k = ts.index('"', k + 1)
        elif c == "{":
            depth += 1
        elif c == "}":
            depth -= 1
            if depth == 0:
                return k + 1
        k += 1
    return None


def insertions(js, ts):
    """(offset into `js`, inserted text) for every annotation in `ts`."""
    out, i, j = [], 0, 0
    while j < len(ts):
        if i < len(js) and js[i] == ts[j]:
            i, j = i + 1, j + 1
            continue
        end = emitted_type_end(ts, j)
        if end is None:
            raise ValueError(f"emitted file diverges at {j}: {ts[j:j + 40]!r}")
        out.append((i, ts[j:end]))
        j = end
    if i != len(js):
        raise ValueError("emitted file drops source text")
    return out


def sources(paths, suffixes):
    for p in paths:
        p = Path(p)
        if p.is_dir():
            # Perry stages synthetic modules under the compiled project's
            # `node_modules/.cache`; nested dependencies are not the input either.
            yield from sorted(
                f
                for f in p.rglob("*")
                if f.suffix in suffixes
                and not f.name.endswith(".d.ts")
                and "node_modules" not in f.relative_to(p).parts
            )
        else:
            yield p


def strip_all(ts_files):
    if not ts_files:
        return {}
    out = subprocess.run(
        ["node", "-e", STRIP_JS],
        input=json.dumps([str(p) for p in ts_files]),
        capture_output=True,
        text=True,
        check=True,
    )
    return json.loads(out.stdout)


def compile_one(perry, timeout, src, js, work):
    """Compile `js` and return the text the emitter wrote for it (`js` itself
    when it wrote nothing: a module without annotations). A `.js` input
    compiles where it is, so its relative imports resolve."""
    work.mkdir(parents=True)
    entry = src.resolve()
    if src.suffix == ".ts":
        entry = work / (src.stem + ".js")
        write(entry, js)
    types = work / "types"
    try:
        run = subprocess.run(
            [perry, "compile", str(entry), "-o", str(work / "out"), "--emit-types", str(types)],
            capture_output=True,
            text=True,
            cwd=entry.parent,
            timeout=timeout,
        )
    except subprocess.TimeoutExpired:
        return None, f"timed out after {timeout} s"
    finally:
        # A binary per input fills the disk on a corpus; only the `.ts` is read.
        (work / "out").unlink(missing_ok=True)
    if run.returncode != 0:
        return None, run.stderr[-400:]
    # The emitter writes each module at its project-relative path: the entry's
    # file is the written one whose relative path ends the entry's.
    want = entry.with_suffix(EMITTED_SUFFIX[entry.suffix]).parts
    emitted = [
        t for t in types.rglob("*") if t.is_file() and want[-len(t.relative_to(types).parts) :] == t.relative_to(types).parts
    ]
    if len(emitted) > 1:
        raise ValueError(f"{src}: several emitted files match: {emitted}")
    return (read(emitted[0]) if emitted else js), None


def run_tsc(tsc, files):
    """{file: Counter((line, code))} for `files`, or None when tsc crashed
    (it prints diagnostics on stdout and nothing on stderr)."""
    run = subprocess.run(
        [tsc, "--noEmit", "--allowJs", "--checkJs", "--skipLibCheck", "--target", "esnext",
         "--module", "esnext", "--moduleResolution", "bundler", "--noResolve", *map(str, files)],
        capture_output=True,
        text=True,
    )
    if run.returncode not in (0, 1, 2) or run.stderr.strip():
        return None
    errors = {}
    for m in re.finditer(r"^(.+?)\((\d+),\d+\): error (TS\d+)", run.stdout, re.M):
        errors.setdefault(Path(m[1]).resolve(), Counter())[(int(m[2]), m[3])] += 1
    return errors


def tsc_errors(tsc, pairs, jobs, batch=50):
    """Diagnostics for every (base, emitted) pair, and the pairs tsc crashed
    on even alone. A crashing batch is retried one pair at a time."""

    def check(chunk):
        errs = run_tsc(tsc, [f for pair in chunk for f in pair])
        if errs is not None or len(chunk) == 1:
            return errs, [] if errs is not None else chunk
        merged, crashed = {}, []
        for pair in chunk:
            e, c = check([pair])
            merged.update(e or {})
            crashed += c
        return merged, crashed

    errors, crashed = {}, []
    with concurrent.futures.ThreadPoolExecutor(jobs) as pool:
        chunks = [pairs[i : i + batch] for i in range(0, len(pairs), batch)]
        for errs, bad in pool.map(check, chunks):
            errors.update(errs or {})
            crashed += bad
    return errors, crashed


def measure(args):
    with tempfile.TemporaryDirectory(prefix="emit-types-accuracy-") as tmp:
        return measure_in(args, Path(tmp))


def measure_in(args, tmp):
    files = list(sources(args.paths, {".ts", *EMITTED_SUFFIX}))
    stripped = strip_all([f for f in files if f.suffix == ".ts"])
    jobs = []
    for n, f in enumerate(files):
        js = stripped.get(str(f)) if f.suffix == ".ts" else read(f)
        if js is not None:
            jobs.append((f, js, tmp / str(n)))
    tally, rows, failed = Counter(), [], []
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        done = pool.map(lambda j: (j, compile_one(args.perry, args.timeout, *j)), jobs)
        checked = []
        for (src, js, work), (emitted, err) in done:
            if emitted is None:
                failed.append((src, err))
                continue
            original = read(src).encode() if src.suffix == ".ts" else None
            for at, text in insertions(js, emitted):
                emitted_ty = text.lstrip(":").strip()
                line = js.count("\n", 0, at) + 1
                ref = original and annotation_at_byte(original, len(js[:at].encode()))
                if not ref:
                    kind = "unreferenced"
                elif normalize(ref) == normalize(emitted_ty):
                    kind = "match"
                else:
                    kind = "differs"
                rows.append((kind, src, line, emitted_ty, ref))
                tally[kind] += 1
            if args.tsc:
                write(work / "base.ts", js + "\nexport {};\n")
                write(work / "emitted.ts", emitted + "\nexport {};\n")
                checked.append((src, work))
    if args.tsc and checked:
        pairs = [(w / "base.ts", w / "emitted.ts") for _, w in checked]
        errs, crashed = tsc_errors(args.tsc, pairs, args.jobs)
        crashed = {base.parent for base, _ in crashed}
        diagnostics = sum(sum(c.values()) for c in errs.values())
        print(f"tsc: {len(checked) - len(crashed)} file pairs checked, {len(crashed)} crashed tsc, {diagnostics} diagnostics")
        checked = [(src, w) for src, w in checked if w not in crashed]
        for src, work in checked:
            new = errs.get((work / "emitted.ts").resolve(), Counter()) - errs.get((work / "base.ts").resolve(), Counter())
            for (line, code), count in new.items():
                tally["tsc-new-error"] += count
                rows.append(("tsc-new-error", src, line, code, None))
    total = sum(v for k, v in tally.items() if k != "tsc-new-error")
    print(f"inputs {len(files)}  compiled {len(jobs) - len(failed)}  failed {len(failed)}  annotations {total}")
    for kind in ("match", "differs", "unreferenced", "tsc-new-error"):
        print(f"  {kind:14} {tally[kind]}")
    for kind, src, line, ty, ref in rows:
        if kind in ("differs", "tsc-new-error") or args.verbose:
            print(f"{kind}: {src}:{line}: emitted {ty!r}" + (f", original {ref!r}" if ref else ""))
    if args.verbose:
        for src, err in failed:
            print(f"failed: {src}: {err.strip().splitlines()[-1:] if err else ''}")
    return 1 if tally["tsc-new-error"] else 0


def self_test():
    src = "let a: number = 1; function f(x: {k: string}, y?: Array<number>): (n: number) => string {}"
    assert original_annotation(src, src.index(": number")) == "number"
    assert original_annotation(src, src.index("x") + 1) == "{k: string}"
    assert original_annotation(src, src.index("y") + 1) == "Array<number>"
    assert original_annotation(src, src.index(")", src.index("y")) + 1) == "(n: number) => string"
    assert original_annotation("let b = 2", 5) is None
    assert original_annotation("let n : number = 1", 5) == "number"
    assert original_annotation("let n! : number;", 5) == "number"
    # Node blanks `: "🙂"` byte for byte (spaces and a U+FEFF), so only byte
    # offsets line up with the original.
    orig = 'let e: "🙂" = x; let n: number = 1;'
    stripped = "let e    \ufeff  = x; let n         = 1;"
    at = stripped.index(" ", stripped.index("n"))
    assert annotation_at_byte(orig.encode(), len(stripped[:at].encode())) == "number"
    assert insertions("let a = 1\r\n", "let a: number = 1\r\n") == [(5, ": number")]
    assert normalize("{ k: string; n: number; }") == normalize("{k: string, n: number}")
    assert normalize("Array<number>") == "number[]"
    assert insertions("let a = 1", "let a: number = 1") == [(5, ": number")]
    rec = 'const o: { "a b": string; c: number[]; } = {}'
    assert insertions("const o = {}", rec) == [(7, rec[7 : rec.index(" =")])]
    print("self-test ok")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("paths", nargs="*", help=".ts/.js files or directories")
    ap.add_argument("--perry", default=os.environ.get("PERRY_BIN", "target/release/perry"))
    ap.add_argument("--tsc", help="tsc binary; enables the type-check comparison")
    ap.add_argument("--timeout", type=int, default=300, help="seconds per compile")
    ap.add_argument("--jobs", type=int, default=os.cpu_count())
    ap.add_argument("-v", "--verbose", action="store_true", help="list every annotation and failure")
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args()
    if args.self_test:
        return self_test()
    if not args.paths:
        ap.error("no inputs")
    args.perry = str(Path(args.perry).resolve())
    return measure(args)


if __name__ == "__main__":
    sys.exit(main())
