"""Index CLDR 48 text tables and pack ICU 78.2 break dictionaries.

Usage: python3 tools/index_tables.py [<icu/source/data/brkitr/dictionaries>]
Without the dictionaries directory only the CLDR tables are indexed.
All offsets are byte offsets, little endian, including the end sentinel.
"""
from pathlib import Path
import struct
import sys

ROOT = Path(__file__).resolve().parents[1]


def write_offsets(path, lengths):
    offsets = bytearray()
    position = 0
    for length in lengths:
        offsets.extend(struct.pack("<I", position))
        position += length
    offsets.extend(struct.pack("<I", position))
    path.write_bytes(offsets)


for name in ("numbers", "percent", "units", "date_fields", "display_names", "intervals"):
    path = ROOT / "cldr" / name
    with path.with_suffix(".txt").open("rb") as source:
        write_offsets(path.with_suffix(".idx"), map(len, source))

if len(sys.argv) < 2:
    sys.exit(0)

dest = ROOT / "dictionaries"
dest.mkdir(exist_ok=True)
for name in ("cj", "thai", "lao", "khmer", "burmese"):
    words = {}
    notices = []
    source = Path(sys.argv[1]) / (name + "dict.txt")
    for line in source.read_text(encoding="utf-8-sig").split("\n"):
        text, comment, notice = line.partition("#")
        if comment:
            notices.append(notice.strip())
        fields = text.split()
        if fields:
            word, *cost = fields
            assert word not in words
            value = cost[0] if cost else "0"
            radix = 16 if value.lower().startswith("0x") else 8 if value.startswith("0") else 10
            words[word] = int(value, radix)
    (dest / (name + ".notice")).write_text("\n".join(notices) + "\n", encoding="utf-8")
    keys = sorted(words)
    with (dest / (name + ".txt")).open("wb") as stream:
        for word in keys:
            stream.write(word.encode() + b"\n")
    write_offsets(dest / (name + ".idx"), (len(w.encode()) + 1 for w in keys))
    if name == "cj":
        (dest / "cj.cost").write_bytes(b"".join(struct.pack("<I", words[w]) for w in keys))
    else:
        assert all(cost == 0 for cost in words.values())
