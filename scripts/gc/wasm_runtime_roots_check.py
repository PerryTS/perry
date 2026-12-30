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
  container  a list of references (Vec, Box, map, their slices, iterators, cells
             and the structs around them) alive across such a call
  inside     such a list handed to library code together with a closure that
             collects: `values.iter().map(style).collect()`
  struct     a tuple, Option or struct with a reference in it, used after such a call
  address    an integer another function takes for the address of a cell
Rust-heap memory is not scanned on any target, so container and inside are the
rows that count for native programs too.
A parameter is its caller's duty (compiled callers store the operands of
runtime calls): it is followed up to the function that made the value.

Tracked are f64, JSValue, pointers to `*Header` types, and integers cast from
one of them. A number held in an f64 is left out only where every definition is
arithmetic. The answer is therefore a list of candidates. A list or a struct of bare
integers is not seen.

A call collects if it can reach a declared poll or compiled code. A direct call
runs the body its path names; a method is found by the type and trait of its
`impl` (read from the source at `--src`). A call through a value:
  Rust ABI   compiled code has none of these, so it runs one of the functions
             whose address is taken at this type
  dyn Trait  one of the closures turned into this type, or one of the impls
  generic F  one of the closures and functions this function is handed
  extern "C" may be compiled code, unless the type has a bool, a usize or a
             pointer to a runtime cell in it: then as for the Rust ABI
A function that runs only its own generic F is judged at each call by what is
handed over there. What a function does on its way to a throw is not counted
for its callers. A call counts as collecting where nothing of the kind is found.
Not seen: a hook another crate fills with a type that is also taken here, and
what a `Drop` or the initialiser of a thread-local runs. `--alloc` counts an
allocation as collecting; on wasm none is (R-COMPILED-POINT, `gc::policy::owe_to_compiled_code`).

`--against main.mir --against-src DIR` prints only the rows the other tree does
not have, matched by function path (closure numbers left out), type, callee and
kind. Functions the other tree lacks are marked `new`, with the one function of
the same name there, if there is one.

