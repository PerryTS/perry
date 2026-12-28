#!/usr/bin/env python3
"""Suppress a single TOP origin and verify that the census is optional."""

from facts_fixture import fixture

SRC = """declare function sink(v: any): any;
console.log(sink(5));
"""

with fixture(SRC) as run:
    _, on = run("on")
    origins = [x for x in on if x["record"] == "birth-injection" and x["why"] == "runtime extern value sink"]
    assert len(origins) == 1, origins
    origin = origins[0]

    def is_top(records):
        return any(x["record"] == "node" and x["id"] == origin["node"] and x["top"] for x in records)

    assert is_top(on), "the unsuppressed origin must reach TOP"
    selector = f"{origin['injector']}:{origin['line']}:{origin['node']}"
    _, suppressed = run("suppressed", suppress=selector)
    assert sum(x["suppressed"] for x in suppressed if x["record"] == "birth-meta") == 1
    assert not is_top(suppressed)
    _, off = run("off", census=False)
    assert not any(x["record"].startswith("birth-") for x in off)
    print("PASS birth capture, single-origin suppression and census off")
