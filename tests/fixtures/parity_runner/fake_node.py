#!/usr/bin/env python3
"""Stand-in for `node`: replays `// node-out:` / `// node-exit:` / `// node-signal` lines."""
import os
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tooling"))
from fake_program import CRASH

if sys.argv[1:] == ["--version"]:
    print("v1.0.0")
    sys.exit(0)
# The web host runs a page; the stand-in page is the replay script fake_perry wrote.
if sys.argv[1].endswith("parity_web_host.cjs"):
    sys.exit(subprocess.run([sys.executable, *sys.argv[2:]]).returncode)
source = next(a for a in sys.argv[1:] if re.search(r"\.(m|c)?ts$|\.cjs$", a))
text = open(source, encoding="utf-8").read()
for line in re.findall(r"^// node-out: ?(.*)$", text, re.M):
    print(line)
sys.stdout.flush()
if "// node-signal" in text:
    exec(CRASH)
exit_code = re.search(r"^// node-exit: (\d+)$", text, re.M)
sys.exit(int(exit_code.group(1)) if exit_code else 0)
