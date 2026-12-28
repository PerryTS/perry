#!/usr/bin/env python3
"""Attribute each prototype gate to the first store that opens it."""

from facts_fixture import fixture

# In a closed program an unknown receiver alone cannot write an intrinsic.
SRC = """function computed(k: string) { const t: any = Object.prototype; t[k] = 1; }
function named() { const t: any = Object.prototype; t.w = 2; }
named();
computed(String(Math.random()));
named();
console.log(({} as any).w);
"""

with fixture(SRC) as run:
    _, on = run("on")
    ops = [x for x in on if x["record"] == "birth-opener"]
    assert len({x["seq"] for x in ops}) == len(ops), "two openers share a sequence number"
    assert len({(x["holder"], x["key"]) for x in ops}) == len(ops), "a gate has two openers"
    by_key = {x["key"]: x for x in ops if x["holderName"] == "Object.prototype"}
    nodes = {x["id"] for x in on if x["record"] == "node"}
    for key, function in (("w", "named"), (None, "computed")):
        assert key in by_key, f"missing opener for {key!r}: {ops}"
        opener = by_key[key]
        assert opener["siteFunction"].endswith(":" + function), opener
        assert opener["recv"] in nodes and opener["recvRoot"] is not None and opener["recvWhy"], opener
    assert by_key["w"]["seq"] < by_key[None]["seq"]
    _, off = run("off", census=False)
    assert not any(x["record"].startswith("birth-") for x in off)
    print("PASS named and computed gate openers, receiver chains and census off")
