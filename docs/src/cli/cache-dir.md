# Cache directory

Perry keeps the results of a compile, so that the next one is faster. This page is for people who
want to move, keep or clear them, for example in CI. The default place is
`node_modules/.cache/perry` in the project.

```bash
perry cache info      # where it is and how large
perry cache clean     # delete it
perry compile main.ts --no-cache     # do not use it once
```

## Another place

The first one that is set wins:

| Where | Example |
|---|---|
| Flag | `--cache-dir /var/cache/perry` |
| Variable | `PERRY_CACHE_DIR=/var/cache/perry` |
| `perry.toml` | `cacheDir = "/var/cache/perry"` under `[perry]` |
| `package.json` | `"perry": { "cacheDir": ".cache/perry" }` |

A relative path begins at the project directory. If Perry cannot write there, it compiles without a
cache.

## What to know

- A change of a file, a flag or a `PERRY_*` variable that matters compiles the affected modules
  again. You never have to clear the cache for that.
- In CI, save the directory between two runs.
- Do not share the directory between computers with different processors if you compile with
  `--march native`. The program could crash.
- Perry also keeps the result of its analysis of the whole program. It uses that result again only if
  nothing that the analysis reads has changed. If you change code, Perry analyses the program again.
- The store of LLVM and analysis results holds at most 2 GiB for each target.
  `PERRY_UNIT_CACHE_MAX_MB` changes that.
- Perry keeps the digests of its own runtime libraries, and the names that a link needs from them,
  for all projects in the user's cache folder (`PERRY_LIB_CACHE_DIR` changes that). It reads a
  library again when the file has changed in any way, and always with `--no-cache`. `perry cache
  clean` does not delete them.
- The directory also has `audit.json`, the list of [functions that each package
  calls](security.md#sbom), and `assets.json`, the list of [embedded files](embedding.md).
