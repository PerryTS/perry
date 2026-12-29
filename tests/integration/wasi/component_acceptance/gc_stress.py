"""A GC stress run: its switches, and what the run shows of the collections it made."""

from pathlib import Path
import re

# The one list, in scripts/gc/stress.env.
ENV = dict(line.split("=", 1) for line in
           (Path(__file__).resolve().parents[4] / "scripts/gc/stress.env").read_text().split())


def collections(text: str) -> dict:
    """Collections and quarantined pages, from the `[poison]` line of each thread that ended.

    A stress run makes every 16th collection a full one, so a run that worked has both kinds. A
    freed page is never handed out again: it is quarantined.
    """
    lines = re.findall(r"^\[poison\] freed_cells=.*$", text, re.M)

    def total(*names):
        return sum(int(count) for line in lines for name in names
                   for count in re.findall(rf" {name}=(\d+)", line))

    found = {"youngs": total("youngs"), "fulls": total("fulls"),
             "quarantinedPages": total("quarantined_small_pages", "quarantined_run_pages")}
    return found | {"passed": all(found.values())}


def guest_quarantined(text: str) -> bool:
    """Did a WebAssembly guest collect and quarantine a page?

    A component a host calls into never ends, so it prints no counts. It does print one line at its
    first quarantined page. Its addresses are below 4 GiB; those of a native heap are not.
    """
    return any(int(page, 16) < 1 << 32 for page in
               re.findall(r"^\[poison\] on: first quarantined page 0x([0-9a-f]+)$", text, re.M))