Red controls: `--self-test`; and `--sabotage nohandles` forgets every root (of
the first tree only), so its count must be far above the plain one.
"""
import argparse
import functools
import re
import sys
import tempfile
from collections import Counter, defaultdict
from pathlib import Path

POLLS = re.compile(
    r"js_gc_(collect|safepoint|loop_safepoint|memory_pressure)$|manual_gc_collect_now$|gc_safepoint_moving_minor"
    r"|gc_runtime_safepoint|gc_boundary_safepoint_poll$|js_native_call_value$|js_closure_call"
)
# The collector entered from an allocation. There it only notes what is due, for the next point in compiled code
# (R-COMPILED-POINT, `gc::policy::owe_to_compiled_code`).
COLLECTOR = re.compile(r"^(gc_check_trigger\w*|gc_try_emergency_reclaim)$")
# Function pointers that run no compiled code by their contract: the marker's visitors of native handles, and the
# host's wake callback (called from any thread).
NO_JS = re.compile(r"^(observe_(pool_|fetch_)?handle|invoke_host_wake_callback)$")
EMERGENCY = re.compile(r"gc_try_emergency_reclaim$")
ROOTS = re.compile(r"root_(nanbox|raw|string|bigint|args|arg_cells|cells)\w*$|hold_buffer$")
READS = re.compile(r"(get_(nanbox|raw)\w*|into_nanbox_f64|across_\w+|with_(mut|const)_ptr)$")
OWNERS = re.compile(r"\b(Held(?:Values|ValuesIter|List|Buffer)|Pinned(?:Values?)?|Rooted[A-Z]\w*|StackRoots)\b")
CONVERT = re.compile(r"(to_bits|from_bits|js_nanbox_\w+|from_f64|as_f64|as_pointer|extract_pointer|js_nanbox_get_\w+)$")
REFERENCE = re.compile(r"^(f64|(?:[\w:]+::)?JSValue|\*(?:mut|const) (?:[\w:]+::)?\w*Header)$")
# Library types that keep their elements in Rust-heap memory, or walk over such memory.
LISTS = re.compile(
    r"^(Vec|VecDeque|Box|Rc|Arc|(Hash|BTree|Index)(Map|Set)|(Fx|A)Hash(Map|Set)|BinaryHeap|SmallVec"
    r"|(Into|Raw)?Iter(Mut)?|Drain|(R?Chunks|Windows)(Exact)?(Mut)?|Keys|Into(Keys|Values)|Values(Mut)?)$"
)
# Statics have a root scanner (check: gc_runtime_root_holders), and what lies in a cell of the collector is marked with it.
SCANNED = re.compile(r"\b(LocalKey|HotKey|\w*Header|PhantomData)\b")
# A view of all of a list: a root of the one is a root of the other.
WHOLE = re.compile(r"^(deref|deref_mut|as_slice|as_mut_slice|as_ptr|as_mut_ptr|as_ref|as_mut|borrow|borrow_mut|into_boxed_slice|into_vec|into_iter|iter)$")
WORD = re.compile(r"^(u64|i64|usize|isize|\*(mut|const) (u8|\(\)))$")
LOCAL = re.compile(r"_\d+")
CLOSURE = re.compile(r"\{closure@([^{}]*)\}")
ITEM = re.compile(r"\{([\w:]+(?:::<[^{}]*>)?(?:::\w+)*)\}")
FN_POINTER = re.compile(r"^(?:for<[^>]*> )?(?:unsafe )?(?:extern \"[\w-]+\" )?fn\(")
RUNTIME_ONLY = re.compile(r"\b(?:bool|usize|u8|i8)\b|\*(?:mut|const) (?!ClosureHeader|f64)\w*Header\b")
GENERIC = re.compile(r"\b(?:[A-Z][A-Z0-9]*|Self)\b(?!::)|\bimpl ")
FN_CALL = re.compile(r"^<(.*) as (?:std::ops::)?Fn(?:Mut|Once)?<.*>>::call(?:_mut|_once)?$")
COERCED = re.compile(r"= (.*) as (.*) \(PointerCoercion\((ReifyFnPointer|ClosureFnPointer|Unsize)")
OUTSIDE = re.compile(r"^<?(?:std|core|alloc|perry_abi|serde_json)::")
STATIC_KEY = re.compile(r", (?:\w+::)*[A-Z][A-Z0-9_]{2,}>$")
IMPL_AT = re.compile(r"<impl at ([^<>]*?):(\d+):(\d+): \d+:\d+>")


class Fn:
    def __init__(self, name, params, order):
        self.name, self.params, self.order = name, params, order
        self.types, self.blocks = dict(params), []

    def types_of_params(self):
        return [self.types[p] for p in self.order]


def strip_generics(path):
    out, depth = [], 0
    for i, c in enumerate(path):
        if c == "<":
            depth += 1
        elif c == ">" and path[i - 1] != "-":
            depth -= 1
        elif not depth:
            out.append(c)
    return re.sub("(?:::){2,}", "::", "".join(out)).removesuffix("::")


def last(path):
    parts = [p for p in strip_generics(path).split("::") if p]
    return parts[-1] if parts else path


def angle(text, at):
    """The end of the `<...>` that opens at `at`."""
    depth = 0
    for i in range(at, len(text)):
        if text[i] == "<":
            depth += 1
        elif text[i] == ">" and text[i - 1] not in "-=":
            depth -= 1
            if not depth:
                return i
    return len(text)


def without_impls(path):
    """`m::<impl T<u8, KEY>>::f` names a method of `T<u8, KEY>`, where KEY is the type of a thread-local's static:
    nothing generic, unlike `f::<impl Fn()>`."""
    out, at = [], 0
    for m in re.finditer(r"(?:^|(?<=[a-z0-9_]::))<impl ", path):
        end = angle(path, m.start())
        if m.start() >= at and re.match(r">::\w", path[end:]):
            out.append(path[at : m.start()] + "<" + STATIC_KEY.sub(">", path[m.end() : end]))
            at = end
    return "".join(out) + path[at:]


def base(text):
    """The bare name of a type: `&mut a::B<'_, C>` is `B`."""
    text = re.sub(r"^(?:&(?:'\w+ )?(?:mut )?|\*(?:mut|const) |dyn )+", "", text.strip())
    return last(text) if re.match(r"[\w:]+(<|$| \+)", text) else text


def plain(text):
    """A type without lifetimes and module paths, to compare two spellings."""
    text = re.sub(r"for<[^>]*> ", "", text)
    text = re.sub(r" \+ '\w+|<'\w+>|'\w+,? ?", "", text)
    text = re.sub(r"\((dyn [^()]*(?:\([^()]*\))?[^()]*)\)", r"\1", text)
    return re.sub(r"(?:\w+::)+(?=\w)", "", text)


def split_for(text):
    """`Trait for Type` at the top level: (type, trait)."""
    depth = 0
    for i, c in enumerate(text):
        depth += (c in "<([") - (c in ")]" or (c == ">" and text[i - 1] not in "-="))
        if not depth and text.startswith(" for ", i):
            return base(text[i + 5 :]), last(text[:i].strip().lstrip("!"))
    return base(text), None


class Impls:
    """(type, trait) of an `impl`, read where MIR says it is written."""

    def __init__(self, src):
        self.src, self.files, self.seen = src, {}, {}

    @functools.cached_property
    def constants(self):
        """The names that are only ever constant parameters (`<const SLOT: usize>`), never types."""
        values, types = set(), set()
        for path in Path(self.src).glob("**/src/**/*.rs"):
            text = path.read_text(errors="replace")
            values |= set(re.findall(r"[<,]\s*const (\w+):", text))
            types |= set(re.findall(r"\b(?:fn \w+|impl|struct \w+|enum \w+|trait \w+)<(?:[^<>()]*,)?\s*([A-Z][A-Z0-9]*)\s*[:,>]", text))
        return values - types

    def at(self, name):
        m = IMPL_AT.search(name)
        if not m:
            return None
        if m[0] not in self.seen:
            self.seen[m[0]] = self.read(m[1], int(m[2]) - 1, int(m[3]) - 1)
        return self.seen[m[0]]

    def read(self, file, line, col):
        if file not in self.files:
            path = self.src / file
            self.files[file] = path.read_text(errors="replace").splitlines() if path.is_file() else []
        lines = self.files[file]
        if line >= len(lines):
            return None
        text = " ".join([lines[line][col:]] + [t.strip() for t in lines[line + 1 : line + 12]])
        if m := re.match(r"(?:unsafe )?impl\b\s*", text):
            text = text[m.end() :]
            if text.startswith("<"):
                text = text[angle(text, 0) + 1 :]
            head = re.split(r"\{| where ", text)[0].strip()
            return None if "$" in head else split_for(head)
        # A derive: the span is the trait's name, the type follows.
        derive = re.match(r"\w+", text)
        for t in lines[line : line + 40]:
            if m := re.search(r"\b(?:struct|enum|union) (\w+)", t):
                return (m[1], derive[0]) if derive else None
        return None


class Shapes:
    """What a type holds: "list" for references in Rust-heap memory, "struct" for some in the value itself."""

    def __init__(self, src):
        self.fields, self.known = defaultdict(list), {}
        for path in sorted(Path(src).glob("**/src/**/*.rs")) if Path(src) != Path(".") or Path("crates").is_dir() else ():
            text = path.read_text(errors="replace")
            for m in re.finditer(r"^[ ]*(?:pub(?:\([^)]*\))? )?(struct|enum) (\w+)(?:<[^{;(]*?>)?\s*(?:where[^{]*)?([{(])", text, re.M):
                self.fields[m[2]].append(self.body(text, m.end() - 1, m[1] == "enum"))

    @staticmethod
    def body(text, at, enum):
        depth, end = 0, at
        for end in range(at, len(text)):
            depth += {"{": 1, "(": 1, "}": -1, ")": -1}.get(text[end], 0)
            if not depth:
                break
        inner = re.sub(r"//[^\n]*|#\[[^\]]*\]|/\*.*?\*/", "", text[at + 1 : end], flags=re.S)
        out = []
        for part in split_args(inner):
            if enum:
                m = re.search(r"[({](.*)[)}]\s*$", part, re.S)
                out += [re.sub(r"^\s*\w+:(?!:)", "", f).strip() for f in split_args(m[1])] if m else []
            else:
                out.append(re.sub(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:\w+:(?!:))?", "", part).strip())
        return [" ".join(f.split()) for f in out]

    def of(self, t):
        """None, "value", "struct" or "list"."""
        t = re.sub(r"\s+", " ", t.strip())
        if t not in self.known:
            self.known[t] = None  # a type inside itself adds nothing
            self.known[t] = self.look(t)
        return self.known[t]

    def look(self, t):
        if REFERENCE.match(t):
            return "value"
        if m := re.match(r"\*(?:const|mut) (.*)$", t):
            return "list" if re.search(r"(^|::)Vec<|^\*|^\(|^\[|^(f64|(?:[\w:]+::)?JSValue)$", m[1]) and self.of(m[1]) else None
        if t.startswith("&"):
            inner = self.of(re.sub(r"^&(?:'\w+ )?(?:mut )?", "", t))
            return inner if inner != "value" else None
        if t.startswith(("fn(", "dyn ", "impl ", "{", "unsafe ", "extern ", "for<")) or OWNERS.search(t.split("<")[0]) or SCANNED.search(t.split("<")[0]):
            return None
        if t.startswith("["):
            inner = split_args(t[1:-1].replace(";", ","))[0]
            return ("struct" if re.search(r"; [^;\]]*\]$", t) else "list") if self.of(inner) else None
        if t.startswith("("):
            return self.most(self.of(a) for a in split_args(t[1:-1]))
        m = re.match(r"([\w:]+?)(?:::)?(?:<(.*)>)?$", t)
        if not m:
            return None
        if m[1].startswith("perry_parser::"):  # a syntax tree has numbers, no values
            return None
        name, args = last(m[1]), [a for a in split_args(m[2] or "") if not a.startswith("'")]
        if name in ("Box", "Rc", "Arc") and args and args[0].startswith("dyn "):
            return None
        inside = [self.of(a) for a in args]
        if LISTS.match(name) and "array::" not in m[1]:
            return "list" if any(inside) else None
        # Only a name one struct has: two of them would lend each other their fields.
        if not OUTSIDE.match(m[1]) and len(own := self.fields.get(name, ())) == 1:
            inside += [self.of(f) for f in own[0]]
        return self.most(inside)

    @staticmethod
    def most(kinds):
        kinds = set(kinds)
        return "list" if "list" in kinds else "struct" if kinds & {"value", "struct"} else None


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


def parse(lines, taken=None):
    """The functions; `taken` collects (value, type, kind) of coerced callables."""
    fn, constant = None, {}
    for line in lines:
        if taken is not None and "PointerCoercion(" in line and (m := COERCED.search(line)):
            value = re.fullmatch(r"(?:copy|move) (_\d+)", m[1])
            if m[3] != "Unsize" or "dyn " in m[2]:
                taken.append(((fn.types if fn else constant).get(value[1], "") if value else m[1], m[2], m[3]))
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
            if line[:1] not in " }\n":
                constant = {}
            elif m := re.match(r"\s+let (?:mut )?(_\d+): (.*);$", line):
                constant[m[1]] = m[2]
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
    __slots__ = ("dest", "path", "args", "key", "indirect", "returns")

    def __init__(self, text):
        m = CALL.match(text)
        self.dest, body, self.returns = m[1], m[2], bool(m[3])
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


LIBRARY = -1


class Program:
    def __init__(self, fns, alloc=False, sabotage=False, taken=(), src=Path(".")):
        self.fns, self.sabotage = fns, sabotage
        self.impls, self.shapes = Impls(src), Shapes(src)
        self.by_key, self.by_path, self.closures = defaultdict(list), defaultdict(list), {}
        self.methods, self.by_trait = defaultdict(list), defaultdict(list)
        self.unplaced = defaultdict(list)
        for i, f in enumerate(fns):
            key = (last(f.name), len(f.params))
            self.by_key[key].append(i)
            if "{closure#" in f.name:
                if f.params and (m := CLOSURE.search(f.params[0][1])):
                    self.closures[m[1]] = i
            elif "<impl at " in f.name:
                if found := self.impls.at(f.name):
                    self.methods[(found[0], *key)].append(i)
                    if found[1]:
                        self.by_trait[(found[1], *key)].append(i)
                else:
                    self.unplaced[key].append(i)
            else:
                path = strip_generics(f.name)
                self.by_path[(path, len(f.params))].append(i)
                if "::" in path:  # the default body of a trait's method
                    self.methods[(path.split("::")[-2], *key)].append(i)
        self.calls = [[[Call(s) if is_call(s) else None for s in b] for b in f.blocks] for f in fns]
        self.taken = defaultdict(set)
        for value, type_, kind in taken:
            self.taken[plain(type_)].add(self.value(value))
        self.seed = lambda k: POLLS.search(k) or (alloc and (EMERGENCY.search(k) or COLLECTOR.search(k)))
        self.inside_allocation = lambda k: not alloc and COLLECTOR.search(k)
        self.found, self.stats, self.wide, self.out = {}, Counter(), {}, {}
        self.hand_out()
        self.solve_collecting()
        self.need = defaultdict(set)
        self.take_addresses()

    def take_addresses(self):
        """`addresses`: the integer parameters a function takes for the address of a cell, by itself or in a callee."""
        self.addresses, callers, work = defaultdict(set), defaultdict(set), set()
        for i, f in enumerate(self.fns):
            for call in (c for b in self.calls[i] for c in b if c):
                if any(WORD.match(f.types.get(l[0], "")) for a in call.args if (l := LOCAL.search(a))):
                    for k in self.callees(i, call):
                        callers[k].add(i)
            if any(WORD.match(t) for t in f.types.values()):
                work.add(i)
        while work:
            again = set()
            for i in work:
                f = self.fns[i]
                mine = {k for k, p in enumerate(f.order) if WORD.match(f.types[p])}
                if not mine - self.addresses[i]:
                    continue
                refs = self.prepare(i)[0]
                found = {k for k in mine if f.order[k] in refs}
                if not found <= self.addresses[i]:
                    self.addresses[i] |= found
                    again |= callers[i]
            work = again

    def value(self, text):
        """The body a callable value or type runs, LIBRARY for another crate's, None where it is unknown."""
        if m := CLOSURE.search(text):
            return self.closures.get(m[1])
        if m := ITEM.search(text):
            text = m[1]
        text = strip_generics(text.removeprefix("const "))
        ids = self.named(text)
        return ids[0] if ids else LIBRARY if "::" in text and not last(text).startswith("js_") else None

    def named(self, path, n=None):
        """The functions `path` names. A header leaves out leading modules a use of it prints, or the reverse."""
        if not hasattr(self, "ends"):
            self.ends = defaultdict(list)
            for (p, k), ids in self.by_path.items():
                self.ends[last(p)].append((p, k, ids))
        found = [(p, ids) for p, k, ids in self.ends.get(last(path), ()) if n in (None, k)]
        exact = [i for p, ids in found if p == path for i in ids]
        if m := re.search(r"(?:^|::)([A-Z]\w*::\w+)$", path):  # a method: its type must be there too
            found = [(p, ids) for p, ids in found if ("::" + p).endswith("::" + m[1])]
        return exact or [
            i for p, ids in found if ("::" + path).endswith("::" + p) or ("::" + p).endswith("::" + path) for i in ids
        ]

    def hand_out(self):
        """For each function, the callables its generic parameters stand for."""
        self.handed, edges, work = defaultdict(set), defaultdict(set), set()
        for i, f in enumerate(self.fns):
            for call in (c for b in self.calls[i] for c in b if c):
                if call.indirect or FN_CALL.match(call.path):
                    continue
                types = [f.types.get(l[0], "") if (l := LOCAL.search(a)) else a for a in call.args]
                values, open_, _ = self.given(i, call)
                pointers = {plain(t) for t in types if "dyn Fn" in plain(t)}
                for callee in self.resolve(i, call):
                    self.handed[callee] |= values | pointers
                    if open_:
                        edges[i].add(callee)
                    work.add(callee)
        # A closure sees the parameters of the function it is written in.
        outer = defaultdict(list)
        for i, f in enumerate(self.fns):
            if "::{closure#" not in f.name:
                outer[f.name].append(i)
        for i, f in enumerate(self.fns):
            if "::{closure#" in f.name:
                for o in outer.get(f.name.split("::{closure#")[0], ()):
                    edges[o].add(i)
                    work.add(o)
        while work:
            i = work.pop()
            for callee in edges[i]:
                if not self.handed[i] <= self.handed[callee]:
                    self.handed[callee] |= self.handed[i]
                    work.add(callee)

    def fits(self, i, call, k):
        """Can the arguments of `call` be the parameters of body `k`?"""
        for a, (_, want) in zip(call.args, self.fns[k].params):
            m = re.fullmatch(r"(?:copy|move) (_\d+)", a)
            have = self.fns[i].types.get(m[1]) if m else None
            if have and not GENERIC.search(have) and not GENERIC.search(want) and "dyn" not in have + want:
                if plain(have) != plain(want):
                    return False
        return True

    def resolve(self, i, call):
        """The bodies a direct call may run."""
        path, n = call.path, len(call.args)
        if not path.startswith("<") and (exact := self.named(strip_generics(path), n)):
            return exact
        key, trait, owner = (call.key, n), None, None
        if path.startswith("<") and (m := re.match(r"<(.*) as (.*)$", path[: angle(path, 0)])):
            owner, trait = m[1], last(m[2])
            if re.fullmatch(r"&?(mut )?([A-Z][A-Z0-9]*|Self)", owner) or owner.startswith(("impl ", "dyn ")):
                default = self.methods.get((trait, *key), [])
                return self.by_trait.get((trait, *key), []) + default
            own = [k for k in self.methods.get((base(owner), *key), ()) if self.impls.at(self.fns[k].name)[1:] == (trait,)] if (
                base(owner) != trait
            ) else []
            return own or self.methods.get((trait, *key), []) + [k for k in self.unplaced.get(key, ()) if self.fits(i, call, k)]
        if m := re.search(r"<impl (?=[\w<&*(\[])", path):
            owner = split_for(path[m.end() : angle(path, m.start())])[0]
        else:
            parts = [p for p in strip_generics(path).split("::") if p]
            owner = parts[-2] if len(parts) > 1 else None
        if owner and (own := self.methods.get((owner, *key))):
            return own
        if OUTSIDE.match(path):
            return []
        maybe = [k for k in self.unplaced.get(key, ()) if self.fits(i, call, k)]
        if not maybe and not path.startswith("<") and self.by_key.get(key):
            self.stats["library, same name here"] += 1
        if call.key.startswith(("js_", "perry_")):  # declared again in an extern block
            maybe += [k for k in self.by_key.get(key, ()) if k not in maybe]
        return maybe

    def through(self, i, call):
        """(bodies, unknown): what a call through a value may run."""
        text = call.path
        if text.startswith(("copy ", "move ")):
            local = re.fullmatch(r"(?:copy|move) (_\d+)", text)
            types = {self.fns[i].types.get(local[1], "") if local else text}
        else:
            m = FN_CALL.match(text)
            if m and (c := CLOSURE.search(m[1])) and not m[1].startswith("dyn "):
                k = self.closures.get(c[1])
                return ([k], False) if k is not None else ([], True)
            types = {m[1] if m else text}
        bodies, unknown = set(), False
        for t in types:
            t = re.sub(r"^(?:&(?:'\w+ )?(?:mut )?|std::boxed::Box<|Box<)+", "", t)
            if "dyn " in t:
                want = re.sub(r"^.*?(dyn .*?)>*$", r"\1", plain(t))
                known = self.dyn().get(want.strip("()"), set())
            elif FN_POINTER.match(t):
                known = self.pointer(plain(t))
            else:
                known = self.handed[i]
            unknown |= not known
            for k in known:
                if k is None:
                    unknown = True
                elif isinstance(k, str):  # a pointer that is handed on
                    more = self.pointer(k) if FN_POINTER.match(k) else self.dyn().get(re.sub(r"^.*?(dyn .*?)>*$", r"\1", k).strip("()"))
                    unknown |= not more or None in more
                    bodies |= {x for x in more or () if x not in (None, LIBRARY)}
                elif k != LIBRARY:
                    bodies.add(k)
        return sorted(bodies), unknown

    def pointer(self, t):
        """The functions whose address is taken at type `t`; none if it may be compiled code."""
        if 'extern "' in t and not RUNTIME_ONLY.search(t):
            return set()
        if t == "fn() -> T":  # the initialiser of a thread-local or a cell
            return {LIBRARY}
        if not GENERIC.search(t):
            return self.taken.get(t, set())
        if t not in self.wide:
            like = re.compile(".*".join(re.escape(part) for part in GENERIC.split(t)))
            self.wide[t] = {v for u, vs in self.taken.items() if like.fullmatch(u) for v in vs}
        return self.wide[t]

    def dyn(self):
        if not hasattr(self, "objects"):
            self.objects = defaultdict(set)
            for t, v in self.taken.items():
                if "dyn " in t:
                    self.objects[re.sub(r"^.*?(dyn .*?)>*$", r"\1", t).strip("()")] |= v
        return self.objects

    def given(self, i, call):
        """(bodies, open, unknown): the callables a direct call hands over, LIBRARY for another crate's; open if one is
        generic here."""
        types = [self.fns[i].types.get(l[0], "") if (l := LOCAL.search(a)) else a for a in call.args]
        text = " ".join([call.path] + types)
        bodies = {self.closures[c] for c in CLOSURE.findall(text) if c in self.closures}
        bodies |= {v for m in ITEM.findall(text) if (v := self.value("{" + m + "}")) is not None}
        unknown = False
        for t in types:
            t = re.sub(r"^(?:&(?:'\w+ )?(?:mut )?)+", "", t)
            # Library code that takes a C function keeps it (`atexit`).
            if FN_POINTER.match(t) and 'extern "' not in t:
                more = self.pointer(plain(t))
                unknown |= not more or None in more
                bodies |= more - {None}
        return bodies, bool(GENERIC.search(without_impls(call.path)) or any(GENERIC.search(STATIC_KEY.sub(">", t)) for t in types)), unknown

    def look(self, i, call):
        """(bodies, given, open, unknown) of any call: what it runs, what that may run in turn."""
        if call not in self.found:
            m = FN_CALL.match(call.path)
            method = re.match(r"<(?:&(?:mut )?)?dyn .* as ", call.path) and not m
            if m or (call.indirect and not method):
                bodies, unknown = self.through(i, call)
                mine = bool(m) and not CLOSURE.search(m[1]) and bool(GENERIC.search(m[1])) and "dyn " not in m[1]
                out = bodies, set(), mine, unknown
                self.stats["value, own generic" if mine else "value, unknown" if unknown else "value"] += 1
            else:
                bodies = self.resolve(i, call)
                given, open_, unknown = self.given(i, call)
                if not bodies:
                    # Library code runs what it is handed.
                    bodies, given = given - {LIBRARY}, set()
                    unknown |= call.key.startswith("js_")  # a body of another crate
                    self.stats["library"] += 1
                else:
                    unknown = False
                    self.stats["body"] += 1
                out = sorted(bodies), given, open_, unknown
            self.found[call] = out
        return self.found[call]

    def callees(self, i, call):
        """Indices of the bodies `call` may run."""
        return self.look(i, call)[0]

    def solve_collecting(self):
        """`collecting`: the functions that can collect by themselves; `runs`: those that run their generic F."""
        callers = defaultdict(set)
        self.collecting = {i for i, f in enumerate(self.fns) if self.seed(last(f.name))}
        self.runs = set()
        for i in range(len(self.fns)):
            for call in (c for b in self.calls[i] for c in b if c):
                bodies, given, *_ = self.look(i, call)
                for k in {*bodies, *given}:
                    callers[k].add(i)
        work = set(range(len(self.fns)))
        while work:
            again = set()
            for i in work:
                hot, runs = i in self.collecting, i in self.runs
                for call in self.returning(i):
                    collects, own = self.effect(i, call)
                    hot |= collects
                    runs |= own
                if hot > (i in self.collecting) or runs > (i in self.runs):
                    again |= callers[i]
                    if hot:
                        self.collecting.add(i)
                    if runs:
                        self.runs.add(i)
            work = again

    def returning(self, i):
        """The calls of function `i` a path to its return passes. After the others nothing of a caller is used."""
        if i not in self.out:
            blocks, before = self.fns[i].blocks, defaultdict(set)
            for b, block in enumerate(blocks):
                for n in successors(block):
                    before[n].add(b)
            work = [b for b, block in enumerate(blocks) if block and block[-1] == "return"]
            seen = set(work)
            while work:
                for b in before[work.pop()] - seen:
                    seen.add(b)
                    work.append(b)
            self.out[i] = [c for b in sorted(seen) for c in self.calls[i][b] if c]
        return self.out[i]

    def effect(self, i, call):
        """(can collect whatever this function is handed, runs what this function is handed)."""
        bodies, given, open_, unknown = self.look(i, call)
        # What throws or aborts leaves this frame: nothing is used after it.
        if not call.returns or self.inside_allocation(call.key) or NO_JS.search(call.key):
            return False, False
        if self.seed(call.key):
            return True, False
        # A caller's F arrives in a parameter. Without one, the generics here are types of data.
        open_ = open_ and self.takes_callable(i)
        if FN_CALL.match(call.path) and open_:
            return False, True
        own = False
        nested = self.fns[i].name + "::{closure#"
        for k in bodies:
            if k in self.collecting:
                return True, False
            if k in self.runs:
                if self.fns[k].name.startswith(nested):  # a closure of this function runs our F
                    own = True
                    continue
                if not given and not open_:
                    return True, False
                own |= open_
                for v in given:
                    if v in self.collecting:
                        return True, False
                    own |= v in self.runs
        return unknown, own

    def takes_callable(self, i):
        """Can function `i` be handed a callable of its caller: is a type parameter in the type of a parameter?"""
        f = self.fns[i]
        return "{closure#" in f.name or any(
            "impl " in t or any(n not in self.impls.constants for n in re.findall(r"\b(?:[A-Z][A-Z0-9]*|Self)\b(?!::)", t))
            for t in f.types_of_params()
        )

    def collects(self, i, call):
        """Can `call` collect, for any of the callers of function `i`?"""
        hot, own = self.effect(i, call)
        if hot or not own:
            return hot
        known = self.handed[i]
        return not known or any(isinstance(v, str) or v in self.collecting for v in known)

    def prepare(self, i):
        """Tracked locals of function `i`, joined with their copies and casts."""
        f, parent = self.fns[i], {}
        up = defaultdict(set)  # the lists a view or an iterator was taken from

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
            elif t != "f64" and (kind := self.shapes.of(t)):
                refs[l] = "container" if kind == "list" else "struct"
        for block in self.calls[i]:
            for call in (c for c in block if c):
                taken = [set(self.addresses[k]) for k in self.callees(i, call) if self.addresses.get(k)]
                for k in set().union(*taken) if taken else ():
                    if k < len(call.args) and (l := LOCAL.search(call.args[k])) and l[0] not in refs:
                        if WORD.match(f.types.get(l[0], "")):
                            refs[l[0]] = "address"
        grew = True
        while grew:
            grew = False
            for d, s in made:
                for a, b in ((d, s), (s, d)):
                    if refs.get(b) in ("value", "address") and a not in refs and WORD.match(f.types.get(a, "")):
                        refs[a], grew = refs[b], True
        for d, s in made:
            if d in refs and s in refs:
                parent[find(d)] = find(s)
        lists = lambda text: [l for l in dict.fromkeys(LOCAL.findall(text)) if refs.get(l) in ("container", "struct")]
        for b, block in enumerate(f.blocks):
            for s, text in enumerate(block):
                call, m = self.calls[i][b][s], re.match(r"(_\d+) = (.*)$", text)
                dest = call.dest if call else m and m[1]
                if refs.get(dest) not in ("container", "struct"):
                    # A closure or a struct made around a list.
                    if not call and m and dest not in refs and re.search(r"[{(]", m[2]) and (got := lists(m[2])):
                        if any(refs[l] == "container" for l in got) and (CLOSURE.match(m[2]) or CLOSURE.match(f.types.get(dest, ""))):
                            refs[dest] = "container"
                            up[dest] |= set(got)
                    continue
                if call:
                    if self.resolve(i, call) and not call.indirect:
                        continue
                    got = lists(" ".join(call.args))
                    if WHOLE.match(call.key) and len(got) == 1 and refs[got[0]] == refs[dest] == "container":
                        parent[find(dest)] = find(got[0])
                    else:
                        up[dest] |= set(got)
                elif re.match(r"&(?:mut |raw (?:const|mut) )?(?:_\d+|\(\*_\d+\))$", m[2]) and (got := lists(m[2])) and refs[got[0]] == refs[dest]:
                    parent[find(dest)] = find(got[0])
                else:
                    up[dest] |= set(lists(m[2]))
        self.above = {}
        for l in up:
            seen, work = set(), [l]
            while work:
                for n in up.get(work.pop(), ()):
                    if n not in seen:
                        seen.add(n)
                        work.append(n)
            self.above[l] = {find(n) for n in seen}
            # A list that is a view of an array in this frame.
            ends = [n for n in seen if not up.get(n)]
            if refs[l] == "container" and ends and all(refs[n] == "struct" for n in ends):
                refs[l] = "struct"
        return refs, find

    def analyze(self, i, report):
        f, calls = self.fns[i], self.calls[i]
        if not any(c and self.collects(i, c) for b in calls for c in b):
            return
        refs, find = self.prepare(i)
        if not refs:
            return
        above = self.above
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
            if call.dest in refs and (READS.search(call.key) or owner):
                facts = facts | {(find(call.dest), scope if owner else None)}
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
                if call and self.collects(i, call):
                    rooted = {c for c, _ in facts}
                    free = lambda l: find(l) not in rooted and not above.get(l, set()) & rooted
                    # What a view was taken from is the parameter's caller's duty as the view itself is.
                    root = lambda l: next((r for r in sorted(above.get(l, ())) if r in params), find(l))
                    for l in after[s] - {call.dest}:
                        if free(l):
                            report(i, l, root(l), params, "after" if refs[l] == "value" else refs[l], call)
                    if not call.indirect and any(k != LIBRARY for k in self.callees(i, call)) and not self.resolve(i, call):
                        for l in LOCAL.findall(" ".join(call.args)):
                            if refs.get(l) == "container" and free(l):
                                report(i, l, root(l), params, "inside", call)
                    for callee in self.callees(i, call):
                        for k in self.need[callee]:
                            for l in LOCAL.findall(call.args[k]) if k < len(call.args) else ():
                                if l in refs and free(l):
                                    kind = {"value": "passed", "container": "container"}.get(refs[l], refs[l])
                                    report(i, l, root(l), params, kind, call)
                facts = step(b, s, facts)

    def run(self):
        rows = {}
        work = {i for i in range(len(self.fns)) if any(c and self.collects(i, c) for b in self.calls[i] for c in b)}
        callers = defaultdict(set)
        for i in list(work):
            for call in (c for b in self.calls[i] for c in b if c):
                for callee in self.callees(i, call):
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
            (kind, self.title(i), local, self.fns[i].types[local], last(path))
            for (i, _, kind), (local, path) in rows.items()
        ]

    def title(self, i):
        """The function's path, with the type of its `impl` for the line it is on."""
        name = self.fns[i].name
        found = self.impls.at(name)
        return IMPL_AT.sub("<" + (f"{found[0]} as {found[1]}" if found[1] else found[0]) + ">", name) if found else name


