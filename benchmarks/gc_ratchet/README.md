# GC ratchet

A pinned baseline of the current evacuating minor collector's observable
behaviour, plus a checker that fails when a change regresses against it.

It exists because the GC architecture campaign — replacing shadow-stack precise
roots with a conservative stack scan plus per-object pinning — is a large
deletion whose risks are exactly the things this measures: more retained
garbage, less evacuation, higher memory. The rule for that campaign is that the
gate decides, not argument.

## This is not the public benchmark baseline

Two artifacts in this repository sound alike and are unrelated. They get
confused; this section exists so they stop being confused.

| | public baseline | GC ratchet (this directory) |
|---|---|---|
| Artifact | `benchmarks/results/public-node-bun-v1.json` | `benchmarks/gc_ratchet/baseline/gc-ratchet-v1.json` |
| Produced by | `benchmarks/run_public_baseline.sh` | `benchmarks/gc_ratchet/run_gc_ratchet_baseline.sh` |
| Checked by | `benchmarks/ci_public_baseline_check.py` | `benchmarks/gc_ratchet/gc_ratchet.py check` |
| Compares | Perry vs pinned Node vs pinned Bun | Perry vs its own past self |
| Purpose | published performance evidence | internal regression ratchet |
| Gates | `lint` | `gc-ratchet` |
| Regenerated | on a release cadence, freshness-checked | only when a shift is deliberately accepted |
| Owner | maintainer | whoever lands a collector change |

Never regenerate one from the other. The quiet-host discipline in
`run_gc_ratchet_baseline.sh` is copied from `run_public_baseline.sh` on purpose,
because it is good discipline, not because the artifacts are related.

## What is measured

