//! CASCADE16 rule REQRES: the `resolve` member of a `require` function and
//! its `paths` member are the closures `make_require` (perry-runtime
//! `module_require.rs`) installs, declared at their bodies: a string check
//! on the request, then a string (`resolve`) or `null` / a fresh array of
//! strings (`resolve.paths`), or a runtime Error thrown. Neither reads
//! `this`. pino's `createRequire(context).resolve(origin)` was the call of an
//! undeclared native: its receiver, the `require` function, escaped.

use super::*;

fn stop_blocks(src: &str) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    crate::topstop::take_captured()
}

/// pino `lib/transport.js` fixTarget: a `require` per caller file, its
/// `resolve` called on it under a catch.
const PINO: &str = "import { createRequire } from \"node:module\";\n\
function fix(callers: string[], origin: string): any {\n\
  let target: any;\n\
  for (const filePath of callers) {\n\
    try { target = createRequire(filePath).resolve(origin); break; } catch (err) { continue; }\n\
  }\n\
  return target;\n\
}\n\
console.log(fix([\"/app/a.js\", \"/app/b.js\"], \"node:path\"));\n";

/// No unknown value: the call runs the declaration, the receiver stays.
#[test]
fn create_require_resolve_call_creates_no_unknown_value() {
    let stops = stop_blocks(PINO);
    assert!(stops.is_empty(), "{stops:#?}");
}

/// `resolve.paths` is the declared closure too: its result is `null` or an
/// array of strings, read and called without an unknown value.
#[test]
fn resolve_paths_is_the_declared_closure() {
    let stops = stop_blocks(
        "import { createRequire } from \"node:module\";\n\
         const req: any = createRequire(\"/app/main.js\");\n\
         const ps: any = req.resolve.paths(\"x\");\n\
         console.log(typeof req.resolve, ps === null ? -1 : ps.length, ps === null ? \"\" : ps[0]);\n",
    );
    assert!(stops.is_empty(), "{stops:#?}");
}
