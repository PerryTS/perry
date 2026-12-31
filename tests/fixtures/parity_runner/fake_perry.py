#!/usr/bin/env python3
"""Stand-in for `perry`: `-o out` becomes a script replaying `// perry-*` lines.

An entry with `case "0": import("a.ts")` lines replays the file that PARITY_CASE names; there a
`// perry-joined-out:` line replaces the `// perry-out:` lines.
"""
import os
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tooling"))
from fake_program import CRASH, write_program

args = sys.argv[1:]
out = args[args.index("-o") + 1]
source = next(a for a in args if re.search(r"\.(m|c)?ts$|\.cjs$", a))
# `--target web-legacy` follows the source and names an HTML page; native output never does.
if ("--target" in args) != out.endswith(".html") or (
        "--target" in args and args[args.index(source) + 1:args.index("-o")] != ["--target", "web-legacy"]):
    print("error: --target web-legacy must follow the source and write an .html page")
    sys.exit(1)
text = open(source, encoding="utf-8").read()
joined = {i: (Path(source).parent / path).read_text(encoding="utf-8")
          for i, path in re.findall(r'case "(\d+)":\s*import\("(.*?)"\)', text)}
every = "\n".join([text, *joined.values()])
if "// perry-compile-signal" in every or joined and "// perry-joined-compile-signal" in every:
    exec(CRASH)
if "// perry-compile-fail" in every:
    print("error: cannot compile")
    sys.exit(1)


def replay(text):
    lines = (joined and re.findall(r"^// perry-joined-out: ?(.*)$", text, re.M)
             or re.findall(r"^// perry-out: ?(.*)$", text, re.M))
    exit_code = re.search(r"^// perry-exit: (\d+)$", text, re.M)
    sleep = re.search(r"^// perry-sleep: (\d+)$", text, re.M)
    body = [
        "import os, sys, time",
        "sys.stdout.reconfigure(encoding='utf-8')",  # The code page of Windows is another one.
        "print(%r, end='')" % "".join(line + "\n" for line in lines),
        "print(os.environ.get('PARITY_PROBE', ''), end='')",
        "sys.stdout.flush()",
    ]
    if sleep:
        body.append("time.sleep(%s)" % sleep.group(1))
    if "// perry-signal" in text:
        body.append(CRASH)
    body.append("sys.exit(%s)" % (exit_code.group(1) if exit_code else 0))
    return "\n".join(body) + "\n"


body = replay(text)
if joined:
    body = f"import os\nexec({ {i: replay(case) for i, case in joined.items()} !r}[os.environ['PARITY_CASE']])\n"
if out.endswith((".html", ".js")):  # A page, which the stand-in node runs.
    Path(out).write_text(body, encoding="utf-8")
else:
    write_program(Path(out), body)
