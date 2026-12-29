13 environment variables that did the same as an option of `perry compile` are gone; Perry ignores them. Use the option:

- `PERRY_PROGRAM_FACTS=0`: `--facts off`
- `PERRY_FACTS_STOP_AT_UNKNOWN`: `--facts dev --facts-stop-at`
- `PERRY_FACTS_UNKNOWN_SEEDS`: `--facts dev --facts-list-unknown`
- `PERRY_SOURCE_ROOT`: `--source-root`
- `PERRY_SOURCE_ROOT_TARGET`: `--source-root-target`
- `PERRY_FUNCTION_SOURCE`: `--function-source`
- `PERRY_FP_CONTRACT`: `--fp-contract`
- `PERRY_FAST_MATH`: `--fast-math`
- `PERRY_DEBUG_SYMBOLS`: `--debug-symbols`
- `PERRY_OPT_REPORT`: `--opt-report`
- `PERRY_SKIP_CODEGEN`: `--no-codegen`
- `PERRY_ALLOW_COMPUTED_PROTO_WRITES`: `--allow-computed-proto-writes`
- `PERRY_ALLOW_COMPUTED_BUILTIN_WRITES`: `--allow-computed-builtin-writes`

`perry run` and `perry dev` do not have these options.

The programs that Perry builds and runs at build time, for `precompile` and for macros, get `--fast-math`, `--fp-contract`, `--function-source`, `--facts off` and the two `--allow-computed-*` options of the build. `precompile` no longer runs the `perry.codegen` commands a second time.
