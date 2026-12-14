- **Pre-push hook on every branch.** `.githooks/pre-push` now checks every
  push, not only pushes to `main` and release tags: `rustfmt` over the changed
  `.rs` files and `cargo clippy` over the crates they touch. Turn it on with
  `git config core.hooksPath .githooks`.
