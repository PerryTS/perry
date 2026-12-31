# Built-in Bindings

The parts of Node.js and of Perry that are linked only when a program needs them live in
`crates/perry-ext-*`. This page is for people who work on Perry: when such a crate is right. To use a
binding, see [Native bindings](overview.md).

## When to add one

To support a package, try in this order:

1. Compile the source of the package.
2. If a Node.js or Web API is missing, add it to the runtime. Other packages need it too.
3. If the package has a Node-API addon, [run the addon](../packages/native-addons.md).
4. If it has another native part, make a binding in a repository of its own, with
   [`perry.nativeLibrary`](manifest-v1.md).
5. Only an API that many programs share belongs into Perry itself.

A proposal for a new crate says which native part it covers, why the source cannot be compiled, who
looks after it, what it adds to the build and to programs, how much of the package it covers, and
when it can go again. That a Rust version is easy to write is no reason.

## The crates

The decision for each crate stands in `workspace-architecture.json`, and the names of the modules in
`crates/perry/well_known_bindings.toml`. `python3 scripts/check/binding_governance.py --table` makes this
table from both, and CI compares it.

<!-- BEGIN GENERATED BINDING GOVERNANCE -->
| Crate | Package mapping(s) | Category | Migration target | Current status |
|---|---|---|---|---|
| `perry-ext-bun` | `perry/bun-transpiler` | Runtime API | Keep near core; consolidate when practical | Bundled; retained |
| `perry-ext-http` | `http`<br>`http2`<br>`https` | Runtime API | Keep near core; consolidate when practical | Bundled; retained |
| `perry-ext-net` | `net` | Runtime API | Keep near core; consolidate when practical | Bundled; retained |
| `perry-ext-ws` | `perry/websocket` | Runtime API | Keep near core; consolidate when practical | Bundled; retained |
| `perry-ext-zlib` | `zlib` | Runtime API | Keep near core; consolidate when practical | Bundled; retained |
<!-- END GENERATED BINDING GOVERNANCE -->
