# Benchmarks

One program per file, in a folder per subject. `bench.py` finds them, compiles them with
Perry, runs them beside Node and refuses a number when the two outputs differ.

```bash
export PERRY_BIN=target/release/perry         # its archives beside it
python3 benchmarks/bench.py run               # everything
python3 benchmarks/bench.py run strings       # one subject
python3 benchmarks/bench.py run json/readonly # one case
python3 benchmarks/bench.py run strings --against node,/path/to/older/perry
```

The table goes to the terminal and the numbers to `.bench-results/latest.json` (`--out`), with
the commit, the machine, the versions and the spread of the runs. `packages/` needs
`npm ci --ignore-scripts` in that folder once.

## See what got slower

```bash
python3 benchmarks/bench.py run --history ~/perry-benchmarks
```

It keeps every result in that folder and prints only what got worse since the last run of the same
machine and build, with the commits between the two. `README.md` in the folder is the page with the
newest numbers, the trend of each case, and compile time and peak memory. `--compile NAME=FILE`
adds a program from anywhere that is only compiled.

## Add or change a case

Put `benchmarks/<subject>/<name>.ts` there; nothing else lists it. Name it for what it does. It
prints a result that Node prints too, never a date or a path. Two optional comment lines at the top:

- `// sizes: 100 600`: the program does `process.argv[2]` units of work. It runs with both
  numbers and the difference counts, so start and warm-up are not in the result.
- `// peer: hello`: the program is one side of a connection; `http/peer.mjs` is the other.

A program may print `ms:<n>`, its own time without its setup. Choose sizes that take 0.1 to 1 second.

## Read a number

- **Instructions** decide wherever the machine counts them (macOS on real hardware, Linux with
  `perf`). They repeat within about 1 %, also on a busy machine. **Time** does not.
- **Spread** is the highest minus the lowest run, in percent of the median.
- **Slower** means: more than the spread and more than 3 % of instructions (10 % of time, 20 % of memory,
  5 % of the instructions of a compile, 1 % of the size), in two measurements. The rest is noise.
  Steps too small for that show up in "Slower little by little".
- **Perry / Node** below 1 means that Perry needs less. It compares instructions where counted.
  A case without `// sizes:` includes the start, about 0.6 G instructions for Node.

## The public page

[The page](https://github.com/PerryTS/perry/tree/benchmarks) has the newest numbers, the trend and what got
slower. `run --history DIR --publish` pushes it with the new result to the branch `benchmarks`, only when
every case was measured. The names given to `--compile` are public too.

## Limits in CI

| What | Limit | Checked by |
|---|---|---|
| Time and memory of 24 cases | `baseline.json`: +20 % and +30 %; blocks a release | `bench.py check` |
| Size of small programs | `size/budget.json`: +2 % | `scripts/check/runtime_size_budget.py` |
| Size of the compiler and archives | `size/archive-baseline.json`: +15 %; blocks a release | `compiler-runtime.yml` |
| `apps/` with the default driver | same output as Node | `scripts/test/auto_opt_app_patterns.sh` |
| Collector, generated code, thread locals, web size, kernels against C | the README or budget in each folder of `gates/` | its own script |

`gates/` holds the programs of checks that look inside Perry; `bench.py` does not run them.
