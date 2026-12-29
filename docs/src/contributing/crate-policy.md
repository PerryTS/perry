# Crate policy

Perry uses crates to isolate real build, linking, platform, and compatibility
seams. A crate is not a substitute for an internal Rust module: every workspace
member adds dependency-graph, CI, release, and maintenance cost.

## When a crate is justified

A crate should satisfy at least one of these conditions:

- it produces an independently consumed artifact;
- it implements a selectable codegen or platform target;
- it isolates a platform toolchain or a substantial optional dependency;
- it owns a stable interface used across otherwise independent modules;
- it is a tool, fixture, or test harness invoked independently;
- excluding it measurably avoids compiling or linking its implementation.

A crate is not justified only because it organizes source files, is large or
small, anticipates a future implementation, or re-exports its only dependency.
Apply the deletion test: if deleting the crate moves its implementation into
one existing owner, the seam is probably shallow; if its complexity would
spread across several callers or artifact pipelines, it is earning its place.

## Workspace categories

Every member is classified in `workspace-architecture.json`:

| Category | Meaning |
|---|---|
| `product` | A user-facing binary or primary product entry point. |
| `compiler-core` | Shared compiler representation or compilation phase. |
| `codegen-adapter` | Selectable output-target implementation. |
| `runtime-core` | Runtime, ABI, stdlib, or closely coupled runtime capability. |
| `binding` | Independently linked native library binding. |
| `platform-core` | Shared UI/platform contract. |
| `platform-adapter` | OS-specific implementation of a platform contract. |
| `artifact-wrapper` | Thin crate whose purpose is producing a named artifact. |
| `tool` | Independently invoked contributor or product tool. |
| `test-support` | Shared test implementation or harness. |
| `fixture` | Compileable documentation or integration fixture. |

Its `decision` records the reviewed direction: `keep`, `merge`, `externalize`,
`remove`, or `review`. Decisions describe the architecture roadmap; they do not
authorize deleting compatibility without the relevant migration and tests.
Its `what` says in a sentence what the crate is and why it is one, and
`platforms`, where the crate names platforms, what really works on each: a stub
that returns nothing is missing, not supported.
Binding entries also carry a `migration` that refines the general decision:
`core-runtime`, `compile-source`, `external-package`, or `remove`. The native
[binding governance policy](../native-libraries/governance.md) defines those
targets and their compatibility gates.

Choose the decision by applying the same seam test consistently:

- `keep`: the crate owns a justified artifact, adapter, stable contract, or
  independently executed tool/test surface;
- `merge`: the crate is a shallow source boundary with one natural owner and no
  independently selected artifact or toolchain;
- `externalize`: the crate is an optional integration with an independent
  version/release lifecycle and can consume Perry's stable interface;
- `remove`: the crate is obsolete, duplicated, or has no supported consumer;
- `review`: evidence is insufficient; name the missing usage or migration
  evidence before choosing a destructive direction.

Re-review a decision when a crate gains or loses an artifact target, a platform
toolchain, production consumers, or a stable interface. Size alone is never a
reason to split or merge it.

## Dependency rules

- Native bindings use `perry-ffi` as their production interface to Perry.
- A production dependency from `perry-ext-*` to `perry-runtime` is forbidden.
- Test binaries may enable `perry-ffi/runtime-link`; that edge provides runtime
  symbols for tests and is not part of the binding's distributed contract.
- Runtime and stdlib functionality must have one production implementation.
  Temporary bundled/external twins require an explicit migration path.
- Workspace dependencies are declared centrally when multiple members share
  the same internal crate or third-party version.

## Duplicate native exports

Two crates that export the same unmangled symbol can break the link of some feature
combination. `scripts/check/native_export_collisions.py` finds them in the sources of
`perry-runtime`, `perry-stdlib`, `perry-ffi` and every `perry-ext-*` crate, with their
export macros expanded:

```bash
python3 scripts/check/native_export_collisions.py                              # the gate
python3 scripts/check/native_export_collisions.py --no-raise-vs origin/main    # nothing new may be recorded
python3 scripts/check/native_export_collisions.py --inventory                  # print the known ones
```

The known duplicates are recorded in `scripts/check/baselines/native_export_collisions.json` with their
source paths. They are alternatives, never linked together: a `bundled-*` feature of
`perry-stdlib` beside an external binding, or a runtime stub beside the real provider.
Do not delete one side without tests for the builds that use it. When you do remove a
duplicate, remove its record too, or the gate fails.

The script reads sources only. It does not see UI crates, symbols from procedural macros
or assembly, or code that a build script generates.

## Default build

The default workspace member is the `perry` CLI. Cargo builds the CLI's real
dependency closure, but it does not independently build every binding, platform
backend, fixture, or release-only static archive.

Use explicit commands for broader scopes:

```bash
# Product feedback loop
cargo check -p perry
cargo clippy -p perry --bins

# Every host-compatible workspace member (Bash)
mapfile -t excluded < <(python3 scripts/check/workspace_architecture.py \
  --print-excluded-scope host-compatible)
cargo_args=(--workspace)
for package in "${excluded[@]}"; do cargo_args+=(--exclude "$package"); done
cargo check "${cargo_args[@]}"
cargo clippy "${cargo_args[@]}"

# Inspect or validate the workspace architecture
python3 scripts/check/workspace_architecture.py --check --print-summary
python3 scripts/check/workspace_architecture.py --markdown
python3 scripts/check/workspace_architecture.py --json
```

`workspace-architecture.json` is the single source for Linux host exclusions;
the Clippy, test, and coverage scopes consume it instead of copying platform
lists. Cross-platform UI adapters remain in their target-specific CI and
release matrices; changing `default-members` does not remove that coverage.

## Inventory and baseline

The audit joins `cargo metadata` with the reviewed policy. Its JSON and Markdown
views reproduce each crate's category, decision, purpose, source path, Rust LOC,
production dependencies, internal consumers, default membership, and workspace
lint inheritance. LOC is reported live and is deliberately not committed.

`workspace-architecture.json` schema 2 records the exact default dependency
closure and the `perry` CLI closure. Migrating schema 1 means deleting its
`baseline.workspace_members` and `baseline.decision_counts` fields while
retaining both closure arrays. Workspace membership and crate classifications
are already derived by joining Cargo metadata with the explicit crate policy,
so aggregate member and decision counts are not stored a second time.
Removing an unrelated member requires its actual workspace and classification
edits; it does not require editing aggregate counts. A removal that changes
either dependency closure still requires reviewing and updating that exact
structural baseline.

## Adding or removing a crate

A crate change must update all of the following in the same pull request:

1. explicit workspace membership;
2. `workspace-architecture.json` classification and decision;
3. shared workspace dependencies, when applicable;
4. CI/release selection for its category;
5. contributor or user documentation;
6. tests at the crate's external interface.

Run the architecture audit before requesting review. CI rejects implicit or
unclassified workspace members, unexpected default members, missing workspace
lints, and new binding-to-runtime production edges.
