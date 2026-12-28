"""Compile a whole-program facts fixture without linking it."""

import argparse
import json
import os
import subprocess
import tempfile
from contextlib import contextmanager
from pathlib import Path


@contextmanager
def fixture(source):
    parser = argparse.ArgumentParser()
    parser.add_argument("--perry", required=True)
    parser.add_argument("--runtime", required=True)
    parser.add_argument("--workspace", required=True)
    args = parser.parse_args()
    env = dict(os.environ, PERRY_RUNTIME_DIR=args.runtime, PERRY_WORKSPACE_ROOT=args.workspace,
               PERRY_FACTS_ONLY="1", PERRY_ALLOW_PERRY_FEATURES="1")
    for key in ("PERRY_FACTS_EXPLAIN", "PERRY_FACTS_SUPPRESS_BIRTH", "PERRY_FACTS_BIRTH_CENSUS"):
        env.pop(key, None)

    with tempfile.TemporaryDirectory(prefix="birth-") as tmp:
        root = Path(tmp)
        src = root / "input.ts"
        src.write_text(source, encoding="utf-8")

        def run(name, *, census=True, suppress=None):
            dump = root / (name + ".dump")
            settings = dict(env, PERRY_FACTS_DUMP=str(dump))
            if census:
                settings["PERRY_FACTS_BIRTH_CENSUS"] = "1"
            if suppress:
                settings["PERRY_FACTS_SUPPRESS_BIRTH"] = suppress
            subprocess.run(
                [args.perry, "compile", "--no-cache", str(src), "-o", str(root / name)],
                env=settings, check=True, timeout=180, stdout=subprocess.DEVNULL,
            )
            with dump.open(encoding="utf-8") as lines:
                records = [json.loads(line[2:]) for line in lines if line.startswith("D {")]
            return dump, records

        yield run
