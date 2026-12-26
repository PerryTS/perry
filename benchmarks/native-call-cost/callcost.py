#!/usr/bin/env python3
"""Compares the machine code of two builds of libbench and sums up timing runs.

callcost.py compare <objdump> <header> <label A> <library A> <label B> <library B>
callcost.py report <times file> <compare files...>
"""
import json
import re
import statistics
import subprocess
import sys

# Fill between functions and before loops: never the work of a call.
PADDING = re.compile(r"^(nop\w*|int3|xchg %ax,%ax|(cs|data16|ds) .*nop\w*.*|udf|\.byte|\.word|\.long)\b")
RELOCATION = re.compile(r"\b(R_[A-Z0-9_]+|ARM64_RELOC_[A-Z0-9_]+)\s+(\S+)")
TARGET = re.compile(r"\b(?:0x)?([0-9a-f]+) <_?([\w.$@]+)(\+0x[0-9a-f]+)?>")


def exported(header):
    """The function names of the header, in its order."""
    names = []
    for line in open(header):
        found = re.match(r"^[A-Za-z_][\w \*]*?\b(\w+)\(.*\);\s*$", line)
        if found and not line.startswith("PERRY_LAYOUT"):
            names.append(found.group(1))
    return names


def clean(text):
    """One instruction without what depends on where the linker put things."""
    text = re.sub(r"\s+(# |// |; ).*$", "", text)
    text = re.sub(r"\s+", " ", text.strip())
    # Data of the library: read at a distance that the linker chose.
    return re.sub(r"-?(0x)?[0-9a-f]+\(%rip\)", "DATA(%rip)", text)


def functions(objdump, library, names):
    """The cleaned instructions of each named function, without padding.

    A jump inside the function names the instruction it goes to by its number,
    so two functions with the same instructions are equal even when one has
    more padding or a longer form of a jump.
    """
    out = subprocess.run(
        [objdump, "-d", "-r", "--no-show-raw-insn", library],
        check=True, capture_output=True, text=True,
    ).stdout
    raw, current = {}, None
    for line in out.splitlines():
        head = re.match(r"^[0-9a-f]+ <_?([\w.$]+)>:$", line)
        if head:
            current = head.group(1)
            if current == "ltmp0":
                # A Mach-O object names its first function only like this.
                current = names[0]
            if current not in names:
                current = None
            else:
                raw[current] = []
            continue
        if current is None or not line.strip():
            continue
        relocation = RELOCATION.search(line)
        if relocation:
            # An object file: the linker fills this in later. Name what it will be.
            symbol = re.sub(r"[-+](0x)?[0-9a-f]+$", "", relocation.group(2)).lstrip("_")
            if raw[current]:
                raw[current][-1][2] = "DATA" if symbol.startswith((".", "l")) else symbol
            continue
        body = re.match(r"^\s*([0-9a-f]+):\s*(.*)$", line)
        if body and body.group(2).strip():
            raw[current].append([int(body.group(1), 16), clean(body.group(2)), None])
    found = {}
    for name, lines in raw.items():
        kept = [line for line in lines if not PADDING.match(line[1])]
        # The number of the first real instruction at or after an address.
        def number(address):
            for index, line in enumerate(kept):
                if line[0] >= address:
                    return index
            return len(kept)
        first = lines[0][0] if lines else 0
        last = lines[-1][0] if lines else 0
        body, page = [], None
        for address, text, symbol in kept:
            target = TARGET.search(text)
            if symbol:
                # What the linker will put here says more than the bytes before it.
                text = re.sub(r" ?<[^>]+>| (0x)?[0-9a-f]+$", "", TARGET.sub("", text).rstrip())
                text = re.sub(r"#0x[0-9a-f]+$", "", text).rstrip(", ")
                text = f"{text} {{{symbol}}}"
            elif target:
                to = int(target.group(1), 16)
                if target.group(2) == name and first <= to <= last:
                    where = f"<instruction {number(to)}>"
                elif "@" in target.group(2):
                    where = f"<{target.group(2)}>"
                elif target.group(3):
                    # A linked Mach-O library has no names for what is outside it.
                    where = "<outside>"
                else:
                    where = f"<{target.group(2)}>"
                text = text[: target.start()] + where + text[target.end():]
            # arm64 reads data of the library by page and place in the page.
            if page and re.search(rf"\b{page}, #0x[0-9a-f]+", text):
                text = re.sub(rf"\b{page}, #0x[0-9a-f]+", f"{page}, #PLACE", text)
            adrp = re.match(r"^adrp (x\d+)", text)
            if adrp:
                page = adrp.group(1)
                if not symbol:
                    text = f"adrp {page}, DATA"
            body.append(text)
        found[name] = body
    return found


