- **`perry compile` from a `perry-dev` build uses about 0.3 s less CPU per
  program.** The build-stamp scan of the runtime archive uses `memchr::memmem`
  instead of a byte loop, and `perry-dev` builds `sha2` and `memchr` at
  `opt-level = 3` for the link-cache hashes.
