#!/usr/bin/env python3
"""References the wasm collector cannot see in the runtime's own functions.

A wasm local is outside the linear memory, so a runtime function that uses a
reference after a call that may collect must have it in a handle, a
`HeldValues` or another root. This reads rustc's MIR, which has what object
code lost: the type of every local, where a handle is made and which scope
ends when. Make the input with (no linking, no code generation):

    cargo rustc --locked -p perry-runtime --lib --profile check \\
        --target wasm32-wasip1 -- --emit=mir=/abs/runtime.mir
    scripts/gc/wasm_runtime_roots_check.py /abs/runtime.mir --tsv out.tsv

What it reports, one row per function, value and kind:
  after      a local that is used after a collecting call without a root
  passed     an unrooted value given to a function that uses that parameter
             after a collecting call and does not root it itself
  container  a Vec/VecDeque/Box list of references alive across such a call
A parameter is its caller's duty (compiled callers store the operands of
runtime calls): it is followed up to the function that made the value.

Tracked are f64, JSValue, pointers to `*Header` types, and integers cast from
one of them. A number held in an f64 is left out only where every definition is
arithmetic. The answer is therefore a list of candidates, and it is not a proof
where a reference is stored in a struct field or arrives as a bare integer.

A call collects if it can reach a declared poll, compiled code or a call through
a function value. `--alloc` adds the emergency collection inside an allocation
(a young one there keeps every cell born since the last, `seed_births`).

Red controls: `--self-test`; and `--sabotage nohandles` forgets every root, so
its count must be far above the plain one.
"""
import argparse
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path

POLLS = re.compile(
    r"js_gc_(collect|safepoint|loop_safepoint|memory_pressure)$|manual_gc_collect_now$|gc_safepoint_moving_minor"
    r"|gc_runtime_safepoint|gc_boundary_safepoint_poll$|js_native_call_value$|js_closure_call"
)
EMERGENCY = re.compile(r"gc_try_emergency_reclaim$")
ROOTS = re.compile(r"root_(nanbox|raw|string|bigint|args|arg_cells|cells)\w*$|hold_buffer$")
READS = re.compile(r"(get_(nanbox|raw)\w*|into_nanbox_f64|across_\w+|with_(mut|const)_ptr)$")
OWNERS = re.compile(r"\b(HeldValues|PinnedValues?|RootedValues|RootedSlice|HeldList|StackRoots|RootedArgs)\b")
CONVERT = re.compile(r"(to_bits|from_bits|js_nanbox_\w+|from_f64|as_f64|as_pointer|extract_pointer|js_nanbox_get_\w+)$")
REFERENCE = re.compile(r"^(f64|(?:[\w:]+::)?JSValue|\*(?:mut|const) (?:[\w:]+::)?\w*Header)$")
CONTAINER = re.compile(r"\b(?:Vec|VecDeque|Box)<\[?\(?(?:\w+, )?(?:f64|(?:[\w:]+::)?JSValue|\*(?:mut|const) (?:[\w:]+::)?\w*Header)\b")
WORD = re.compile(r"^(u64|i64|usize|isize|\*(mut|const) (u8|\(\)))$")
LOCAL = re.compile(r"_\d+")
CLOSURE = re.compile(r"\{closure@([^{}]*)\}")
FOREIGN = re.compile(r"^<?&?(mut )?(std|core|alloc)::|^(Vec|Option|Result|Box|String|HashMap|HashSet|RefCell|Cell|Rc|Arc)::<")


class Fn:
    def __init__(self, name, params, order):
        self.name, self.params, self.order = name, params, order
        self.types, self.blocks = dict(params), []


def strip_generics(path):
    out, depth = [], 0
    for i, c in enumerate(path):
        if c == "<":
            depth += 1
        elif c == ">" and path[i - 1] != "-":
            depth -= 1
        elif not depth:
            out.append(c)
    return "".join(out)