Thirteen probes in `probes/`, each a deterministic TypeScript workload that
drives a different part of the collector: nursery churn with a zero live set,
survivor aging and promotion, old-to-young stores and the remembered set, dead
objects left under a deep stack high-water mark, closure environments, heap
strings, array element-storage growth, Map/Set side tables, try/catch rooting,
receiver stores across allocation points, collection under stack depth, a
~100 MB live set held across many collections (the shape that catches
survivor-space saturation — every other probe's live set is small), and a
survivor cohort carried across large, infrequent copying minors (the *cadence*
every other probe misses — see below).

Every probe parks its allocations in a heap container before dropping them. This
is load-bearing. An earlier draft allocated into locals that never escaped, LLVM
scalar-replaced the objects away, and the probe ran in 10 ms with zero
collections and 600 retained bytes — a benchmark that measured nothing while
looking healthy. The harness now refuses to pin any probe that triggers no minor
collection.

Each probe writes two streams:

- **stdout** — `probe:` and `checksum:` lines only, diffed byte-for-byte against
  the Node version pinned in `.node-version`. Exit 0 is not correctness: a probe
  that quietly stops allocating still exits 0 and reports a beautifully small
  retained heap.
- **stderr** — `#gcmetric key=value` lines read from `process.memoryUsage()`
  after an explicit full `gc()`.

Five metric families, measured on the pinned quiet host over 3 independent
sessions x 7 repeats (21 runs per probe), plus 5 traced runs per probe:

| Family | Metrics | Observed spread | Gated in shared CI | Gated on pinned host |
|---|---|---|---|---|
| retention | `heap_used_bytes` | **0.000%** | yes | yes |
| capacity | `heap_total_bytes` | 1-2 MiB (nursery-sized) | no | no |
| GC accounting | `minor_cycles`, `step_cycles`, `copied_objects`, `copied_bytes`, `promoted_objects`, `promoted_bytes`, `freed_bytes` | timing-dependent | no | no |
| memory | `rss_bytes`, `peak_rss_bytes` | <=0.41% | no | yes |
| timing | `wall_ms` | <=0.75% (medians) | **no** | yes |

The GC accounting family is parsed from `PERRY_GC_DIAG=1` output in a separate,
untimed pass. Timing and retention use the ordinary runtime; trace executables
select the instrumented archives with `PERRY_GC_INSTRUMENTS=1` while compiling,
and are compiled with `PERRY_GC_DIAG=1` too, without which the binary prints no
`[gc-…]` lines and every GC counter reads zero.
Build both variants before measuring (`scripts/build/instr_runtime.sh` supplies
the instrumented archives). Both archive variants are fingerprinted, and traced
output must match the ordinary executable. An empty post-collection live heap
may report zero used bytes; reserved capacity and RSS must remain positive.
The harness records two traced runs on every invocation. `check` fails if a gated
counter disagrees, even within its tolerance band. Documented probe overrides
apply here too; the measurement keeps both samples and runs every later probe.

Retention and GC accounting usually transfer across machine classes because
they describe allocation and collector work rather than CPU speed. They must
still demonstrate repeatability: block placement can change the collection
point and therefore the live cohort, as the #9790 investigation below shows.

## A probe may declare the collector it is a probe *of* (the large-Eden arm)

Twelve of the fourteen probes run the shipped configuration, so every copying
minor this matrix had ever exercised was small (~16 MB of Eden) and frequent.
Two faults arrived from the other end of that axis and neither was reachable
from here: #7472, and #7481, which is deterministic at
`PERRY_GC_SCAVENGE_NURSERY_MB=64` and absent at 1, 4, 16 and 32 MB. #7481 names
the gap itself — "a live copying-minor correctness signal at exactly the cadence
the ratchet probes never exercise".

A cadence is a property of the *run*, not of the source, so a probe may state
the run it is a probe of, in its own source:

```ts
// gc-ratchet-env: PERRY_GC_SCAVENGE_NURSERY_MB=64
```

`13_large_eden_survivors.ts` carries exactly that one directive.
`14_grow_then_churn.ts` carries two (`PERRY_GC_SCAVENGE_NURSERY_MB=1`,
`PERRY_GC_MAJOR_PACING_FLOOR_MB=1`), which is what sets the ABSOLUTE scale of a
mechanism that is otherwise a ratio — see its header. They live in the probe
source rather than in `tolerances.json` because it is not possible to read the
workload without reading the arm.

Deliberate properties:

- **The declaration reaches every run of that probe** — warmup, the timed
  repeats, both traced runs, and both of `classify`'s scan modes — and is
  asserted to, by a test whose stub probe *reports* whether the variable
  arrived. A `run_env` the harness recorded but never exported would be an arm
  that is documented, gated, and inert: CLAUDE.md's fourth failure mode.
- **It does not reach `compile_probe`.** These are runtime knobs read through
  `OnceLock`; Perry's object cache keys on every codegen env var (#6394), so
  passing them at compile time would move the cache key without moving a byte
  of emitted code.
- **Only `PERRY_*`, never a variable the harness owns.**
  `PERRY_CONSERVATIVE_STACK_SCAN` is `classify`'s axis and `PERRY_GC_DIAG`
  separates the traced pass from the timed one; a probe setting either would be
  contradicting the measurement rather than describing itself. A repeated key is
  refused too — the losing line would look effective.
- **The arm is pinned in the artifact and compared like a metric.** `check`
  fails a probe whose run declares a different configuration from the one the
  baseline recorded, *before* any band arithmetic. This is the check that
  matters: delete the directive and every band is still satisfied, because the
  numbers would have been re-pinned by the same act that lost the arm. `check`
  also lists every armed probe above its table, so a reader of CI output does
  not have to open the probe to know which rows answer a different question.

### Why the probe is shaped the way it is

A large Eden on top of a *small* retained set runs **zero** copying minors, and
the first draft of this probe did exactly that. `gc/policy.rs`'s
`arena_growth_full_escalation_due` escalates a minor to a full mark-sweep once
arena in-use clears 32 MB *and* exceeds twice the post-full baseline; with a
64 MB Eden and a ~1 MB retained set, every collection satisfies both and the
copying minor is never reached. The probe would have been pinned on a collector
it never ran — the #7024 shape, inside the arm added to close it.

The fix is the retained set, which holds the pacing baseline high enough that a
64 MB Eden is not a doubling. Measured on the pinned host at v0.5.1376:

| `KEEP` | copying minors at 64 MB | at the shipped default |
|---|---:|---:|
| 8,192 | **0** | 15 |
| 131,072 | 1 | 14 |
| 262,144 (shipped) | **4** | 12 |

At `KEEP = 262,144` the four minors free 37, 36, 68 and 68 MB (49.7 MB per
minor) and the first copies 532,482 objects — 32 MB — in one cycle. Against the
rest of the suite: **14.6–16.6 MB per minor on eleven of the twelve default-cap
probes**, and 21.8 MB on `12_large_live_set`, whose tenured-proportional cap
term (`gc/tenuring.rs`, `max(influx x scale, tenured/2)`) already raises its
Eden a little. That last row is worth noticing — it is the shipped path by which
a large Eden is reached without any knob, and it tops out around 22 MB on the
biggest workload the suite had at that measurement. These are historical cadence
measurements, not invariants of the current adaptive nursery policy.

### Relocation coverage alongside the normal policy measurement

Promotion can now retain whole nursery blocks in place. Consequently,
`minor_cycles > 0` and `copied_objects + promoted_objects > 0` prove minor
activity but do not prove a reference crossed physical relocation. Probe 13's
normal configuration still measures that shipping policy, with all original
counter bands and baseline rows intact.

`check_large_eden_relocation.py` additionally compiles the unchanged probe and
runs it twice with its declared 64 MB nursery setting plus
`PERRY_GC_PROMOTE_IN_PLACE=0` and `PERRY_GC_DIAG=1`. Each run must exit normally,
match the exact pinned Node oracle, and report positive `minor_cycles`,
`copied_objects`, and
`copied_bytes`. The JSON retains both complete traces and verdicts. The workflow
runs this check even if the ordinary counter comparison fails, and uploads both
artifacts. Its result never accepts a changed normal-policy counter.

The 64 MB setting is a base for the adaptive ladder, not a promise of a fixed
collection cadence. At #11645's child, the separate arm measured eight minors,
335,661 copied objects / 19,017,288 copied bytes and 109,455,704 freed bytes;
the original parent had three minors. This restores evacuation of the original
survivor graph, fresh note edges and strings at the large nursery setting; it
does not reproduce the parent's exact timing. Its timing and memory costs are
not shipping-policy measurements.

```bash
PERRY_RUNTIME_DIR=target/release PERRY_NO_AUTO_OPTIMIZE=1 \
  python3 benchmarks/gc_ratchet/check_large_eden_relocation.py \
    --perry target/release/perry --node "$(command -v node)" \
    --output .bench-results/gc-ratchet-relocation.json
```

## Why the GC counters and `heap_total_bytes` are informational (#17253)

The nursery cap's fixed-cost dial (`retune_fixed_cost_scale` in
`crates/perry-runtime/src/gc/tenuring.rs`) sizes Eden from the thread CPU time
a minor costs against the mutator time between minors. One binary therefore
collects at different points from run to run, and the arena reserves capacity
to match: on a quiet macOS host probe 04 ran 22 minors in one traced run and 11
in the next, and in CI `heap_total_bytes` varied by 1-2 MiB within the repeats
of 7 of 14 probes. A bit-identity band cannot gate a timing-driven value, so
these eight cells are still measured, compared and printed as
`drift (informational)` in both profiles, but cannot turn the job red.

