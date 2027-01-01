# libmimalloc-sys 0.1.49

This is the crates.io `libmimalloc-sys` 0.1.49 archive, SHA-256
`6a45a52f43e1c16f667ccfe4dd8c85b7f7c204fd5e3bf46c5b0db9a5c3c0b8e9`
(mimalloc_rust commit `abcd2be6171e89190f8087fcaccf001d8bd5bc96`, see
`.cargo_vcs_info.json`), with the mimalloc v3 C sources it builds by default. Licensed
MIT (`LICENSE.txt`, `c_src/mimalloc/v3/LICENSE`). Omitted: the upstream Cargo.lock (Perry
resolves the dependency in its workspace lock) and `c_src/mimalloc/v2` (the `v2` feature,
which Perry never enables; enabling it fails the build for the missing sources). The
workspace `Cargo.toml` routes every `libmimalloc-sys` dependency of the graph here through
`[patch.crates-io]`; the `mimalloc` crate itself still comes from crates.io.

## The changes

`c_src/mimalloc/v3/include/mimalloc/prim.h`, marked `Perry:`: on Apple (arm64, x86_64),
mimalloc keeps each thread's default and cached theap pointers in two TSD keys that this
copy creates with `pthread_key_create` (`MI_TLS_MODEL_DYNAMIC_PTHREADS`, upstream's model
on OpenBSD) instead of the fixed TSD slots 108 and 109. The fast path reads the key's TSD
entry directly (`mi_prim_tls_slot(key)`, new `MI_TLS_MODEL_DYNAMIC_PTHREADS_DIRECT`), so it
costs one load of the key over the fixed slot.

Why: a TSD slot is per thread but shared by every image of the process, and every Perry
runtime copy (an executable, an agent dylib or framework, a staticlib in a native host)
links its own mimalloc. With the fixed slots, the copy that initialized second wrote its
main theap into slot 108 of the thread that loaded it; the first copy then allocated from
a heap its own page map does not own, and its `mi_realloc` of such a block copied no bytes
(Feather: a host runtime aborted with "ShapeId space exhausted" after a Perry agent
framework was dlopen'ed on its main thread). Other platforms already keep the theap per
copy: a C thread-local per image (Linux, Android, BSDs) or a `TlsAlloc` slot (Windows).

`build.rs`, marked `Perry:`: the script also prints `rerun-if-changed` for the C sources it
compiles and for itself. `cc` prints `rerun-if-env-changed` lines, after which cargo reran the
script only when those variables changed, so an edit of the vendored sources was not rebuilt.

The regression test is `crates/perry-runtime/src/alloc_tls_tests.rs` (Apple only).

`build.rs`, marked `Perry:`: `MI_DEFAULT_ARENA_RESERVE` is 64 MiB (`65536` KiB) instead of
upstream's 1 GiB on 64-bit. An arena's bitmaps are sized for its whole reservation and written
when it is created, on the process's first allocation; at 1 GiB that was 47 of the ~115 page
faults mimalloc costs a Perry program's startup. A compile-time default is in effect before
that first allocation (a `mi_option_set` can come after it and then silently changes nothing,
#6882), and it is only a default: `MIMALLOC_ARENA_RESERVE` in the environment still wins. Later
arenas scale up as upstream's do (x2 every 8 arenas) and a large request gets an arena that
fits it. The test is `crates/perry-runtime/src/alloc_arena_tests.rs` (64-bit mimalloc builds):
it reads back the size of the first arena mimalloc actually created. The test calls two internal
mimalloc symbols, `mi_arena_from_index` (`arena.c`) and `_mi_subproc_main` (`init.c`): an
update of the vendored sources must keep them or change the test with it.
`c_src/mimalloc/v3/include/mimalloc/internal.h` gives both accessors C linkage
so the same test links when MSVC compiles the allocator as C++.

`src/arena.c`, `src/theap.c`, `include/mimalloc.h` and `src/extended.rs`, marked `Perry:`:
`mi_collect` is also available as its two halves, `mi_collect_thread` (the calling thread's own
pages) and `mi_arenas_purge` (free slices back to the OS, from any thread, in bounded portions), so
that the kernel's work is done beside the program (`crates/perry-runtime/src/gc/give_back.rs`).
A purge that nobody forced, which upstream runs over whole arenas inside an allocation or a free,
gives back one range (at most 64 slices) and is due again a hundredth of the purge delay later.
