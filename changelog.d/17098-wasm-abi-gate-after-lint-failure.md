The `lint` job's runtime ABI step (`runtime_abi_check.py --check-native` and
`--check-wasm-abi`) now runs after an earlier lint step fails, like the audits
around it, so a stale `crates/perry-codegen/src/wasm32/runtime_abi.tsv` is
reported instead of skipped. The table is regenerated (`js_register_foreach_handlers`,
`js_string_value_of`).