def compare(rows, names, others, other_names):
    """The rows the other program does not have, as (state, was, row)."""
    path = lambda name: re.sub(r"\{closure#\d+\}", "{closure}", name)
    match = lambda r: (r[0], path(r[1]), plain(r[3]), r[4])
    have, known = Counter(map(match, others)), set(map(path, other_names))
    ours, by_last = set(map(path, names)), defaultdict(set)
    for n in known - ours:  # renamed or moved: gone from its old path
        by_last[last(n)].add(n)
    out = []
    for r in rows:
        p = path(r[1])
        was = by_last.get(last(p), set()) if p not in known and "{closure}" not in last(p) else set()
        if p not in known and "{closure}" in p:
            was = {n + p[p.index("::{closure}") :] for n in by_last.get(last(p[: p.index("::{closure}")]), ())}
        old = next(iter(was)) if len(was) == 1 else None
        key = match(r) if old is None else (r[0], old, plain(r[3]), r[4])
        if have[key]:
            have[key] -= 1
            continue
        out.append(("same" if p in known else "renamed" if old else "new", old or "", r))
    return out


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


# What a call through a value or by a method name reaches. `quiet*` hold a
# reference across a call that cannot collect, `loud*` across one that can.
CALLS = """
fn runs_js() -> () {
    bb0: {
        _0 = js_gc_collect() -> [return: bb1, unwind unreachable];
    }
    bb1: {
        return;
    }
}
fn runs_js(_1: u8) -> () {
    bb0: {
        _0 = js_gc_collect() -> [return: bb1, unwind unreachable];
    }
    bb1: {
        return;
    }
}
fn runs_js_and_throws(_1: bool) -> () {
    bb0: {
        switchInt(copy _1) -> [0: bb3, otherwise: bb1];
    }
    bb1: {
        _0 = js_gc_collect() -> [return: bb2, unwind unreachable];
    }
    bb2: {
        _0 = js_throw() -> unwind unreachable;
    }
    bb3: {
        return;
    }
}
fn idle() -> () {
    bb0: {
        return;
    }
}
fn table() -> () {
    let _1: fn();
    let _2: fn(u32);
    let _3: &dyn std::ops::Fn(u8);
    let _4: &{closure@src/a.rs:1:1: 1:2};
    let _5: extern "C" fn(usize) -> bool;
    bb0: {
        _5 = idle as extern "C" fn(usize) -> bool (PointerCoercion(ReifyFnPointer(Safe), Implicit));
        _1 = idle as fn() (PointerCoercion(ReifyFnPointer(Safe), Implicit));
        _2 = runs_js as fn(u32) (PointerCoercion(ReifyFnPointer(Safe), Implicit));
        _3 = copy _4 as &dyn std::ops::Fn(u8) (PointerCoercion(Unsize, Implicit));
        return;
    }
}
fn table::{closure#0}(_1: &{closure@src/a.rs:1:1: 1:2}, _2: u8) -> () {
    bb0: {
        return;
    }
}
fn user::{closure#0}(_1: &{closure@src/a.rs:2:1: 2:2}) -> () {
    bb0: {
        _0 = runs_js() -> [return: bb1, unwind unreachable];
    }
    bb1: {
        return;
    }
}
fn m::<impl at src/a.rs:3:1: 3:9>::go(_1: &Calm) -> () {
    bb0: {
        return;
    }
}
fn m::<impl at src/a.rs:4:1: 4:9>::go(_1: &Wild) -> () {
    bb0: {
        _0 = runs_js() -> [return: bb1, unwind unreachable];
    }
    bb1: {
        return;
    }
}
fn apply(_1: impl Fn(), _2: *const ArrayHeader) -> f64 {
    let _3: f64;
    let _4: ();
    bb0: {
        _3 = make(copy _2) -> [return: bb1, unwind unreachable];
    }
    bb1: {
        _4 = <impl Fn() as std::ops::Fn<()>>::call(copy _1, const ()) -> [return: bb2, unwind unreachable];
    }
    bb2: {
        _0 = Add(copy _3, const 1f64);
        return;
    }
}
fn with(_1: F) -> () {
    bb0: {
        _0 = <F as FnOnce<()>>::call_once(move _1, const ()) -> [return: bb1, unwind unreachable];
    }
    bb1: {
        return;
    }
}
fn m::<impl at src/a.rs:5:1: 5:9>::keep(_1: F) -> () {
    bb0: {
        _0 = with::<F>(move _1) -> [return: bb1, unwind unreachable];
    }
    bb1: {
        return;
    }
}
fn m::<impl at src/a.rs:5:1: 5:9>::hold(_1: &Slot<T, S>, _2: F) -> () {
    bb0: {
        _0 = with::<F>(move _2) -> [return: bb1, unwind unreachable];
    }
    bb1: {
        return;
    }
}
fn user() -> f64 {
    let _1: {closure@src/a.rs:2:1: 2:2};
    bb0: {
        _0 = apply(move _1, const 0_usize as *const ArrayHeader (PointerWithExposedProvenance)) -> [return: bb1, unwind unreachable];
    }
    bb1: {
        return;
    }
}
"""
AROUND = """
fn NAME(_1: *const ArrayHeader, _2: TYPE) -> f64 {
    let _3: f64;
    let _4: ();
    bb0: {
        _3 = make(copy _1) -> [return: bb1, unwind unreachable];
    }
    bb1: {
        _4 = CALL -> [return: bb2, unwind unreachable];
    }
    bb2: {
        _0 = Add(copy _3, const 1f64);
        return;
    }
}
"""
AROUNDS = [
    ("quiet_pointer", "fn()", "copy _2()"),
    ("loud_pointer", "fn(u32)", "copy _2(const 1_u32)"),
    ("loud_unknown_pointer", "fn(u64)", "copy _2(const 1_u64)"),
    ("loud_c_pointer", 'extern "C" fn()', "copy _2()"),
    ("quiet_c_pointer", 'extern "C" fn(usize) -> bool', "copy _2(const 1_usize)"),
    ("quiet_generic", "u8", "with::<{closure@src/a.rs:1:1: 1:2}>(const ZeroSized: {closure@src/a.rs:1:1: 1:2})"),
    ("loud_generic", "u8", "with::<{closure@src/a.rs:2:1: 2:2}>(const ZeroSized: {closure@src/a.rs:2:1: 2:2})"),
    ("quiet_impl", "u8", "m::<impl Slot<u8>>::keep::<{closure@src/a.rs:1:1: 1:2}>(const ZeroSized: {closure@src/a.rs:1:1: 1:2})"),
    ("loud_impl", "u8", "m::<impl Slot<u8>>::keep::<{closure@src/a.rs:2:1: 2:2}>(const ZeroSized: {closure@src/a.rs:2:1: 2:2})"),
    ("quiet_static", "u8", "m::<impl Slot<u8, KEY>>::keep::<{closure@src/a.rs:1:1: 1:2}>(const ZeroSized: {closure@src/a.rs:1:1: 1:2})"),
    ("quiet_static_self", "&m::Slot<u8, m::KEY>", "m::<impl Slot<u8, KEY>>::hold::<{closure@src/a.rs:1:1: 1:2}>(copy _2, const ZeroSized: {closure@src/a.rs:1:1: 1:2})"),
    ("quiet_item", "u8", "with::<fn(&Cell<u8>) -> u8 {std::cell::Cell::<u8>::get}>(std::cell::Cell::<u8>::get)"),
    ("loud_nothing_handed", "u8", "with::<u8>(copy _2)"),
    ("quiet_object", "&dyn std::ops::Fn(u8)", "<dyn std::ops::Fn(u8) as std::ops::Fn<(u8,)>>::call(copy _2, const (1_u8,))"),
    ("quiet_method", "&Calm", "m::Calm::go(copy _2)"),
    ("loud_method", "&Wild", "m::Wild::go(copy _2)"),
    ("quiet_same_name", "&Page", "page::Page::runs_js(copy _2)"),
    ("quiet_throw", "bool", "runs_js_and_throws(copy _2)"),
    ("quiet_trigger", "u8", "gc_check_trigger()"),
    ("quiet_atexit", 'extern "C" fn()', "atexit(copy _2)"),
    ("loud_const_generic", "u8", "runs_js::<0>()"),
    ("quiet_library", "&Vec<u8>", "Vec::<u8>::go(copy _2)"),
    ("loud_trait", "&Wild", "<Wild as Go>::go(copy _2)"),
    ("quiet_trait", "&Calm", "<Calm as Go>::go(copy _2)"),
]


