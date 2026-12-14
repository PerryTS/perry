- **Tree formatted.** `cargo fmt --all` over the workspace, which `main` had
  drifted from; the generated chain image is kept out of rustfmt because its
  freshness test compares it byte for byte.
