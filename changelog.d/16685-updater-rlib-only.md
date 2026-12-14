- **Faster clean release builds.** `perry-updater` no longer builds an unused
  static archive. The `staticlib` crate type kept `perry-stdlib` waiting for the
  whole updater build; without it the stdlib builds alongside the runtime, and a
  clean release build of the compiler and runtime archives drops from about
  260 s to 213 s on Apple silicon.