# Lists and structs of references. Each `find_*` is a row of the kind after it; the `calm_*` are none.
HELD = """
fn NAME(_1: *const ArrayHeader) -> usize {
    let _2: TYPE;
    let _3: VIEW;
    let _4: f64;
    let _5: RuntimeHandleScope;
    let _6: &RuntimeHandleScope;
    bb0: {
        _2 = fill(copy _1) -> [return: bb1, unwind unreachable];
    }
    bb1: {
        _6 = &_5;
        TAKE;
    }
    bb2: {
        ROOT;
    }
    bb3: {
        CALL;
    }
    bb4: {
        _0 = consume(copy _3) -> [return: bb5, unwind unreachable];
    }
    bb5: {
        return;
    }
}
fn address(_1: usize) -> usize {
    let _2: *const ArrayHeader;
    bb0: {
        _2 = copy _1 as *const ArrayHeader (PointerWithExposedProvenance);
        _0 = length(copy _2) -> [return: bb1, unwind unreachable];
    }
    bb1: {
        return;
    }
}
"""
GOTO, NEXT = "goto -> bb{}", " -> [return: bb{}, unwind unreachable]"
RUNS = "_4 = js_closure_call0(copy _1)" + NEXT.format(4)
HELDS = [  # name, type, type of the view, how it is taken, root, call, kind of the row
    ("find_pairs", "Vec<(f64, f64)>", "&[(f64, f64)]", "_3 = <Vec<(f64, f64)> as Deref>::deref(copy _2)", None, RUNS, "container"),
    ("find_nested", "Vec<Vec<f64>>", "std::slice::Iter<'_, Vec<f64>>", "_3 = core::slice::<impl [Vec<f64>]>::iter(copy _2)", None, RUNS, "container"),
    ("find_option", "Option<Box<[f64]>>", "&Option<Box<[f64]>>", "_3 = &_2", None, RUNS, "container"),
    ("find_field", "Vec<Entry>", "&Vec<Entry>", "_3 = &_2", None, RUNS, "container"),
    ("find_pointer", "Vec<f64>", "*const f64", "_3 = Vec::<f64>::as_ptr(copy _2)", None, RUNS, "container"),
    ("find_struct", "Entry", "&Entry", "_3 = &_2", None, RUNS, "struct"),
    ("find_array", "[f64; 2]", "&[f64]", "_3 = copy _2 as &[f64] (PointerCoercion(Unsize, Implicit))", None, RUNS, "struct"),
    ("find_address", "usize", "usize", "_3 = copy _2", None, RUNS, "address"),
    ("find_inside", "Vec<f64>", "usize", "_3 = const 0_usize", None, "_4 = std::iter::for_each::<{closure@src/a.rs:2:1: 2:2}>(move _2, const ZeroSized: {closure@src/a.rs:2:1: 2:2})" + NEXT.format(4), "inside"),
    ("calm_inside", "Vec<f64>", "usize", "_3 = const 0_usize", None, "_4 = std::iter::for_each::<{closure@src/a.rs:1:1: 1:2}>(move _2, const ZeroSized: {closure@src/a.rs:1:1: 1:2})" + NEXT.format(4), None),
    ("calm_rooted", "Vec<f64>", "&[f64]", "_3 = <Vec<f64> as Deref>::deref(copy _2)", "_4 = RuntimeHandleScope::root_nanbox_f64_slice(copy _6, copy _3)", RUNS, None),
    ("calm_number", "Vec<Plain>", "&Vec<Plain>", "_3 = &_2", None, RUNS, None),
    ("calm_usize", "usize", "usize", "_3 = copy _2", None, RUNS, None),
]