`heap_used_bytes` is the retention cell that stays gated: it is bit-identical
across runs and hosts. Correctness against Node, the "the collector ran"
checks, and RSS and wall time on the pinned host stay gated too. Re-gate the
counters only once the nursery size no longer depends on timing.

## Why wall time is excluded from the shared-CI gate

On the pinned quiet host, wall time is stable enough to gate (0.75% spread on
medians of 7). On a GitHub-hosted runner it is not, and no band both survives
neighbour noise and catches a real GC slowdown. Rather than widen the band until
it can never fire, `wall_ms` is marked non-gating in the `shared_ci` profile and
gated in `pinned_host`.

The GC-work dimension is not lost by that choice: `minor_cycles`,
`copied_objects`, `copied_bytes` and `freed_bytes` measure how much work the
collector did without measuring how fast the machine was, and they are gated
everywhere.

`rss_bytes` and `peak_rss_bytes` are excluded from the shared-CI gate for a
different reason: a GitHub runner is a different machine class with a different
baseline RSS, so the comparison is not meaningful there at any band.

## The gate was validated against a real collector change

Unit tests prove the checker fails on injected JSON. That is necessary but not
sufficient — it says nothing about whether the *probes* are sensitive to the
thing the campaign will actually do. So the gate was also run end-to-end against
`PERRY_CONSERVATIVE_STACK_SCAN=full`, the runtime's existing escape hatch for
the legacy conservative stack scan, which is the mechanism the campaign is
adopting.

Control arm (unchanged collector) reproduced the baseline exactly on all eight
probes and exited 0. The conservative-scan arm exited 1 with 60 regression rows:

| Probe | `heap_used_bytes` baseline | with conservative scan | Δ | `minor_cycles` |
|---|---:|---:|---:|---:|
| `01_nursery_churn` | 807,000 | 3,742,800 | +364% | 14 → 0 |
| `02_survivor_promotion` | 5,022,864 | 25,242,760 | +403% | 10 → 0 |
| `03_cross_gen_writes` | 705,320 | 6,494,536 | +821% | 22 → 0 |
| `04_dead_after_deep_stack` | 1,000,728 | 9,187,088 | +818% | 104 → 0 |
| `05_closure_capture` | 1,040,208 | 7,336,208 | +605% | 26 → 0 |
| `06_string_retention` | 746,056 | 4,746,240 | +536% | 64 → 0 |
| `07_array_grow_evacuate` | 1,816,232 | 99,362,360 | +5371% | 80 → 0 |
| `08_map_set_sidetables` | 457,872 | 6,754,560 | +1375% | 84 → 0 |

Two things follow. The probes are sensitive to conservative scanning by orders
of magnitude, not by margin. And a collector that stops running copying minors
at all is reported as a regression on `minor_cycles` rather than as a harness
error — the "probe ran no collection" rule deliberately lives in
`validate_artifact` (you may not *pin* such a probe) and not in `measure`, so
that the largest possible regression is not misdiagnosed as "your probe is too
small".

### `PERRY_CONSERVATIVE_STACK_SCAN=full` is this gate's sensitivity arm — keep it

