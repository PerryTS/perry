# GC ratchet

A Perry-against-Perry regression gate over retention, collection counts and memory, run by the
`gc-ratchet` CI job. It is not the public benchmark baseline (`benchmarks/public_baseline.py`);
never regenerate one from the other.

## Baseline

The pinned numbers belong in `baseline/gc-ratchet-v1.json`. **None are recorded for the page
heap.** Until that file exists the job measures, uploads the measurement, and fails in `check`
with `MISSING BASELINE`. Record it on the runner class that gates.

## What is measured

| Family | Metrics | Source |
|---|---|---|
| retention | `heap_used_bytes`, `heap_total_bytes` | `process.memoryUsage()` after the probe calls `gc()` |
| gc | `young_cycles`, `full_cycles`, `freed_bytes` | the `[gc-log]` lines of a second run with `PERRY_GC_LOG=1` |
| memory | `rss_bytes`, `peak_rss_bytes` | the probe and `wait4` |
| timing | `wall_ms` | the harness |

Each probe prints `probe:` and `checksum:` lines on stdout, compared byte for byte with Node, and
`#gcmetric key=value` lines on stderr.

On native targets the roots include a conservative scan of the stack, so a stale word can keep an
object one collection longer than the program needs it.

`tolerances.json` holds the bands and says which cells gate. The `shared_ci` profile gates what
transfers between machines; `pinned_host` also gates memory and time.

## A probe that needs its own run configuration

A probe declares it in its source, one variable per line:

    // gc-ratchet-env: PERRY_NAME=value

The harness passes it to every run of that probe, records it, and `check` fails when a run used
another configuration than the baseline. Only `PERRY_*` names are allowed, and not `PERRY_GC_LOG`,
which the harness sets itself.

## Running it

    python3 benchmarks/gc_ratchet/gc_ratchet.py measure --perry target/release/perry \
        --node "$(command -v node)" --output current.json
    python3 benchmarks/gc_ratchet/gc_ratchet.py check --current current.json --profile shared_ci

On a quiet host `run_gc_ratchet_baseline.sh` measures and compares (`--check`) or pins
(`--pin --notes "why"`). Pin only a shift that was reviewed and accepted.

## When the gate goes red

Read the table: it names the probe and the metric. A correctness row is a wrong program, not a
band. A probe that ran no young or no full collection where the baseline did is reported
separately from the bands.

## Taking one cell out of the gate

`probe_overrides` in `tolerances.json` sets `gating` to false for one (probe, metric) cell. It
needs a rationale and evidence: at least 21 runs and a non-zero spread.

## Adding a probe

Add `probes/NN_name.ts` that allocates into something that escapes, calls `gc()`, and prints the
lines above. It must run at least one collection, or it cannot be pinned.
