- **npm installs on Windows find their libraries again.** `perry compile` from
  `@perryts/perry` on Windows failed with "Could not find perry_runtime.lib"
  although the package ships `lib/perry_runtime.lib.zst`: a Windows host always
  resolves to a target triple, and that search never looked in the package's
  `lib/` directory. `--target macos` on an Apple silicon Mac had the same gap
  (#14960).
