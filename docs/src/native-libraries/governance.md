# Built-in Bindings

Perry's own versions of npm packages live in `crates/perry-ext-*`. This page is for people who work
on Perry: when such a crate is right, and how to keep one up to date. To use a binding, see
[Native bindings](overview.md).

## When to add one

To support a package, try in this order:

1. Compile the source of the package.
2. If a Node.js or Web API is missing, add it to the runtime. Other packages need it too.
3. If the package has a real native part, make a binding in a repository of its own, with
   [`perry.nativeLibrary`](manifest-v1.md).
4. Only an API that many programs share belongs into Perry itself.

A proposal for a new crate says which native part it covers, why the source cannot be compiled, who
looks after it, what it adds to the build and to programs, how much of the package it covers, and
when it can go again. That a Rust version is easy to write is no reason.

Remove a crate that stands in for a package only when a current version of the package compiles, has
tests, and the change has a note for users. Until then its removal breaks programs.

## The crates

The decision for each crate stands in `workspace-architecture.json`, and the names of the packages in
`crates/perry/well_known_bindings.toml`. `python3 scripts/check/binding_governance.py --table` makes this
table from both, and CI compares it.

<!-- BEGIN GENERATED BINDING GOVERNANCE -->
| Crate | Package mapping(s) | Category | Migration target | Current status |
|---|---|---|---|---|
| `perry-ext-ads` | `perry/ads` | Obsolete integration | Remove after compatibility review | Bundled; removal pending |
| `perry-ext-argon2` | `argon2` | External integration | Move to an external native package | Bundled; migration pending |
| `perry-ext-bcrypt` | `bcrypt` | External integration | Move to an external native package | Bundled; migration pending |
| `perry-ext-better-sqlite3` | `better-sqlite3` | External integration | Move to an external native package | Bundled; migration pending |
| `perry-ext-bun` | `perry/bun-transpiler` | Runtime API | Keep near core; consolidate when practical | Bundled; retained |
| `perry-ext-http` | `http`<br>`http2`<br>`https` | Runtime API | Keep near core; consolidate when practical | Bundled; retained |
| `perry-ext-net` | `net` | Runtime API | Keep near core; consolidate when practical | Bundled; retained |
| `perry-ext-parcel-watcher` | `@parcel/watcher`<br>`@parcel/watcher-darwin-arm64`<br>`@parcel/watcher-darwin-x64`<br>`@parcel/watcher-linux-arm64-glibc`<br>`@parcel/watcher-linux-arm64-musl`<br>`@parcel/watcher-linux-x64-glibc`<br>`@parcel/watcher-linux-x64-musl`<br>`@parcel/watcher-win32-arm64`<br>`@parcel/watcher-win32-x64` | External integration | Move to an external native package | Bundled; migration pending |
| `perry-ext-pdf` | `@perryts/pdf` | External integration | Move to an external native package | Bundled; migration pending |
| `perry-ext-sharp` | `sharp` | External integration | Move to an external native package | Bundled; migration pending |
| `perry-ext-ws` | `perry/websocket` | Runtime API | Keep near core; consolidate when practical | Bundled; retained |
| `perry-ext-zlib` | `zlib` | Runtime API | Keep near core; consolidate when practical | Bundled; retained |
<!-- END GENERATED BINDING GOVERNANCE -->

## The version a crate follows

Each binding of an npm package in `well_known_bindings.toml` names the version that it copies, with
the hash of its file on npm:

```toml
[bindings.bcrypt.upstream]
version   = "6.0.0"
sha256    = "3b2478cd…"
repo      = "https://github.com/kelektiv/node.bcrypt.js"
ported-at = "6.0.0"
date      = "2026-07-30"
```

`ported-at` is the version that somebody last compared the crate with. It must equal `version`, or CI
and `perry` itself refuse the table. So nobody can raise the version without looking at what changed.
Node.js modules, other names of the same package (`alias-of`) and packages of Perry need no entry.

```bash
node scripts/check/binding_pins.mjs --materialize bcrypt   # get the source, to compare versions
node scripts/check/binding_pins.mjs --set bcrypt 6.0.0     # write version, hash and date
node scripts/check/binding_pins.mjs --check                # what CI runs
node scripts/check/binding_pins.mjs --check --refresh      # also report newer versions
```

Do not edit the version or the hash by hand.

## `compat`

`compat = "full"` in the table says that a binding covers the whole public API of the package and
behaves the same, and that tests show it. Without it, a binding counts as partial, and
`PERRY_REQUIRE_FAITHFUL_BINDINGS=1` refuses it when the package itself is installed.