def last(path):
    parts = [p for p in strip_generics(path).split("::") if p]
    return parts[-1] if parts else path


def split_args(text):
    out, depth, start = [], 0, 0
    for i, c in enumerate(text):
        if c in "([{<":
            depth += 1
        elif c in ")]}" or (c == ">" and text[i - 1] not in "-="):
            depth -= 1
        elif c == "," and not depth:
            out.append(text[start:i].strip())
            start = i + 1
    return [a for a in out + [text[start:].strip()] if a]


def parse(lines):
    fn = None
    for line in lines:
        if line.startswith("fn ") and line.rstrip().endswith("{"):
            head = line[3:].rstrip()[:-1]
            m = re.search(r"\((?=_1: |\) -> )", head)
            if not m:
                continue
            depth, end = 0, m.start()
            for end in range(m.start(), len(head)):
                depth += {"(": 1, ")": -1}.get(head[end], 0)
                if not depth:
                    break
            params = [tuple(p.split(": ", 1)) for p in split_args(head[m.start() + 1 : end])]
            fn = Fn(head[: m.start()], params, [p for p, _ in params])
        elif fn is None:
            continue
        elif line.startswith("}"):
            yield fn
            fn = None
        elif m := re.match(r"\s+let (?:mut )?(_\d+): (.*);$", line):
            fn.types[m[1]] = m[2]
        elif m := re.match(r"    bb(\d+)(?: \(cleanup\))?: \{", line):
            fn.blocks.append([])
        elif fn.blocks and line.startswith("        "):
            fn.blocks[-1].append(line.strip().rstrip(";"))


CALL = re.compile(r"^(?:(_\d+)|\(.*?\)) = (.*)\) -> (?:\[return: bb(\d+)|unwind|\[unwind)")


class Call:
    __slots__ = ("dest", "path", "args", "key", "indirect")

    def __init__(self, text):
        m = CALL.match(text)
        self.dest, body = m[1], m[2]
        depth = 0
        for at in range(len(body) - 1, -1, -1):
            c = body[at]
            depth += c in ")]}"
            if c in "([{":
                if not depth:
                    break
                depth -= 1
        self.path = body[:at]
        self.args = split_args(body[at + 1 :])
        self.indirect = self.path.startswith(("copy ", "move ")) or "<dyn " in self.path
        self.key = last(re.sub(r"^<(.*) as .*>::", "", self.path))


def is_call(text):
    return ") -> " in text and " = " in text and bool(CALL.match(text))


def successors(block):
    return [int(b) for b in re.findall(r"bb(\d+)", block[-1].split(" -> ")[-1])] if block and "->" in block[-1] else []


