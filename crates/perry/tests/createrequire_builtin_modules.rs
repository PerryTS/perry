//! Regression test: `createRequire(...)(spec)` must resolve every implemented
//! Node built-in module, not just a subset.
//!
//! `tls` (and `dgram`/`domain`/`vm`/`repl`/`sqlite`/`inspector`) are fully
//! implemented native modules (runtime registry buckets + dispatch + exports),
//! but they were missing from the `supported_require_builtin` allowlist in
//! `module_require.rs`, so `require('tls')` via `createRequire` was rejected with
//! `ERR_PERRY_UNSUPPORTED_CREATE_REQUIRE` ("package/file require('tls') is not
//! supported"). This blocked `claude-code --help`: the bundled follow-redirects
//! module does `const tls = require('tls')` through a `createRequire` bridge.

#[path = "support/program.rs"]
mod program;
use program::compile_and_run;

/// #6651 family regression guard, fixture side: every entry of
/// `module.builtinModules` (the runtime's `MODULE_BUILTIN_MODULES`, which the
/// dynamic allowlists now derive from) must resolve through BOTH
/// `createRequire(...)`'s `require` and `process.getBuiltinModule`, in every
/// spelling Node accepts — and must keep failing in the spellings Node
/// rejects (bare scheme-only names) or Perry does not implement (`_`-prefixed
/// legacy internals, whose error must still name the module).
#[test]
fn createrequire_and_get_builtin_module_reach_every_builtin_modules_entry() {
    let dir = tempfile::tempdir().expect("tempdir");
    let stdout = compile_and_run(
        dir.path(),
        &[],
        r#"
import { createRequire } from "node:module";
const require = createRequire(import.meta.url);
const failures: string[] = [];
const resolvable = (t: string) => t === "object" || t === "function";
let checked = 0;
const moduleNs = require("node:module");
const builtins = moduleNs.builtinModules;
for (const entry of builtins) {
  if (entry.startsWith("_")) {
    // Unimplemented legacy internals: must throw, naming the module.
    try {
      require(entry);
      failures.push(entry + ": internal resolved");
    } catch (e: any) {
      if (!String(e && e.message).includes(entry)) failures.push(entry + ": error hides module name");
    }
    if (process.getBuiltinModule(entry) !== undefined) failures.push(entry + ": gbm resolved internal");
    continue;
  }
  const bare = entry.startsWith("node:") ? entry.slice(5) : entry;
  const spellings = entry.startsWith("node:") ? [entry] : [entry, "node:" + entry];
  for (const s of spellings) {
    checked++;
    try {
      if (!resolvable(typeof require(s))) failures.push(s + ": require gave non-namespace");
    } catch (e: any) {
      failures.push(s + ": require threw " + (e && e.code));
    }
    if (!resolvable(typeof process.getBuiltinModule(s))) failures.push(s + ": gbm gave non-namespace");
  }
  if (entry.startsWith("node:")) {
    // Scheme-only builtin: the bare spelling is an npm name (Node parity).
    try {
      require(bare);
      failures.push(bare + ": scheme-only resolved bare");
    } catch (e: any) {
      if (!String(e && e.message).includes(bare)) failures.push(bare + ": error hides module name");
    }
    if (process.getBuiltinModule(bare) !== undefined) failures.push(bare + ": gbm resolved bare scheme-only");
  }
}
console.log("checked enough:", checked >= 100);
console.log("failures:", JSON.stringify(failures));
"#,
    );
    assert_eq!(stdout, "checked enough: true\nfailures: []\n");
}
