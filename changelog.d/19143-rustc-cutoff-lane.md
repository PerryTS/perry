Build: `scripts/build/rustc_cutoff.py` can be used as `RUSTC_WRAPPER` for
`cargo build --profile lane`. It skips recompiling a workspace crate whose
inputs are unchanged, does nothing for other profiles or when `CI` is set,
and keeps only results of builds that finished.
