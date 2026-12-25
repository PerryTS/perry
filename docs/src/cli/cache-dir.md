# Cache directory

Where Perry writes its on-disk caches for a project. Defaults to
`<project-root>/node_modules/.cache/perry`, the find-cache-dir convention
used by babel-loader, eslint, and most of the JS toolchain.

Everything Perry caches lands directly under this directory: per-module
object files (`objects/<target>/`), finished LLVM units by the content of
their IR (`ir-objects/<target>/`, at most 2 GiB per target, or
`PERRY_UNIT_CACHE_MAX_MB` megabytes, least recently used first out), the build-cache manifest (`build/`),
the link-cache manifest (`link/`), the behavioral SBOM (`audit.json`),
sandbox-exec profiles (`buildrs-<pkg>.sandbox`), and HIR miss dumps
(`debug/`) when `PERRY_CACHE_DEBUG_HIR=1`.

The object and build caches key on the `PERRY_*` switches the compiler
reads, so changing one (including setting it to `0`) rebuilds instead of
reusing cached results.

A module's object also depends on what its lowering asked about the whole
program: the layout plan, the class layouts, the prototype census, the
shadow writes and the program facts. Those questions and hashes of their answers are kept beside
the object (`<key>.reads`, the four most recently used sets per module), and the
object is reused when this build gives the same answers.
In a debug build a layout word that only moved is the same answer, because
the object names the word instead of holding its number.
`PERRY_CHECK_KEY_SLICE=1` is a diagnostic: it lowers every such module
anyway and fails the build if its LLVM units differ from the stored ones.

An edit can change what a module's cached object is keyed on without
changing the code the module compiles to. `ir-objects` covers that case:
the module is lowered again, and LLVM is skipped for every unit whose IR
is unchanged. `--no-cache` and `PERRY_NO_CACHE=1` turn it off with the
other caches. `PERRY_CHECK_UNIT_CACHE=1` is a diagnostic: it compiles
every unit anyway and fails the build if an object differs from the
stored one.

## Four ways to set it

Precedence, highest to lowest: CLI flag, then `PERRY_CACHE_DIR`, then
`perry.toml`, then `package.json`. So `perry.toml` overrides `package.json`,
and the env var and CLI flag override `perry.toml`:

```
# 1. Per-build CLI flag (wins over everything)
perry compile --cache-dir /var/cache/perry myapp.ts

# 2. Per-shell environment
PERRY_CACHE_DIR=/var/cache/perry perry compile myapp.ts

# 3. Per-project perry.toml, alongside the other [perry] settings
[perry]
cacheDir = "/var/cache/perry"

# 4. Per-project package.json (most common)
{
  "perry": {
    "cacheDir": ".perry-cache"
  }
}
```

A relative path resolves against the project root, so two projects that
both set `cacheDir = ".cache"` keep separate caches. An absolute path is
used as-is.

## Notes

- The directory is created automatically on the first build. If it can't
  be created (read-only root, permission error), Perry silently degrades
  to a no-op cache for that run rather than failing the build.
- The cache directory must be writable for caching to take effect.
- The default `node_modules/.cache/perry` rides along with the
  already-ignored `node_modules/`, so nothing new lands in `git status`.
- Older Perry versions wrote to `<project-root>/.perry-cache/`. That
  directory is now stale and can be deleted; Perry no longer reads or
  writes it. Run `perry cache clean` to wipe the current cache.
- An explicit `--cache-dir` is useful for CI caches (point it at a path
  your CI restores between runs), shared build farms (a fast local SSD
  instead of an NFS-mounted project root), and read-only project roots
  (relocate the cache to a writable scratch dir).

By default the cached objects target the triple's fixed CPU baseline
(`x86-64-v3` on x86-64), so they do not depend on the machine that built
them. Objects built with the explicit `--march native` opt-in bake in that
machine's instruction set: never share such a cache directory across
machines with different CPUs (rsync, NFS, a Docker bind-mount), or the
result can crash with `SIGILL`.
