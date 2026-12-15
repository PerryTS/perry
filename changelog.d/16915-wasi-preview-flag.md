### Added

- `--wasi-preview <1|2>` selects the preview for `--target wasi`: `2` (the default) is the WASI 0.2 component as before, and `--target wasi --wasi-preview 1` builds exactly what `--target wasip1` builds, byte for byte. Any other value is refused by the argument parser, which lists `1` and `2`. `perry lock` takes the flag too, so its archive set can match the build.

### Deprecated

- `--target wasip1` still works and goes away in the next release; it prints one warning on stderr naming `--target wasi --wasi-preview 1`; with `--wasi-preview 2` it is refused. The triples `wasm32-wasip1` and `wasm32-wasip2` and the spelling `wasip2` keep working without a warning, and a triple that contradicts `--wasi-preview` is refused.

### Fixed

- `--wasi-preview` with a target that is not `wasi` (`web` included) or with no target is an error that names the flag, in the style of `--brotli`.
- A build without `target-wasi` no longer fails `-D warnings` on an unused variable in the static-seed link step.
