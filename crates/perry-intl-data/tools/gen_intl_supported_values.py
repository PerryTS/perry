#!/usr/bin/env python3
"""Generate crates/perry-intl-data/cldr/supported_values.txt from an Electron oracle log.

Intl.supportedValuesOf lists what the engine's ICU build provides, which no CLDR file states
(Chromium trims ICU's data). The lists come from tools/semantics-libs/repro-intl-full.js run in
Electron 44 (`supportedValuesOf|<key>=<JSON list>` lines), one `<key>\t<space-separated values>`
line per key.

Usage: python3 tools/gen_intl_supported_values.py <electron-lines.txt> [<out-file>]
"""
import json
import os
import sys

out = sys.argv[2] if len(sys.argv) > 2 else os.path.join(
    os.path.dirname(__file__), "..", "cldr",
    "supported_values.txt")
rows = []
with open(sys.argv[1], encoding="utf-8") as f:
    for line in f:
        if line.startswith("supportedValuesOf|"):
            key, _, value = line[len("supportedValuesOf|"):].rstrip("\n").partition("=")
            values = json.loads(value)
            assert values == sorted(values) and all(" " not in v for v in values), key
            rows.append(f"{key}\t{' '.join(values)}")
assert len(rows) == 6, rows
with open(out, "w", encoding="utf-8", newline="\n") as f:
    f.write("\n".join(rows) + "\n")
print(out, [len(r.split(" ")) for r in rows])
