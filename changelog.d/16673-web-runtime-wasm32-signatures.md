### Fixed

- `--target web-runtime`: programs that call a member of an imported namespace object, or use `perry/updater`, link again instead of failing with a wasm function signature mismatch.
