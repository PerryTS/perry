#!/usr/bin/env python3
"""Read the output of a `pheap-audit` run (crates/perry-runtime/src/pheap/audit.rs).

  pheap_audit_report.py <binary> <audit output>...   one TSV row per printed hit
  pheap_audit_report.py --merge <tsv>...             rows grouped by who holds the word
  pheap_audit_report.py --held <binary> <output>...  one row per place of PHEAP_AUDIT=held
  pheap_audit_report.py --merge-held <tsv>...        its places grouped by who made the list

The binary must keep its symbols (PERRY_KEEP_SYMBOLS=1).

RULE for the collector's own blocks: the owner of a block is the first function
in its allocation chain outside the allocator and the standard containers. A
block whose owner lies in `perry_runtime::gc` or `perry_runtime::pheap` belongs
to the collector and is dropped, except the root holders
(`gc::roots::runtime_handles`): a hit in one of those is a holder nobody reads.
"""
import collections
import glob
import re
import shutil
import struct
import subprocess
import sys

LIBRARY = re.compile(
    r"^<*(&?(mut )?)(alloc|core|std|hashbrown|indexmap|smallvec|__rust|__rustc|\[|\(|dyn |"
    r"perry_runtime::pheap::audit|rustc_hash|once_cell|mimalloc)"
)
PLAIN = re.compile(r"^(__rust_|__rdl_|__rg_|_?_?malloc|calloc|realloc|backtrace|\?\?)")
COLLECTOR = re.compile(r"^<?perry_runtime::(gc|pheap)::")
ENTRY = re.compile(r"^entering$|accessor_receiver_disarmed|body_call::|closure::dispatch::|js_closure_call|js_native_call_value")
HOLDER = re.compile(r"runtime_handles|RootedSlice|HeldValues|PinnedValue|RuntimeHandle")


def symbolizer():
    for name in ["llvm-symbolizer", "/usr/lib/llvm-23/bin/llvm-symbolizer"]:
        if shutil.which(name):
            return name
    sys.exit("no llvm-symbolizer")


def link_base(binary):
    """What the runtime took off an address of a binary linked at a fixed place."""
    with open(binary, "rb") as f:
        head = f.read(64)
        if head[16] != 2:
            return 0
        table, size, count = struct.unpack_from("<Q", head, 32)[0], *struct.unpack_from("<HH", head, 54)
        f.seek(table)
        loads = [struct.unpack_from("<IIQQ", f.read(size)) for _ in range(count)]
    return min(at for kind, _, _, at in loads if kind == 1) & ~0xFFF


def place_of(path):
    """`file:line`; `<library>` for the standard library, a dependency and the audit itself."""
    if re.search(r"/rustc/|/rustlib/|/\.cargo/|^/?library/|pheap/audit", path):
        return "<library>"
    return re.sub(r":\d+$", "", re.sub(r"^.*/(crates|src)/", "", path))


def symbols(binary, addresses):
    """address -> [functions, innermost inlined one first]"""
    addresses = sorted(addresses)
    if not addresses:
        return {}
    # A return address lies after its call.
    base = link_base(binary)
    text = "".join(f"0x{max(base + a - 1, 0):x}\n" for a in addresses)
    out = subprocess.run(
        [symbolizer(), f"--obj={binary}", "--demangle", "--functions=linkage", "--output-style=LLVM"],
        input=text, capture_output=True, text=True, errors="replace").stdout
    table = {}
    for address, block in zip(addresses, out.split("\n\n")):
        lines = [line for line in block.split("\n") if line]
        table[address] = [
            (re.sub(r"::h[0-9a-f]{16}$", "", f), place_of(p))
            for f, p in zip(lines[::2], lines[1::2])]
    return table


def chain(field, table):
    return [frame for a in field.split(",") if a for frame in table.get(int(a, 16), [])]


def outside_library(frames):
    return [f for f in frames if f[1] != "<library>" and not LIBRARY.match(f[0]) and not PLAIN.match(f[0])]


def short(frame):
    name, place = frame
    name = re.sub(r"perry_(runtime|stdlib)::", lambda m: m[1][0] + "::", name)
    return f"{name[:110]}@{place.split('/')[-1]}" if place and not place.startswith("??") else name[:110]


def rows(binary, files):
    hits, addresses = [], set()
    for path in files:
        for line in open(path, errors="replace"):
            if not line.startswith("[audit] hit "):
                continue
            hit = dict(part.split("=", 1) for part in line.split() if "=" in part)
            hits.append(hit)
            for name in ("site", "gc"):
                addresses.update(int(a, 16) for a in hit.get(name, "").split(",") if a)
            if hit["kind"] == "data":
                hit["static"] = int(hit["off"])
    table = symbols(binary, {a for a in addresses if a < 1 << 40})
    statics = data_symbols(binary) if any("static" in h for h in hits) else []
    for hit in hits:
        site = outside_library(chain(hit.get("site", ""), table))
        gc = [f for f in outside_library(chain(hit.get("gc", ""), table)) if not COLLECTOR.match(f[0])]
        if hit["kind"] == "data":
            site = [(name_static(statics, hit["static"]), "")]
        elif hit["kind"] == "tls":
            site = [(f"tls+{hit['off']}", "")]
        elif not site:
            site = [("?", "")]
        if hit["kind"] == "heap" and COLLECTOR.match(site[0][0]) and not HOLDER.search(site[0][0]):
            continue
        yield "\t".join([
            hit["at"], hit["kind"], hit["verdict"].rstrip("+"), hit["by"].rstrip("+") or "-", hit["type"], hit["form"],
            f"{hit['off']}/{hit['size']}", " < ".join(short(f) for f in site[:4]), " < ".join(short(f) for f in gc[:9])])