CLAUDE.md's kill-policy says an unexercised mode gets deleted, and `=full` was a
clean candidate: it failed **134 of 1574** `perry-runtime` tests, a shipped
escape hatch nobody had verified (#7148). It was **kept** rather than deleted
for the reason this section documents — it is the only end-to-end proof that
`gc-ratchet` can fail. Deleting the mode would delete a gate's proof, which is
the same failure the kill-policy exists to prevent, one level up.

It is verified instead. The 134 failures were not soundness failures: a
collector test's central assertion is *"this object should have been
collected"*, and an ambient conservative scan retains whatever the native stack
looks like a pointer to, so `=full` broke exactly the assertions the suite
exists to make. Since #7147 the test build has one declared scan mode and the
isolation guards are its authority, so as of #7148 a pinned per-thread override
beats an env request for `Full` **in the test build only** — the env var may
make the scan less aggressive than a test declared, never more. Production
binaries pin no override, so the arm above is unchanged and still forces the
scan.

The `heap_used_bytes` column above is also the quantitative case behind #7148:
every `force_full_scan()` that fires at runtime is a collection that runs no
copying minor, so the four *automatic* fallback sites were each worth this much
RSS whenever they were reached. They are now counted
(`[gc-scan-fallback] site=… automatic=…` under `PERRY_GC_DIAG`), so a probe run
shows directly whether any of them fired.

## Cross-host evidence (why the shared-CI profile gates what it gates)

The baseline is captured on an 8-core M1 with 8 GB at load ~1.2. The first
`gc-ratchet` CI run executed on a **3-core virtualised M1 with 7 GB, macOS
14.8.7, at load 25.6** — a different machine class under heavy load. Comparing
that run's medians against the pinned baseline:

| Metric | Cross-host result |
|---|---|
| `heap_used_bytes`, `heap_total_bytes` | **bit-identical on all 8 probes** |
| `minor_cycles`, `step_cycles`, `promoted_objects`, `promoted_bytes`, `freed_bytes` | **bit-identical on all 8 probes** |
| `copied_objects`, `copied_bytes` | drift ≤0.06% on 6 of 8 probes, identical on the rest |
| `peak_rss_bytes` | within ±0.6% |
| `wall_ms` | **+54% to +60%** |

Three things are settled by this.

Retention really is load-independent: it reproduced byte-for-byte on a box under
load 25.6, which is the property the whole shared-CI gate rests on.

The evacuation counters are *nearly* host-invariant but not exactly so —
`copied_objects` and `copied_bytes` carry a sub-0.1% host-dependent component,
presumably because the scavenger's trigger interacts with allocation timing.
That is ~80× inside their 5% band, so they stay gating, but do not assume
bit-identity across hosts the way you can for retention.

Excluding `wall_ms` from the shared-CI gate was not caution, it was necessary.
The same binary is 54–60% slower on the runner. Any wall-time band tight enough
to catch a GC slowdown would have made every CI run red on day one.

## Direction

Retention, memory and timing regress only upward, so their bands are one-sided.
The evacuation counters are two-sided: they are a behavioural fingerprint of the
collector, not a score. A collector that suddenly copies fewer objects has
changed — plausibly because objects are now pinned — and must be re-pinned
deliberately rather than silently congratulated.

## Taking one cell out of the gating family (`probe_overrides`)

`tolerances.json` is keyed per metric per profile. That is the right
granularity for a *band*, which expresses a machine class's noise floor. It is
the wrong granularity for "can this metric carry a gate at all on this
workload", which is a property of the workload — and the two were conflated
until #7554.

The symptom: `12_large_live_set` retention stopped being bit-identical, the
pinned artifact recorded a non-zero spread, and the assertion that refuses to
gate a metric on a spread it cannot support fired — **in the CI step that runs
before the measurement step**, so all twelve probes stopped running on every
branch for two days. The prescribed fix, "take this metric out of the gating
family for this probe", could not be expressed: the only lever turned
`heap_used_bytes` gating off for all twelve.

So `tolerances.json` has a `probe_overrides` section:

```json
"probe_overrides": {
  "12_large_live_set": {
    "heap_used_bytes": {
      "gating": false,
      "rationale": "NOT GATED ON THIS PROBE. …why…",
      "evidence": {
        "observed_runs": 21,
        "observed_spread": 4536,
        "measured_on": "…host, commit, build…",
        "issue": "https://github.com/PerryTS/perry/issues/7554"
      }
    }
  }
}
```

Deliberate properties, each of them a refusal:

- **It may only set `gating` to `false`.** An override exists to remove a cell
  from a gating family. Putting one back is the profile's job, where a reader
  looking for what is gated will find it.
- **It never touches the band.** An excluded cell is still measured, still
  compared, and still printed — a breach shows as `drift (informational)`
  rather than vanishing. `check` also prints every override with its reason
  under the table, so a `no` in the Gating column can be explained without
  opening another file.
- **The evidence is checked, not merely stored.** At least 21 runs — the same
  number every band in the file is justified by — and a spread that is
  actually non-zero. You cannot exclude a metric you have not shown is
  ungateable.
- **An override that matches no probe fails**, the same rule
  `scripts/gc/gc_root_dominance_allowlist.json` carries. Fixing the
  non-determinism means deleting the entry, not leaving it to outlive its
  reason.
- **Overriding every probe for a metric fails.** Assembled one cell at a time,
  that is a profile-level `"gating": false` with nowhere to read the reason.

The bit-identity rule itself now lives in `validate_artifact`, so an artifact
carrying a non-deterministic gating cell cannot be *pinned*. Before #7554 the
rule existed only in `tests/tooling/infrastructure/test_gc_ratchet.py`, which is why a bad pin could
be committed and only wedge CI afterwards.

The former `12_large_live_set.heap_used_bytes` entry was deleted by #7558,
which removed its cause. The two current entries exclude only
`07_array_grow_evacuate.copied_bytes` and `.freed_bytes`, with the following
evidence. Removing the placement dependency would allow deleting these entries.

### Array growth: placement changes the collection point (#9790)

Twenty-one executions of one unchanged binary produced two counter tuples.
Every stdout matched Node 26.5.1. Retained heap, arena capacity, minor/step
counts, copied/promoted object counts, and promoted bytes were identical.
The [receipt](evidence/9790-array-growth-pacing.json) records raw byte-counter
samples, stable metrics, and compiler/runtime/probe hashes.

Temporary logging in `move_young` cross-checked the counters against the actual
headers moved. Only the fifth minor's live cohort differed: an 8,208-byte array
with length 640, capacity 1,024, and seed 5,207 was reached through the ring's
remembered edge in one run. The other run instead copied a 144-byte array with
length 1, capacity 16, and seed 5,240 from the native stack. The difference is
exactly **8,064 bytes**, while both runs copy one object. Summing the other
copied headers gives the same result in both runs.

The freed-byte difference also balances against the actual from-space usage:

| Fifth minor | Higher copied bytes | Lower copied bytes |
|---|---:|---:|
| Eden bytes | 16,775,936 | 16,776,080 |
| Active survivor bytes | 517,248 | 517,248 |
| Copied bytes | 525,312 | 517,248 |
| Promoted bytes | 131,328 | 131,328 |
| Freed bytes | 16,636,544 | 16,644,752 |

In each column, freed = Eden + active survivor - copied - promoted; malloc
reclamation is zero. There is no unexplained accounting remainder.

Block-boundary logging located the pacing cause. `arena_cell_alloc` checks GC
pressure when its current block cannot satisfy an allocation. Promotion walks
address-keyed root tables, so equal total promoted bytes can fill individual
old blocks differently. In the higher-copy run, an old block overflowed on a
4,112-byte growth request after young occupancy had crossed the cap. In the
lower-copy run, that old-block rollover occurred earlier, below the cap; the
next nursery block overflow armed collection while starting the next array.
`js_array_grow` can fall back to old allocation when a growth cannot fit the
current nursery block, connecting this workload to that old-block geometry.
The earlier dirty-page statistics also vary with placement; they alone would
not have established the cause.

The two byte counters therefore describe real, placement-dependent work on
this workload. They remain measured and displayed, with their existing bands;
only their ability to fail the gate is excluded. The probe's correctness,
retention, cycle counts, copied/promoted object counts, and promoted bytes
remain gated, as do these byte counters on every other probe. Runtime pacing
and the probe's allocation sequence are unchanged.

The determinism check now runs in `check`, where the baseline's reviewed
overrides are available. An unlisted disagreement still fails even if its
median equals the baseline, and the full measurement artifact survives for
inspection. `assemble` still refuses to pin any nondeterministic gated cell.

### What that probe's non-determinism was, and where it went (#7558)

It was a property of the *measurement point*, not of the collector's steady
state. Every probe reads `process.memoryUsage()` after an explicit `gc()`, and
an explicit `gc()` used to run a full mark-sweep with a **forced conservative
stack scan** — `PERRY_GC_DIAG` printed `[gc-scan-fallback] site=manual_collect
automatic=false` on every run of every probe. A conservative scan retains
whatever the native stack happens to look like a pointer to, and the stack
residue at that moment differs between runs.

Diffing two full traces that disagreed showed it directly: the minors, the
tenuring decisions, the step cycles and every copy/promote counter matched
exactly, and the only difference was in the *last* collection's `freed_bytes`.

The tax was not confined to that probe, and it was much larger than the
variance. `gc_ratchet.py classify` on `main` at `961777904`, all twelve probes:

| probe | conservative | precise | excess |
|---|---:|---:|---:|
| `01_nursery_churn` | 7,325,584 | 5,228,512 | **28.63%** |
| `02_survivor_promotion` | 9,678,792 | 9,416,632 | 2.71% |
| `03_cross_gen_writes` | 1,427,664 | 1,394,880 | 2.30% |
| `04_dead_after_deep_stack` | 4,897,320 | 4,891,968 | 0.11% |
| `05_closure_capture` | 7,426,960 | 5,329,880 | **28.24%** |
| `06_string_retention` | 7,058,896 | 4,961,800 | **29.71%** |
| `07_array_grow_evacuate` | 15,649,104 | 15,649,104 | 0.00% |
| `08_map_set_sidetables` | 1,512,456 | 1,512,456 | 0.00% |
| `09_try_catch_roots` | 6,020,664 | 5,825,256 | 3.25% |
| `10_store_receiver_across_alloc` | 4,664,632 | 4,664,632 | 0.00% |
| `11_collect_at_depth` | 7,390,832 | 5,097,776 | **31.03%** |
| `12_large_live_set` | 59,942,456 | 51,668,568 | 13.80% |

Only `12_large_live_set` had a non-zero *spread* (864 bytes over 3 repeats),
which is why it was the only cell that had to stop gating — but nine of twelve
probes were reporting a retained heap that included a residue term, and on four
of them that term was the larger part of the reported movement.

#7558 removed the force: explicit `gc()` now consumes the same precise root set
every automatic collection in a production binary already uses. Re-running
`classify` on that build reports **excess 0.00% on all twelve probes and spread
0 on all twelve**, so `heap_used_bytes` now means what its name says and the
override is gone.

### The measurement must show the collector ran

`check` fails a probe whose current run reports `minor_cycles == 0`, or
`copied_objects + promoted_objects == 0`, where the baseline reports more —
rather than leaving that to the tolerance arithmetic. The arithmetic could not
catch it: six probes pin `minor_cycles` at 1 and the allowance floor is also 1,
so a collapse from 1 to 0 is `delta == -allowance` and scored `ok`. The largest
regression this ratchet exists to catch — a collector that stops running copying
minors — was being reported as passing.

**Why the second probe is a sum (#7558).** It used to be `copied_objects`
alone. Both counters come from the same `[gc-copy-minor] ran` line: they are the
evacuating minor's own accounting of *where* it put each survivor — survivor
space, or straight to old-gen. At #7558 both destinations required relocation, so the sum then
answered "did the copying minor move anything". In-place promotion subsequently
made the sum a minor-activity check only; the separate probe-13 check above
requires actual copying. #7558 produced the
distinction for real: with the conservative scan gone, the adaptive-tenuring
seed (`gc/tenuring.rs`, which deliberately refuses input from a conservatively
scanned cycle) started receiving data on `gc()`-driven workloads,
`tenuring_survivals` fell 4 → 1 on `09_try_catch_roots` and `11_collect_at_depth`,
and every survivor was promoted on first copy: `copied_objects` 5,823 → 0 with
`promoted_objects` 0 → 6,077. That is a copying minor that moved *more*.

This is not a loosening. `copied_objects` keeps its own two-sided 5% band, so
the same shift is still a `-100%` **REGRESSION** row that has to be re-pinned
deliberately — it just is not *also* reported as "the collector did not run".
And it closes a hole the #7558 re-pin would otherwise have opened: a baseline
pinning `copied_objects = 0` on those two probes would have made the old rule's
`base > 0` guard permanently false exactly where it had most recently fired.

## A defect in the artifact costs one cell, not the whole gate (#7554)

Artifact validation used to abort on the first problem it found, and it runs
*before* the measurement step. So one cell — `12_large_live_set.heap_used_bytes`,
spread 6,768 bytes — meant none of the twelve probes executed on any branch for
three days. Two GC pacing changes (#7594, #7596) merged inside that window and
each had to hand-run a both-arms A/B in place of the gate. The claim that caused
it was about **one cell**; nothing about it voided the other 143 or made the
probes unrunnable.

Defects now carry a scope, and the scope is the blast radius:

| scope | examples | what it voids |
|---|---|---|
| `artifact` | wrong schema, missing metric, a summary that disagrees with its own samples | everything — still fatal, still in preflight |
| `probe` | pinned without an oracle diff, pinned with no collection | that probe's rows |
| `cell` | spread ≠ 0 on a metric whose band's premise is bit-identity | that one cell |

A `probe`- or `cell`-scoped defect **demotes** its subject out of the gating
family for the run and is reported as a failure. So `check` still measures all
twelve probes, still evaluates the other cells, and still names a regression
elsewhere in the matrix — while the defect itself keeps the job red. Fail-open
per cell, fail-closed on the verdict.

The CI preflight runs `validate --scope structural`, which fails only on the
fatal kind. That is not a hole: `check` re-derives the same defect list and fails
on every entry, and
`tests/tooling/infrastructure/test_gc_ratchet.py::FailOpenPerCellTests::test_structural_preflight_defers_every_defect_it_waves_through`
asserts that coupling one planted defect shape at a time. Without it the flag
would be indistinguishable from suppression.

`assemble` is deliberately *not* fail-open: pinning refuses any defect outright,
so a maintainer cannot freeze an unfit artifact. The lenient path exists only for
an artifact already in the tree, where the alternative is measuring nothing.

```bash
python3 benchmarks/gc_ratchet/gc_ratchet.py validate               # strict: any defect fails
python3 benchmarks/gc_ratchet/gc_ratchet.py validate --scope structural   # what CI preflight runs
```

## Running it

Checking on the pinned quiet host, with memory and time gated:

```bash
cargo build --release -p perry -p perry-runtime-static -p perry-stdlib-static
PERRY_BIN=$PWD/target/release/perry \
PERRY_RUNTIME_DIR=$PWD/target/release \
  ./benchmarks/gc_ratchet/run_gc_ratchet_baseline.sh --check
```

The driver refuses to run unless the tree is clean, the host is on AC power,
there are at least 9 GB free, the pinned Node is present at the expected
version, and CPU-active has been at or below 25% for 60 consecutive seconds. It
requires `PERRY_BIN` and `PERRY_RUNTIME_DIR` to be named explicitly rather than
searching, because build outputs are invisible to `git status` and an implicit
search can pick up an archive from an unrelated worktree.

Ad-hoc, without the quiet-host gating (for a quick look, not for evidence):

```bash
python3 benchmarks/gc_ratchet/gc_ratchet.py measure \
  --perry target/release/perry --repeats 7 --output /tmp/current.json
python3 benchmarks/gc_ratchet/gc_ratchet.py check --current /tmp/current.json
```

★ **`--probes-dir` pointed at a copy outside the repo is a different
compilation, and its retention is not comparable to the pinned artifact.** A
probe compiled with a `package.json` in scope retains one more 1 MiB arena block
at `gc()` than the same source compiled without one, and `09_try_catch_roots`
sits on that boundary: 5,825,256 from the repo directory, 4,777,624 from any of
three `/tmp` directories, and 5,825,256 again from `/tmp` **with a
`package.json` copied in** — each stable across repeats. Read against the
baseline that is a −17.98% "improvement" in a probe nothing touched, and it cost
real time before it was localised. The driver and CI always compile from
`benchmarks/gc_ratchet/probes`, so the gate is self-consistent; *ratios between
arms measured in the same directory* are unaffected, which is what makes a
copied directory usable for an A/B and not for a comparison against the pin.

(This is not build non-determinism, which was ruled out in the same session: two
builds of one probe from one directory differ byte-for-byte and report the
identical retention.)

## What `heap_used_bytes` actually contains (#7559, #7558)

**A retention row is not evidence of a collector regression until it has been
classified.** Two properties of the measurement point made this metric move for
reasons that had nothing to do with what the collector retained. Both are now
gone — #7558 removed the first, #7886 the second — and both are kept here
because the triage advice they justified changed with them.

1. ~~**The measurement forces the conservative native-stack scan.**~~ **Removed
   by #7558.** Every probe reads `process.memoryUsage()` immediately after an
   explicit `gc()`, and until #7558 an explicit `gc()` was the one site in Perry
   that *forced* that scan (`ManualGcScanGuard`, #4977 — the production default
   is `Auto`, which skips it). The reading was therefore taken under a root set
   nothing else in the language used, and it included whatever the native stack
   happened to look like a heap pointer to at that instant. It no longer is:
   `gc()` consumes precise roots, and `classify` reports excess `0.00%` on all
   twelve probes. **`classify` is now also the check that this term has not come
   back** — a non-zero `excess` column means somebody re-added a forced scan.
2. ~~**`js_arena_stats` sums block *offsets*, not live bytes.**~~ **Removed by
   #7886 (#7879).** It is why (1) was so expensive while both were live: a
   block's bump pointer never moves backwards and a block holding one marked
   object cannot be reset, so a single stale stack word cost a whole **1 MiB
   nursery block**, an amplification of roughly 26,000x. (That was the nursery's
   version of the old-generation accounting bug #7437/#7443 fixed by subtracting
   swept holes.) `js_arena_stats` now reports `arena_live_allocated_bytes()`: a
   GC publishes an exact object census, and between collections bump growth and
   free-list reuse adjust it, so `heap_used_bytes` is exact immediately after the
   probe's `gc()` — which is where every probe reads it. The block high-water sum
   still exists as `arena_in_use_bytes()`, deliberately, as a
   placement/fragmentation quantity; it is no longer what the gate compares.

   **Consequence for triage: a whole-block jump in `heap_used_bytes` is no longer
   the expected shape of one retained object.** A move of ~1 MiB now means about
   1 MiB of objects. The measurement immediately below predates this change and
   is kept as the dated evidence it was.

Measured across the 74 commits between the 2026-08-05 pin (`5e236e6e2`) and
v0.5.1321, both endpoints built identically and both reproducing the pinned
artifact byte-for-byte on all twelve probes:

| | probes moved | direction |
|---|---|---|
| `heap_used_bytes` (what the gate compares) | **5 of 12**, always by whole blocks | 3 down, 2 up |
| retention with the scan off (what the collector kept) | **2 of 12** | both **down** |

`05_closure_capture`'s `+16.44%` breach is the extreme case: its precise
retention was **5,329,880 bytes at both endpoints, to the byte**, while its
false-root residue went from one 1 MiB block to two. `02_survivor_promotion`'s
`+2.77%` is the same shape one survivor block down (256 KiB), and its precise
retention *fell* by 1,600 bytes. Neither is a collector regression.

The probe's own live set is not what is being reported either: sweeping
`05_closure_capture`'s `BATCHES` from 690 to 710 — a workload whose live set is
approximately zero at the measurement point for every value — moves
`heap_used_bytes` between 6,501,264 and 7,426,960 in a 1 MiB sawtooth, because
what is left over is the un-reset tail blocks' bump pointers.

### `classify` — split residue from retention in one command

```bash
PERRY_RUNTIME_DIR=$PWD/target/release PERRY_NO_AUTO_OPTIMIZE=1 \
python3 benchmarks/gc_ratchet/gc_ratchet.py classify --perry target/release/perry
```

It runs every probe twice — once as the gate does, once with
`PERRY_CONSERVATIVE_STACK_SCAN=off` — and prints the split, plus the census of
which conservative-scan sites actually fired. It refuses to tabulate a probe
whose *output* changes when the scan is disabled (the scan was load-bearing for
that probe's correctness, so its precise number is not evidence), and it refuses
to report a precise reading that is not bit-identical across repeats. The
conservative reading is allowed to vary and its spread is reported instead —
that spread on `12_large_live_set` is why #7554 had to stop gating the cell.

A row whose `excess` moved and whose `precise` did not is a false-root artifact.
A row whose `precise` moved is a real retention change and the rest of this
document applies to it.

**Since #7558 the expected reading is `excess 0` on every row**, because the
probes' own `gc()` no longer forces the scan and none of them reaches an
automatic site that pins anything at the measurement point. That makes the tool
do double duty: it still splits a breach, and a non-zero `excess` column is now
itself the finding — either a forced scan came back at `gc()`, or an automatic
site (`old_reclaim_alloc_point`, `nursery_churn_slack_valve`,
`emergency_reclaim`, `manual_minor`) started firing on that workload. The
`scan sites` column names which.

## When the gate goes red

1. **Read the table.** The failing rows name the probe and the metric. Retention
   up means something is being kept alive that used to be collected.
   `copied_objects` down means objects that used to be evacuated no longer are.
   `freed_bytes` down means the same allocation sequence reclaimed less.
2. **Classify a retention row before believing it** — `gc_ratchet.py classify`,
   above. This step is not optional: #7559 was a `+16.44%` retention breach with
   every collector counter at `+0.00%`, and the answer was that nothing was
   retained that had not been retained before.
3. **Reproduce locally** with the ad-hoc commands above. Retention and GC
   counters do not need a quiet box — they are load-independent.
4. **Fix it, or accept it.** If the shift is intentional and reviewed, re-pin:

   ```bash
   PERRY_BIN=... PERRY_RUNTIME_DIR=... \
     ./benchmarks/gc_ratchet/run_gc_ratchet_baseline.sh --pin \
       --notes "why this shift is intentional and who reviewed it"
   ```

Re-pinning to make a red gate go green, without that reasoning written down in
`--notes` and in the PR, defeats the entire purpose of the ratchet. The artifact
records the commit, host, load average at capture, toolchain versions, and
SHA-256 of the `perry` binary and both runtime archives, so a re-pin is
auditable after the fact.

When only a subset of deterministic cells is accepted, do not replace the
whole artifact and silently move rows that stayed inside their bands. Copy only
the proven cell distributions from the exact measurement and add an
`accepted_deterministic_deltas` receipt. Each row in that receipt records its
old and accepted median plus the causal merged commit(s); the checker treats a
missing cause, duplicate row, malformed input hash, or receipt/pin disagreement
as a fatal artifact defect. The receipt is provenance, not an allowance:
`evaluate` never reads it when deciding whether a future measurement regressed.

## Adding a probe

Adding or removing a probe changes the baseline's probe set, and the checker
fails on a set mismatch rather than silently ignoring the new one. So a new
probe requires a deliberate re-pin, which is the intended friction. The probe
must trigger at least one minor collection or the harness refuses to pin it.

If the probe is a probe of a *configuration* rather than only of a workload,
declare it with a `// gc-ratchet-env:` directive (see the large-Eden arm above)
and check that the resulting run still reaches the collector you meant: a knob
that quietly moves a workload off the path it was chosen to exercise is the
failure this suite has paid for most often.

## Files

| Path | Purpose |
|---|---|
| `probes/*.ts` | the workloads |
| `gc_ratchet.py` | measure / classify / assemble / check / validate |
| `tolerances.json` | every band, with the variance it was derived from |
| `baseline/gc-ratchet-v1.json` | the pinned artifact |
| `run_gc_ratchet_baseline.sh` | quiet-host driver (`--check` / `--pin`) |
| `../../tests/tooling/infrastructure/test_gc_ratchet.py` | proves the gate fails on each failure mode |
| `../../.github/workflows/gc-ratchet.yml` | CI wiring |


## Recovery from the unwatched main failures (#9829)

The [recovery record](evidence/9829-recovery.md) explains the selective counter
acceptance, repaired receiver-store probe, 21-run large-Eden capacity exclusion,
historical A/Bs, and evidence grades. Only accepted deterministic distributions
move; the original quiet-host RSS/time pin remains separate.

Scheduled and main-branch dispatch runs now open or update one GC ratchet issue
on failure, including the run/SHA, last green, failing rows and their delta.
The next successful main-line run closes it. Reporting has a separate job and
does not swallow the measurement/check exit status.
