# Crate policy

When code deserves a crate of its own, and what to change when you add or remove one. Read it before
you move code across a crate boundary.

A crate is not a way to sort source files: each one costs work in the dependency graph, CI and
releases. Use a module, unless at least one of these is true:

- it produces an artifact that something else uses alone;
- it is a code generation or platform target that can be chosen;
- it keeps a platform toolchain or a large optional dependency away from the rest;
- it is a stable interface between independent parts;
- it is a tool, fixture or test harness that is started alone;
- leaving it out saves compiling or linking its code, and you measured that.

Size is no reason, and neither is a future use. A good test: imagine the crate gone. If its code
would move into one other crate, it should be there already. If the difficulty would spread over
several crates, it earns its place.

## The register

`workspace-architecture.json` has an entry for each crate, and CI refuses a crate without one:

| Field | Meaning |
|---|---|
| `category` | One of the categories below |
| `decision` | `keep`; `merge` into its one natural owner; `externalize`, for an integration with releases of its own; `remove`, when nothing supported uses it; `review`, when the evidence is missing. It is a direction, not permission to delete |
| `what` | One sentence: what it is and why it is a crate |
| `platforms` | What really works on each platform. A stub that returns nothing is missing, not supported |
| `migration` | For bindings: see [the rules for bindings](../native-libraries/governance.md) |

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

```bash
python3 scripts/check/workspace_architecture.py --markdown               # the table of all crates
python3 scripts/check/workspace_architecture.py --check --print-summary  # what CI checks
```

The file also has the exact list of crates that `perry` and the default build depend on. When your
change alters one of them, the check fails until you have reviewed it and updated the list. It also
says which crates a Linux machine cannot build; to check all that your machine can (in Bash):

```bash
mapfile -t excluded < <(python3 scripts/check/workspace_architecture.py \
  --print-excluded-scope host-compatible)
cargo_args=(--workspace)
for package in "${excluded[@]}"; do cargo_args+=(--exclude "$package"); done
cargo check "${cargo_args[@]}"
```

## Dependencies

- A binding uses `perry-ffi`, and never depends on `perry-runtime` in production. Its tests may turn
  on `perry-ffi/runtime-link`, which brings the runtime's symbols.
- Each function of the runtime or the stdlib has one implementation in production.
- A dependency that several crates use is declared once, in the workspace.
- `perry` itself does not link the runtime.
- A new event loop or a dependency that brings Tokio is refused.

## Adding or removing a crate

Change all of these in one pull request:

1. the list of members in `Cargo.toml`, and shared dependencies;
2. its entry in `workspace-architecture.json`;
3. what CI and the release build for its category;
4. the documentation that names it;
5. tests at its public interface.

## Duplicate native exports

Two crates that export the same unmangled symbol can break the link of some feature combination.
`scripts/check/native_export_collisions.py` finds them in the sources of `perry-runtime`,
`perry-stdlib`, `perry-ffi` and every `perry-ext-*` crate, with their export macros expanded:

```bash
python3 scripts/check/native_export_collisions.py                              # the gate
python3 scripts/check/native_export_collisions.py --no-raise-vs origin/main    # nothing new may be recorded
python3 scripts/check/native_export_collisions.py --inventory                  # print the known ones
```

The known duplicates are recorded in `scripts/check/baselines/native_export_collisions.json` with
their source paths. They are alternatives, never linked together: a `bundled-*` feature of
`perry-stdlib` beside an external binding, or a runtime stub beside the real provider. Do not delete
one side without tests for the builds that use it. When you do remove a duplicate, remove its record
too, or the gate fails.

The script reads sources only. It does not see UI crates, symbols from procedural macros or
assembly, or code that a build script generates.
