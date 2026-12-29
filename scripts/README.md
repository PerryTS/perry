# scripts/

Which command serves which purpose. Run everything from the repository root.
Each script describes its options in its first lines or with `--help`.

## Every day

| Purpose | Command |
|---|---|
| Build Perry, its archives and their sidecars | `scripts/dev_build.sh` |
| Compare programs with Node | `python3 scripts/parity.py run <folder or case> --mode auto` |
| Run the Rust tests of what you changed | `scripts/test_affected_crates.sh --base origin/main` |
| Run every lint gate CI runs | `scripts/run_lint_gates.sh` |
| Regenerate the API reference | `scripts/regen_api_docs.sh` |

## By folder

| Folder | Holds | Start here |
|---|---|---|
| `build/` | Release and container builds, build caches, link order | `cargo_cached.sh`, `linux_musl.sh`, `linux_glibc_2_31.sh` |
| `check/` | Lint gates that read the source; `baselines/` has what they compare with | `run_lint_gates.sh --list`, `npm run check` |
| `ci/` | What a CI run does and whether its gates still run | `ci_plan.py --table`, `test_owners.py` |
| `test/` | Suites that run a built Perry | table below |
| `gc/` | Checks of the garbage collector | `gc_repsel_matrix.py`, `gc_schedule_fuzz.sh`, `gc_root_dominance_corpus.sh` |
| `gc_call_effects/` | The sidecars Perry needs beside its archives | `sidecars.sh target/<profile>` |
| `wasi/` | WASI toolchain, runtime, checks and packages | `wasi_toolchain.sh`, `wasi_build_runtime.py`, `wasi_run.py` |
| `bench/` | Speed, memory and size comparisons | `package_bench.py`, `measure_linux_rss_ab.py`, `web_runtime_size.py` |
| `generate/` | Files made from Node or from the sources | `gen_feature_matrix.py`, `gen_parity_gaps.py` |
| `debug/` | Tools for one investigation | `capture_linux_incident.py`, `typed_feedback_profile.py`, `top_births/` |
| `deps/` | Dependency and tool updates, with their waiting period | `npm run update`, `npm run soak`, `npm run actions:update` |
| `release/` | The sweep before a release, packaging and publishing | `release_sweep.sh`, `cut_release_notes.sh`, `npm run publish:status` |

## Suites in `test/`

| Purpose | Command in `scripts/test/` |
|---|---|
| Node's own tests | `node_core_subset.py`, `node_compat_matrix.mjs --module <name>` |
| The ECMAScript suite | `test262_subset.py`, compared by `test262_ratchet.py` |
| The examples in the documentation | `run_doc_tests.sh`, `run_doc_tests.ps1` |
| C linking, package layouts, dylibs | `run_compiler_scripts.sh` |
| Emitted code | `compiler_output_regression.py`, `run_scalar_method_ir_guard.sh` |
| Memory growth and memory errors | `run_memory_stability_tests.sh`, `asan_runtime_tests.sh` |
| Threads and thread-local cost | `run_thread_tests.sh`, `tls_budget_gate.sh` |
| UI on a simulator or emulator | `run_simctl_tests.sh`, `run_android_emu_tests.sh`, `run_ui_styling_matrix.sh` |
| The updater | `smoke_updater.sh`, `smoke_updater.ps1` |

Checks that belong to one subject live beside their inputs, in
`tests/integration/`; [tests/README.md](../tests/README.md) says where a test goes.

## Adding a script

- Put it in the folder of its purpose, and name it for what it does, without an issue number.
- Something must start it: a workflow, another script, or a line on this page or in `docs/`.
- **Python 3 without packages** for checks and test runners. Every CI machine has it.
- **Bash** only for a short chain of commands, and **PowerShell** only for Windows hosts.
- **TypeScript**, run directly by Node, for npm publishing and dependency updates: `package.json` starts them.