class Program:
    def __init__(self, fns, alloc=False, sabotage=False):
        self.fns, self.sabotage = fns, sabotage
        self.by_key, self.closures = defaultdict(list), {}
        for i, f in enumerate(fns):
            self.by_key[(last(f.name), len(f.params))].append(i)
            if "{closure#" in f.name and f.params and (m := CLOSURE.search(f.params[0][1])):
                self.closures[m[1]] = i
        self.calls = [[[Call(s) if is_call(s) else None for s in b] for b in f.blocks] for f in fns]
        self.seed = lambda k: POLLS.search(k) or (alloc and EMERGENCY.search(k))
        self.solve_collecting()
        self.need = defaultdict(set)

    def callees(self, call):
        """Indices of the bodies `call` may run; closures it is handed included."""
        out = [self.closures[c] for c in CLOSURE.findall(call.path) if c in self.closures]
        if not FOREIGN.match(call.path):
            out += self.by_key.get((call.key, len(call.args)), ())
        return out

    def solve_collecting(self):
        callers, work = defaultdict(set), []
        self.collecting = set()
        for i, f in enumerate(self.fns):
            hot = bool(self.seed(last(f.name)))
            for call in (c for b in self.calls[i] for c in b if c):
                hot |= call.indirect or bool(self.seed(call.key))
                for callee in self.callees(call):
                    callers[callee].add(i)
            if hot:
                self.collecting.add(i)
                work.append(i)
        while work:
            for c in callers[work.pop()] - self.collecting:
                self.collecting.add(c)
                work.append(c)

    def collects(self, call):
        return call.indirect or bool(self.seed(call.key)) or any(c in self.collecting for c in self.callees(call))

    def prepare(self, i):
        """Tracked locals of function `i`, joined with their copies and casts."""
        f, parent = self.fns[i], {}

        def find(x):
            while parent.setdefault(x, x) != x:
                x = parent[x]
            return x

        defs, refs, made = defaultdict(list), {}, []
        for b, block in enumerate(f.blocks):
            for s, text in enumerate(block):
                call = self.calls[i][b][s]
                m = re.match(r"(_\d+) = (.*)$", text)
                if call and call.dest:
                    defs[call.dest].append("call")
                    if CONVERT.search(call.key) and call.args and (a := LOCAL.search(call.args[0])):
                        made.append((call.dest, a[0]))
                elif m and not call:
                    c = re.match(r"(?:copy|move) (_\d+)(?: as .* \((\w+).*\))?$", m[2])
                    if c and c[2] not in ("IntToFloat", "FloatToInt", "IntToInt"):
                        made.append((m[1], c[1]))
                        defs[m[1]].append("copy")
                    elif re.match(r"(const|Add|Sub|Mul|Div|Rem|Neg|BitAnd)\b|.* \((IntToFloat|FloatToFloat)\)$", m[2]):
                        defs[m[1]].append("number")
                    else:
                        defs[m[1]].append("load")
        for l, t in f.types.items():
            if REFERENCE.match(t) and not (t == "f64" and defs[l] and set(defs[l]) == {"number"}):
                refs[l] = "value"
            elif CONTAINER.search(t) and not OWNERS.search(t) and not t.startswith("&"):
                refs[l] = "container"
        grew = True
        while grew:
            grew = False
            for d, s in made:
                for a, b in ((d, s), (s, d)):
                    if refs.get(b) == "value" and a not in refs and WORD.match(f.types.get(a, "")):
                        refs[a], grew = "value", True
        for d, s in made:
            if d in refs and s in refs:
                parent[find(d)] = find(s)
        return refs, find

    def analyze(self, i, report):
        f, calls = self.fns[i], self.calls[i]
        if not any(c and self.collects(c) for b in calls for c in b):
            return
        refs, find = self.prepare(i)
        if not refs:
            return
        succ = [[s for s in successors(b) if s < len(f.blocks)] for b in f.blocks]

        def uses(b, s):
            text, call = f.blocks[b][s], calls[b][s]
            if text.startswith(("Storage", "drop(", "nop", "FakeRead")):
                return set(), None
            m = re.match(r"(_\d+) = (.*)$", text)
            dest = call.dest if call else m and m[1]
            body = " ".join([call.path if call.indirect else ""] + call.args) if call else m[2] if m else text
            return {l for l in LOCAL.findall(body) if l in refs}, dest

        flow = [[uses(b, s) for s in range(len(f.blocks[b]))] for b in range(len(f.blocks))]
        live, changed = [set() for _ in f.blocks], True
        while changed:
            changed = False
            for b in reversed(range(len(f.blocks))):
                now = set().union(*(live[s] for s in succ[b]))
                for u, d in reversed(flow[b]):
                    now = (now - {d}) | u
                if now != live[b]:
                    live[b], changed = now, True
        # Rooted facts, forward: (class of the value, scope that owns the root).
        points = {}
        for block in f.blocks:
            for text in block:
                if m := re.match(r"(_\d+) = &(?:mut )?(_\d+)$", text):
                    points[m[1]] = m[2]

        def step(b, s, facts):
            text, call = f.blocks[b][s], calls[b][s]
            if m := re.match(r"drop\((_\d+)\)", text):
                return {x for x in facts if x[1] != m[1]}
            if not call or self.sabotage:
                return facts
            owner = bool(OWNERS.search(call.path))
            if ROOTS.search(call.key) or owner:
                scope = LOCAL.search(call.args[0]) if call.args else None
                scope = points.get(scope[0], scope[0]) if scope else None
                if owner and call.key in ("new", "from_iter", "collect", "from"):
                    scope = call.dest
                facts = facts | {(find(l), scope) for a in call.args for l in LOCAL.findall(a) if l in refs}
            if call.dest in refs and (READS.search(call.key) or (owner and call.key in ("index", "get", "next", "pop"))):
                facts = facts | {(find(call.dest), None)}
            return facts

        start, work = {0: set()}, [0]
        while work:
            b = work.pop()
            facts = start[b]
            for s in range(len(f.blocks[b])):
                facts = step(b, s, facts)
            for n in succ[b]:
                met = facts if n not in start else start[n] & facts
                if n not in start or met != start[n]:
                    start[n] = met
                    work.append(n)
        params = {find(p): k for k, p in reversed(list(enumerate(f.order))) if p in refs}
        for b in start:
            after = [set().union(*(live[s] for s in succ[b]))]
            for u, d in reversed(flow[b][1:]):
                after.append((after[-1] - {d}) | u)
            after.reverse()
            facts = start[b]
            for s in range(len(f.blocks[b])):
                call = calls[b][s]
                if call and self.collects(call):
                    rooted = {c for c, _ in facts}
                    for l in after[s] - {call.dest}:
                        if find(l) not in rooted:
                            report(i, l, find(l), params, "container" if refs[l] == "container" else "after", call)
                    for callee in self.callees(call):
                        for k in self.need[callee]:
                            for l in LOCAL.findall(call.args[k]) if k < len(call.args) else ():
                                if l in refs and find(l) not in rooted:
                                    report(i, l, find(l), params, "passed", call)
                facts = step(b, s, facts)

    def run(self):
        rows = {}
        work = set(self.collecting)
        callers = defaultdict(set)
        for i in self.collecting:
            for call in (c for b in self.calls[i] for c in b if c):
                for callee in self.callees(call):
                    callers[callee].add(i)
        while work:
            again = set()

            def report(i, local, root, params, kind, call):
                if root in params:
                    if params[root] not in self.need[i]:
                        self.need[i].add(params[root])
                        again.update(callers[i])
                    return
                rows.setdefault((i, root, kind), (local, call.path))

            for i in sorted(work):
                self.analyze(i, report)
            work = again
        return [
            (kind, self.fns[i].name, local, self.fns[i].types[local], last(path))
            for (i, _, kind), (local, path) in rows.items()
        ]


