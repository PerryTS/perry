- **Faster incremental `perry-dev` builds of the runtime.** The `perry-dev`
  profile compiles `perry-runtime` with 256 codegen units instead of 16, so an
  edit to one runtime module rebuilds the archives in about 24 s instead of
  34 s on Apple silicon. Compiled programs run at the same speed.