CALLS += """
fn typed(_1: &Slot<u8>) -> *mut T {
    bb0: {
        _0 = with::<T, {closure@src/a.rs:1:1: 1:2}>(const ZeroSized: {closure@src/a.rs:1:1: 1:2}) -> [return: bb1, unwind unreachable];
    }
    bb1: {
        return;
    }
}
fn typed_wild(_1: &Slot<u8>) -> *mut T {
    bb0: {
        _0 = with::<T, {closure@src/a.rs:2:1: 2:2}>(const ZeroSized: {closure@src/a.rs:2:1: 2:2}) -> [return: bb1, unwind unreachable];
    }
    bb1: {
        return;
    }
}
""".lstrip("\n")
AROUNDS += [
    ("quiet_data_generic", "&Slot<u8>", "typed::<ArrayHeader>(copy _2)"),
    ("loud_data_generic", "&Slot<u8>", "typed_wild::<ArrayHeader>(copy _2)"),
]


def program(text, **more):
    taken = []
    return Program(list(parse(text.splitlines(), taken)), taken=taken, **more)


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
        got = {(k, n) for k, n, *_ in program(text, sabotage=sabotage).run()}
        if got != expected:
            sys.exit(f"self-test FAILED: got {sorted(got)}, expected {sorted(expected)}")
    text = CALLS + "".join(
        AROUND.replace("NAME", n).replace("TYPE", t).replace("CALL", c).lstrip("\n") for n, t, c in AROUNDS
    )
    with tempfile.TemporaryDirectory() as src:
        (Path(src) / "src").mkdir()
        (Path(src) / "src/a.rs").write_text("|| 1\n|| 2\nimpl Go for Calm {\nimpl<'a> Go for m::Wild<'a> {\nimpl<T> Slot<T> {\n")
        got = {n for _, n, *_ in program(text, src=Path(src)).run()}
    expected = {n for n, *_ in AROUNDS if n.startswith("loud")} | {"apply"}
    if got != expected:
        sys.exit(f"self-test of calls FAILED: got {sorted(got)}, expected {sorted(expected)}")
    text = CALLS
    for name, type_, view, take, root, call, _ in HELDS:
        take += NEXT.format(2) if "(copy _2)" in take else ";\n        " + GOTO.format(2)
        root = root + NEXT.format(3) if root else GOTO.format(3)
        one = HELD if name == "find_pairs" else HELD[: HELD.index("fn address")]
        one = one.replace("consume", "address" if name == "find_address" else "consume")
        for a, b in (("NAME", name), ("TYPE", type_), ("VIEW", view), ("TAKE", take), ("ROOT", root), ("CALL", call)):
            one = one.replace(a, b)
        text += one.lstrip("\n")
    with tempfile.TemporaryDirectory() as src:
        (Path(src) / "src").mkdir()
        (Path(src) / "src/a.rs").write_text("|| 1\n|| 2\nstruct Entry {\n    pub name: String,\n    value: f64, // a value\n}\nstruct Plain(u32);\n")
        got = {(n, k) for k, n, *_ in program(text, src=Path(src)).run() if n.startswith(("find", "calm"))}
    expected = {(h[0], h[-1]) for h in HELDS if h[-1]}
    if got != expected:
        sys.exit(f"self-test of lists FAILED: too many {sorted(got - expected)}, missing {sorted(expected - got)}")
    row = lambda f, t="*mut a::ArrayHeader", c="js_f": ("after", f, "_1", t, c)
    ours = [row("a"), row("a"), row("b::{closure#3}"), row("n::moved"), row("fresh"), row("n::worse", c="g")]
    main = [row("a", "*mut ArrayHeader"), row("b::{closure#1}"), row("o::moved"), row("o::worse")]
    got = [(state, r[1]) for state, _, r in compare(ours, [r[1] for r in ours], main, [r[1] for r in main])]
    if got != [("same", "a"), ("new", "fresh"), ("renamed", "n::worse")]:
        sys.exit(f"self-test of the comparison FAILED: {got}")
    print("self-test ok")


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("mir", nargs="*", type=Path)
    ap.add_argument("--alloc", action="store_true", help="count the emergency collection inside an allocation")
    ap.add_argument("--sabotage", choices=["nohandles"])
    ap.add_argument("--tsv", type=Path)
    ap.add_argument("--src", type=Path, default=Path("."), help="the source tree the MIR was made in")
    ap.add_argument("--against", type=Path, help="MIR of another tree: report only rows it does not have")
    ap.add_argument("--against-src", type=Path, default=Path("."))
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--max", type=int, help="fail above this many rows")
    ap.add_argument("--self-test", action="store_true")
    a = ap.parse_args()
    if a.self_test:
        self_test()
        return
    if not a.mir:
        ap.error("no MIR file")

    def read(paths, src, sabotage=False):
        fns, taken = [], []
        for path in paths:
            with path.open(errors="replace") as f:
                fns += parse(f, taken)
        if not fns:
            sys.exit("no function in the input")
        return Program(fns, a.alloc, sabotage, taken, src)

    program = read(a.mir, a.src, a.sabotage is not None)
    rows = sorted(program.run())
    head = "kind\tfunction\tlocal\ttype\tcall\n"
    if a.against:
        other = read([a.against], a.against_src)
        others = other.run()
        titles = lambda p: [p.title(i) for i in range(len(p.fns))]
        found = compare(rows, titles(program), others, titles(other))
        print(f"against: functions={len(other.fns)} collecting={len(other.collecting)} rows={len(others)}; ours: rows={len(rows)}")
        print("difference: " + " ".join(f"{k}={n}" for k, n in sorted(Counter(f[0] for f in found).items())))
        rows = [r for *_, r in found]
        head = "state\twas\t" + head
        text = "".join("\t".join((state, was, *r)) + "\n" for state, was, r in found)
    else:
        text = "".join("\t".join(r) + "\n" for r in rows)
    if a.tsv:
        a.tsv.write_text(head + text)
    if a.list:
        print(text, end="")
    kinds = Counter(r[0] for r in rows)
    print(
        f"functions={len(program.fns)} collecting={len(program.collecting)} rows={len(rows)} "
        f"in={len({r[1] for r in rows})} " + " ".join(f"{k}={kinds[k]}" for k in ("after", "passed", "container", "inside", "struct", "address"))
    )
    print("calls: " + " ".join(f"{k}={n}" for k, n in sorted(program.stats.items())))
    if a.max is not None and len(rows) > a.max:
        sys.exit(f"{len(rows)} unrooted references, at most {a.max} allowed")


if __name__ == "__main__":
    main()
