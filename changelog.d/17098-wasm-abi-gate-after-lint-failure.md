The `lint` job's runtime ABI step (`runtime_abi_check.py --check-native` and
`--check-wasm-abi`) and its buffer layout gate now run after an earlier lint
step fails, like the audits around them, so a stale
`crates/perry-codegen/src/wasm32/runtime_abi.tsv` is reported instead of
skipped. The table is regenerated from the current runtime signatures.
