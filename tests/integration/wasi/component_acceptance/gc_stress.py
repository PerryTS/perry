"""The switches of a GC stress run, from the one list in scripts/gc/stress.env."""

from pathlib import Path

ENV = dict(line.split("=", 1) for line in
           (Path(__file__).resolve().parents[4] / "scripts/gc/stress.env").read_text().split())
