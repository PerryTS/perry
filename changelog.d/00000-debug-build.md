**`perry compile --debug` compiles as fast as possible.** Generated code is not optimized (LLVM `-O0`), so the
program runs slower; it behaves as in a normal build. Also `PERRY_DEBUG_BUILD=1` or `debug = true` in perry.toml
`[build]`. An explicit `PERRY_LL_OPT_LEVEL` still wins. `perry dev` builds this way. `--debug-symbols` is unrelated and
unchanged.