def held_rows(binary, files):
    """class, verdict, words, held, on stack, copied, pruned, type, form, owner chain, frame, call chain, loose, read.
    class: table (a static or thread-local leads to it), cell, list (only a frame does), orphan."""
    places, addresses = [], set()
    for path in files:
        for line in open(path, errors="replace"):
            if line.startswith("[audit] place "):
                place = dict(part.split("=", 1) for part in line.split() if "=" in part)
                places.append(place)
                for name in ("site", "gc", "frame"):
                    addresses.update(int(a, 16) for a in place.get(name, "").split(",") if a)
    table = symbols(binary, {a for a in addresses if a < 1 << 40})
    for place in places:
        site = outside_library(chain(place.get("site", ""), table)) or [("?", "")]
        if COLLECTOR.match(site[0][0]) and not HOLDER.search(site[0][0]):
            continue
        roots = place["from"]
        kind = next((k for r, k in (("static", "table"), ("cell", "cell"), ("stack", "list")) if r in roots), "orphan")
        call = [f for f in outside_library(chain(place.get("gc", ""), table)) if not ENTRY.search(f[0])]
        frame = chain(place.get("frame", ""), table)
        yield "\t".join([
            kind, place["verdict"].rstrip("+") or "-", place["words"], place["held"], place["onstack"], place["copied"],
            place["pruned"], place["type"], place["form"], " < ".join(short(f) for f in site[:4]),
            short(frame[-1]) if frame else "-", " < ".join(short(f) for f in call[:9]), place.get("loose", "0"), place.get("read", "-")])


def merge_held(files):
    groups = collections.defaultdict(lambda: [set(), collections.Counter(), 0, collections.Counter(), collections.Counter()])
    for path in files:
        for line in open(path, errors="replace"):
            cells = line.rstrip("\n").split("\t")
            if len(cells) < 12:
                continue
            group = groups[(cells[0], " < ".join(cells[9].split(" < ")[:2]))]
            group[0].add(path.rsplit("/", 1)[-1])
            group[1][cells[1]] += 1
            # Every word of the block is held, copied by a scanner or known to a prune.
            group[2] += all(max(int(cells[i]) for i in (3, 5, 6)) < int(n) for n in [cells[2]])
            group[1]["naked"] += int(cells[2]) > max(int(cells[i]) for i in (3, 4, 5, 6))
            group[1]["loose"] += cells[12:13] > ["0"]
            group[3][cells[7]] += 1
            group[4][cells[11].split(" < ")[0] + " | in " + cells[10]] += 1
    for (kind, owner), (programs, verdicts, bare, types, calls) in sorted(groups.items(), key=lambda g: (g[0][0], -g[1][2])):
        print("\t".join([
            kind, str(len(programs)), f"{bare}/{sum(types.values())}", " ".join(f"{v}:{c}" for v, c in verdicts.most_common(5) if c),
            " ".join(f"{t}:{c}" for t, c in types.most_common(3)), owner, sorted(programs)[0],
            " ;; ".join(c for c, _ in calls.most_common(3))]))


def data_symbols(binary):
    out = subprocess.run(["nm", "-nC", binary], capture_output=True, text=True, errors="replace").stdout
    found, base = [], link_base(binary)
    for line in out.split("\n"):
        parts = line.split(" ", 2)
        if len(parts) == 3 and parts[1] in "bBdD" and parts[0]:
            found.append((int(parts[0], 16) - base, parts[2]))
    return found


def name_static(statics, offset):
    import bisect
    at = bisect.bisect_right(statics, (offset, "\uffff")) - 1
    return f"{statics[at][1]}+{offset - statics[at][0]}" if at >= 0 else f"data+{offset}"


def merge(files):
    groups = collections.defaultdict(lambda: [0, set(), collections.Counter(), collections.Counter(), collections.Counter()])
    for path in files:
        for line in open(path, errors="replace"):
            cells = line.rstrip("\n").split("\t")
            if len(cells) < 9:
                continue
            owner = " < ".join(cells[7].split(" < ")[:2])
            group = groups[owner]
            group[0] += 1
            group[1].add(path.rsplit("/", 1)[-1])
            group[2][cells[2]] += 1
            group[3][cells[4]] += 1
            group[4][cells[8]] += 1
    for owner, (n, programs, verdicts, types, contexts) in sorted(groups.items(), key=lambda g: -len(g[1][1])):
        print("\t".join([
            str(len(programs)), str(n), " ".join(f"{v}:{c}" for v, c in verdicts.most_common()),
            " ".join(f"{t}:{c}" for t, c in types.most_common(4)), owner, sorted(programs)[0],
            contexts.most_common(1)[0][0]]))


if __name__ == "__main__":
    if sys.argv[1] == "--merge":
        merge([f for pattern in sys.argv[2:] for f in glob.glob(pattern)])
    elif sys.argv[1] == "--merge-held":
        merge_held([f for pattern in sys.argv[2:] for f in glob.glob(pattern)])
    elif sys.argv[1] == "--held":
        for row in held_rows(sys.argv[2], sys.argv[3:]):
            print(row)
    else:
        for row in rows(sys.argv[1], sys.argv[2:]):
            print(row)