def compare(objdump, header, label_a, library_a, label_b, library_b):
    names = exported(header)
    a = functions(objdump, library_a, names)
    b = functions(objdump, library_b, names)
    result = {"a": label_a, "b": label_b, "functions": {}}
    print(f"## {label_a} against {label_b}\n")
    print(f"{'function':<14} {label_a:>12} {label_b:>12}  instructions")
    different = []
    for name in names:
        if name not in a or name not in b:
            print(f"{name:<14} missing in {label_a if name not in a else label_b}")
            result["functions"][name] = {"same": False, "missing": True}
            continue
        same = a[name] == b[name]
        result["functions"][name] = {"same": same, "a": len(a[name]), "b": len(b[name])}
        print(f"{name:<14} {len(a[name]):>12} {len(b[name]):>12}  {'identical' if same else 'DIFFER'}")
        if not same:
            different.append(name)
    for name in different:
        print(f"\n### {name}: {label_a}\n")
        print("\n".join("    " + line for line in a[name]))
        print(f"\n### {name}: {label_b}\n")
        print("\n".join("    " + line for line in b[name]))
    count = len(names) - len(different)
    print(f"\n{count} of {len(names)} functions identical\n")
    print("JSON " + json.dumps(result))


def report(times, compares):
    """times: lines `<repetition> <kind> <build> <name> <calls> <ns> <checksum>`."""
    runs, sums, order, builds = {}, {}, [], []
    for line in open(times):
        part = line.split()
        if len(part) != 7:
            continue
        _, kind, build, name, calls, spent, checksum = part
        runs.setdefault((kind, build, name), []).append(int(spent) / int(calls))
        sums.setdefault((kind, name), {}).setdefault(checksum, set()).add(build)
        if name not in order:
            order.append(name)
        if build not in builds:
            builds.append(build)
    same = {}
    for path in compares:
        for line in open(path):
            if line.startswith("JSON "):
                data = json.loads(line[5:])
                same[(data["a"], data["b"])] = data["functions"]
    wrong = [key for key, value in sums.items() if len(value) != 1]
    for kind, name in wrong:
        print(f"CHECKSUMS DIFFER: {kind} {name}: {sums[(kind, name)]}")
    others = [build for build in builds if build != "perry"]
    for kind in ("shared", "static"):
        for other in others:
            if (kind, other, order[0]) not in runs:
                continue
            verdicts = same.get((f"perry-{kind}", f"{other}-{kind}"), {})
            print(f"\n## {kind} library: Perry against {other}\n")
            print("| call | Perry median | Perry min | C median | C min | ratio of medians "
                  "| ratio of mins | ratio per repetition, min to max | same instructions (how many) |")
            print("|---|---|---|---|---|---|---|---|---|")
            for name in order:
                p, c = runs[(kind, "perry", name)], runs[(kind, other, name)]
                pairs = [x / y for x, y in zip(p, c)]
                parts = [verdicts.get(part) for part in name.split("+")]
                parts = parts if all(parts) else [verdicts.get(re.sub(r"\d+$", "", name))]
                if not all(parts):
                    verdict = "?"
                elif all(x["same"] for x in parts):
                    verdict = f"yes ({sum(x['a'] for x in parts)})"
                else:
                    verdict = f"no ({sum(x['a'] for x in parts)} / {sum(x['b'] for x in parts)})"
                print(f"| {name} | {statistics.median(p):.3f} | {min(p):.3f} "
                      f"| {statistics.median(c):.3f} | {min(c):.3f} "
                      f"| {statistics.median(p) / statistics.median(c):.3f} "
                      f"| {min(p) / min(c):.3f} | {min(pairs):.3f} to {max(pairs):.3f} | {verdict} |")
            print(f"\nns per call; {len(runs[(kind, 'perry', order[0])])} repetitions")
    return 1 if wrong else 0


if __name__ == "__main__":
    if sys.argv[1] == "compare":
        compare(*sys.argv[2:8])
    else:
        sys.exit(report(sys.argv[2], sys.argv[3:]))
