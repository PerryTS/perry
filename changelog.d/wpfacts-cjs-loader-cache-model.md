- **Whole-program facts model perry's CommonJS loader cache as the runtime keeps it.**
  The program's `require.cache` record (a null-prototype object with exactly
  its declared keys) no longer carries a class `constructor`, so a linked
  module's `module.parent` and every read of the cache under a computed key
  stay precise and the cache stays stable. Every computed `require` now reads
  one shared node for the cache, its records' `exports` and the
  `require.extensions` handlers, and the record the runtime makes for a file it
  loads itself (a `.json`, a text module, an addon) is one token, as the runtime
  makes it at one site. On the Storage rung r02 the solve does 14.6% less work.
