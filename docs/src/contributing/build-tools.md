# Faster builds

Tools that make repeated builds of Perry faster or smaller. Read [Building from source](building.md)
first; plain `cargo` commands work without any of this.

| Your case | Use |
|---|---|
| You edit and test in one checkout | `scripts/dev_build.sh` |
| You make short-lived worktrees | `scripts/dev_build.sh clone` on macOS, or `cargo_cached.sh` |
| A production build | `make build-prod` |
| A Linux machine that builds all day for many agents | [ZFS storage](#storage-for-a-build-machine) |

## The daily round

`scripts/dev_build.sh` always passes the same packages, features and environment, so no command
throws away what another one built.

```bash
scripts/dev_build.sh clone ../built-worktree   # first, in a new worktree
scripts/dev_build.sh                           # perry, the archives, their sidecars
scripts/dev_build.sh test perry-ext-http       # the unit tests of one crate
scripts/dev_build.sh instr                     # the archives with GC diagnostics
scripts/dev_build.sh clean                     # at every pause: keeps the current build only
```

- **Each build first deletes what the last three builds did not use.** Every change of features or
  dependencies leaves another copy of a crate in `target/perry-dev`, and Cargo deletes none. What a
  build used in the last hour stays, and nothing goes while another Cargo command runs.
  `scripts/build/dev_prune.py` does it, and only in the `target/` of its own checkout. A plain
  `cargo build` does not delete anything.
- **The stdlib archive holds the HTTP, net, WebSocket, zlib and bcrypt bindings.** You need no `-p`
  or feature for them.
- **Other bindings, such as `better-sqlite3`, `argon2` or `sharp`, have an archive of their own**,
  which must be built together with the stdlib. Built alone, it brings a second copy of `perry-ffi`,
  and programs fail with `Invalid native property owner`. Build it once; the script then keeps it up
  to date:

  ```bash
  cargo build -p perry -p perry-runtime-static \
    -p perry-stdlib-static -p perry-ext-better-sqlite3
  ```

- **One edit rebuilds more than its crate.** Some build scripts read the sources of every crate that
  is linked with the runtime, so a change there also builds the runtime and the compiler. The script
  skips a crate when all the files it read have the same content. On Windows it does not.
- **Start with `clone`, and run `clean` at every pause**: before you wait for CI or a review, and when
  you finish. A clone builds as fast as any other way, and `clean` deletes the incremental cache, which
  is more than half of a built worktree. The next edit of a crate is slow once. `clean` deletes
  nothing while another build runs or a program from the worktree is open.
- **The incremental cache grows with each test build and each change of features.**
  `scripts/dev_build.sh --no-incremental` builds without it, for a worktree that builds a tree once,
  such as a pull request you check. Do not use it where you edit. The worktree remembers the choice;
  `--no-incremental clean` or `--incremental clean` changes it. Never set `CARGO_INCREMENTAL`
  yourself, except to `0` for a plain `cargo` command in a worktree without the cache.
- **`clone` copies no data**, because it uses the file system of macOS. Both worktrees must read the
  same Cargo configuration. A worktree inside another checkout also reads the configuration of that
  one, so it shares nothing with one that is outside.
- **`instr` must run again** after a build that changes an archive, which deletes the old ones.

`scripts/build/cargo_timing_summary.py` prints the slowest crates after a build with `--timings`.

## A compiler cache for short-lived worktrees

Install `sccache`, and put this in front of a Cargo command:

```bash
./scripts/build/cargo_cached.sh check -p perry
```

It keeps compiled crates outside the repository, 12 GB at most (`SCCACHE_DIR`,
`SCCACHE_CACHE_SIZE`). It turns the incremental cache off, so in a checkout that you keep, plain
`cargo` is faster.

## The make targets

| Command | What it does |
|---|---|
| `make build-prod` | A `prod` build through [Mr Boxington](https://mr-boxington.jdx.dev/) (`mbx`), which shares compiled crates between checkouts. Run `make mbx-deps` once before |
| `make build-dev` | A debug build with [Blaze](https://github.com/indexable-inc/blaze), an experimental faster compiler |

`make build-dev` downloads a pinned Blaze, checks it, and uses the compiler that fits it, which is
not the one of `rust-toolchain.toml`. It runs on Linux with glibc and on Apple Silicon. Not every
crate builds with it; it falls back to Cargo. Change its flags with `PERRY_DEV_RUSTFLAGS`, and keep
`-C force-unwind-tables=yes` in them.

On Linux, `mbx` links with a pinned `mold`, set in `.mbx.toml`; install `clang` for it.
`MBX_LINKER=system` uses the normal linker. Leave `share_workspace_root` off, or panics show paths
of another checkout.

## Storage for a build machine

`make build-agent` is `make build-dev` for a Linux machine that builds all the time. It first checks
that the cache and the targets are on a ZFS dataset that is compressed, has a quota and has no
deduplication, and stops if not. An administrator creates the dataset in an existing pool:

```bash
sudo zfs create -o mountpoint=/srv/perry-builds -o compression=lz4 \
  -o dedup=off -o quota=200G tank/perry-builds
sudo install -d -o "$(id -un)" -g "$(id -gn)" \
  /srv/perry-builds/mbx /srv/perry-builds/targets
export MBX_CACHE_DIR=/srv/perry-builds/mbx
export MBX_TARGET_ROOT=/srv/perry-builds/targets
make mbx-deps
make build-agent
```

- `zstd` works too. Keep both directories in one dataset, so that files can be cloned between them.
- Leave `CARGO_TARGET_DIR` and `CARGO_BUILD_BUILD_DIR` unset: `mbx` places the targets.
- Set the size of the cache below the quota with `mbx settings set gc.max_total_size 150GiB`, and
  see what would be deleted with `mbx gc --dry-run`.
- The check reads the properties of the dataset. It does not prove that your kernel clones blocks:
  see `zpool get feature@block_cloning tank` and `/sys/module/zfs/parameters/zfs_bclone_enabled`.
