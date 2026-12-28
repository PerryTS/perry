#!/usr/bin/env python3
"""Follow the escape of V's prototype back to the unknown callee."""

import sys
from pathlib import Path

from facts_fixture import fixture

sys.path.insert(0, str(Path(__file__).resolve().parents[4] / "scripts/debug/top_births"))
import chain

SRC = """declare function sink(v: any): any;
class V { x = 0; }
const a = new V();
const foreign = sink(1);
foreign([a]);
"""

with fixture(SRC) as run:
    dump, on = run("on")
    arr = [x for x in on if x['record'] == 'birth-arrival']
    assert arr, 'compiler emitted no birth-arrival records'
    esc = [x for x in on if x['record'] == 'escape-first']
    assert esc and all(isinstance(x.get('seq'), int) for x in esc), f'escape-first without seq: {esc[:3]}'
    seqs = [x['seq'] for x in arr + esc] + [x['seq'] for x in on if x['record'] == 'birth-opener']
    assert len(seqs) == len(set(seqs)), 'two census events share a seq'
    by = {x['node']: x['seq'] for x in arr}
    late = [x for x in arr if x['source'] is not None and x['source'] in by and by[x['source']] > x['seq']]
    assert not late, f'a copy source reached ⊤ after its target: {late[:3]}'
    d = chain.load(str(dump))
    lines = []
    ev = chain.start_event(d, 'input.ts:V')
    assert ev[0] == 'tok' and d['tok'][ev[1]]['kind'] == 'prototype', f'V prototype is not escaped: {ev}'
    last = chain.chain(d, ev, lines.append)
    walked = [int(l.split()[0]) for l in lines if l.split()[0].isdigit()]
    assert walked == sorted(walked, reverse=True) and len(set(walked)) == len(walked), f'chain not strictly earlier: {lines}'
    assert len(walked) >= 3, lines
    assert last[0] == "node" and any(
        x["why"] == "runtime extern value sink" for x in d["inj"].get(last[1], [])
    ), lines
    _, off = run("off", census=False)
    assert not any(x['record'].startswith('birth-') for x in off), 'census-off dump has birth records'
    assert all(x.get('seq') is None for x in off if x['record'] == 'escape-first'), 'census-off escape-first has a seq'
    print("PASS arrival and escape order, prototype chain and census off")
