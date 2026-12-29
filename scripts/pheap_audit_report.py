#!/usr/bin/env python3
"""Read the output of a `pheap-audit` run (crates/perry-runtime/src/pheap/audit.rs).

  pheap_audit_report.py <binary> <audit output>...   one TSV row per printed hit
  pheap_audit_report.py --merge <tsv>...             rows grouped by who holds the word

The binary must keep its symbols (PERRY_DEBUG_SYMBOLS=1).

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
import subprocess
import sys

LIBRARY = re.compile(
    r"^<*(&?(mut )?)(alloc|core|std|hashbrown|indexmap|smallvec|__rust|__rustc|\[|\(|dyn |"
    r"perry_runtime::pheap::audit|rustc_hash|once_cell|mimalloc)"
)
PLAIN = re.compile(r"^(__rust_|__rdl_|__rg_|_?_?malloc|calloc|realloc|backtrace|\?\?)")
COLLECTOR = re.compile(r"^<?perry_runtime::(gc|pheap)::")
HOLDER = re.compile(r"runtime_handles|RootedSlice|HeldValues|PinnedValue|RuntimeHandle")


def symbolizer():
    for name in ["llvm-symbolizer", "/usr/lib/llvm-23/bin/llvm-symbolizer"]:
        if shutil.which(name):
            return name
    sys.exit("no llvm-symbolizer")


def symbols(binary, addresses):
    """address -> [functions, innermost inlined one first]"""
    addresses = sorted(addresses)
    if not addresses:
        return {}
    # A return address lies after its call.
    text = "".join(f"0x{max(a - 1, 0):x}\n" for a in addresses)
    out = subprocess.run(
        [symbolizer(), f"--obj={binary}", "--demangle", "--functions=linkage", "--output-style=LLVM"],
        input=text, capture_output=True, text=True, errors="replace").stdout
    table = {}
    for address, block in zip(addresses, out.split("\n\n")):
        lines = [line for line in block.split("\n") if line]
        table[address] = [
            (re.sub(r"::h[0-9a-f]{16}$", "", f), re.sub(r":\d+$", "", re.sub(r"^.*/(crates|src)/", "", p)))
            for f, p in zip(lines[::2], lines[1::2])]
    return table


def chain(field, table):
    return [frame for a in field.split(",") if a for frame in table.get(int(a, 16), [])]


def outside_library(frames):
    return [f for f in frames if not LIBRARY.match(f[0]) and not PLAIN.match(f[0])]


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


def data_symbols(binary):
    out = subprocess.run(["nm", "-nC", binary], capture_output=True, text=True, errors="replace").stdout
    found = []
    for line in out.split("\n"):
        parts = line.split(" ", 2)
        if len(parts) == 3 and parts[1] in "bBdD" and parts[0]:
            found.append((int(parts[0], 16), parts[2]))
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
    else:
        for row in rows(sys.argv[1], sys.argv[2:]):
            print(row)