SELF_TEST = """
fn bad(_1: *mut ArrayHeader, _2: *const ArrayHeader) -> f64 {
    let _3: f64;
    let _4: f64;
    bb0: {
        _3 = make(copy _1) -> [return: bb1, unwind unreachable];
    }
    bb1: {
        _4 = js_closure_call0(copy _2) -> [return: bb2, unwind unreachable];
    }
    bb2: {
        _0 = Add(copy _3, copy _4);
        return;
    }
}
fn good(_1: *const ArrayHeader) -> f64 {
    let _3: f64;
    let _4: RuntimeHandleScope;
    let _5: &RuntimeHandleScope;
    let _6: RuntimeHandle<'_>;
    let _7: f64;
    bb0: {
        _3 = make(copy _1) -> [return: bb1, unwind unreachable];
    }
    bb1: {
        _5 = &_4;
        _6 = RuntimeHandleScope::root_nanbox_f64(copy _5, copy _3) -> [return: bb2, unwind unreachable];
    }
    bb2: {
        _7 = js_closure_call0(copy _1) -> [return: bb3, unwind unreachable];
    }
    bb3: {
        _0 = Add(copy _3, const 1f64);
        return;
    }
}
fn needs(_1: f64) -> f64 {
    let _2: f64;
    bb0: {
        _2 = js_closure_call0(const 0_usize as *const ArrayHeader (PointerWithExposedProvenance)) -> [return: bb1, unwind unreachable];
    }
    bb1: {
        _0 = copy _1;
        return;
    }
}
fn passes(_1: *const ArrayHeader) -> f64 {
    let _2: f64;
    bb0: {
        _2 = make(copy _1) -> [return: bb1, unwind unreachable];
    }
    bb1: {
        _0 = needs(move _2) -> [return: bb2, unwind unreachable];
    }
    bb2: {
        return;
    }
}
fn list(_1: *const ArrayHeader) -> usize {
    let _2: std::vec::Vec<f64>;
    let _3: f64;
    bb0: {
        _2 = fill(copy _1) -> [return: bb1, unwind unreachable];
    }
    bb1: {
        _3 = js_closure_call0(copy _1) -> [return: bb2, unwind unreachable];
    }
    bb2: {
        _0 = consume(move _2) -> [return: bb3, unwind unreachable];
    }
    bb3: {
        return;
    }
}
"""


def self_test():
    # `good` with its scope dropped in front of the collecting call is red.
    early = SELF_TEST.replace(
        "        _7 = js_closure", "        drop(_4) -> [return: bb4, unwind unreachable];\n    }\n    bb3: {\n        _7 = js_closure"
    ).replace("[return: bb3, unwind unreachable];\n    }\n    bb3: {\n        _0 = Add(copy _3, const", "[return: bb4, unwind unreachable];\n    }\n    bb4: {\n        _0 = Add(copy _3, const")
    early = early.replace("drop(_4) -> [return: bb4", "drop(_4) -> [return: bb3")
    want = {("after", "bad"), ("passed", "passes"), ("container", "list")}
    for text, sabotage, expected in (
        (SELF_TEST, False, want),
        (SELF_TEST, True, want | {("after", "good")}),
        (early, False, want | {("after", "good")}),
    ):
        got = {(k, n) for k, n, *_ in Program(list(parse(text.splitlines())), sabotage=sabotage).run()}
        if got != expected:
            sys.exit(f"self-test FAILED: got {sorted(got)}, expected {sorted(expected)}")
    print("self-test ok")


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("mir", nargs="*", type=Path)
    ap.add_argument("--alloc", action="store_true", help="count the emergency collection inside an allocation")
    ap.add_argument("--sabotage", choices=["nohandles"])
    ap.add_argument("--tsv", type=Path)
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--max", type=int, help="fail above this many rows")
    ap.add_argument("--self-test", action="store_true")
    a = ap.parse_args()
    if a.self_test:
        self_test()
        return
    if not a.mir:
        ap.error("no MIR file")
    fns = []
    for path in a.mir:
        with path.open(errors="replace") as f:
            fns += parse(f)
    if not fns:
        sys.exit("no function in the input")
    program = Program(fns, a.alloc, a.sabotage is not None)
    rows = sorted(program.run())
    text = "".join("\t".join(r) + "\n" for r in rows)
    if a.tsv:
        a.tsv.write_text("kind\tfunction\tlocal\ttype\tcall\n" + text)
    if a.list:
        print(text, end="")
    kinds = Counter(r[0] for r in rows)
    print(
        f"functions={len(fns)} collecting={len(program.collecting)} rows={len(rows)} "
        f"in={len({r[1] for r in rows})} " + " ".join(f"{k}={kinds[k]}" for k in ("after", "passed", "container"))
    )
    if a.max is not None and len(rows) > a.max:
        sys.exit(f"{len(rows)} unrooted references, at most {a.max} allowed")


if __name__ == "__main__":
    main()
