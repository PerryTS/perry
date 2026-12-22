//! Rule ASSERT-CALL (`gen::narrow::asserts_of`, `Gen::narrow_asserts`): the
//! statement `f(x)`, `f` a function whose body starts with guards
//! `if (C) throw ..`, narrows the local `x` for the statements after it as
//! `if (C) throw ..` written there would (ECMA-262 10.2.11: the parameter is
//! the argument; 14.14.1 / 10.2.1.4: the throw leaves the call, so the next
//! statement runs only when every `C` was false). The workbench shape:
//! `posix.basename(path)` calls `validateString(path, "path")` and then
//! `path.slice(..)`; an object with `slice` must not reach the read.
use super::*;
use perry_hir::Module;

fn hirs(src: &str) -> Vec<(String, Module)> {
    let path = "a.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "a", &path).expect("lowers");
    vec![(path, hir)]
}

fn facts(src: &str) -> crate::ProgramFacts {
    let h = hirs(src);
    let list: Vec<(String, &Module)> = h.iter().map(|(p, m)| (p.clone(), m)).collect();
    let cfg = FactsConfig {
        unit_io: true,
        ..Default::default()
    };
    crate::compute(&list, &cfg)
}

fn reads(pf: &crate::ProgramFacts, key: &str) -> Vec<String> {
    let mi = pf
        .module_paths
        .iter()
        .position(|p| p == "a.ts")
        .expect("a.ts") as u32;
    let v: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.module == mi && s.key == key && !s.access.is_store())
        .map(|s| format!("{:?}", s.verdict))
        .collect();
    for verdict in &v {
        eprintln!("ASSERTCALL .{key} verdict={verdict}");
    }
    v
}

fn proven(src: &str, key: &str) {
    let pf = facts(src);
    let v = reads(&pf, key);
    assert!(
        !v.is_empty() && v.iter().all(|x| !x.starts_with("No(")),
        "{v:?}\n{}",
        pf.dump_text()
    );
}

fn not_proven(src: &str, key: &str) {
    let pf = facts(src);
    let v = reads(&pf, key);
    assert!(v.iter().any(|x| x.starts_with("No(")), "{v:?}");
}

/// `params[0]` holds a String, an object with `startsWith` and `slice`,
/// and a Number.
const T: &str = r#"
function validateString(value: any, name: string) {
  if (typeof value !== "string") {
    throw new TypeError(name);
  }
}
function validatePair(a: any, b: any) {
  if (typeof a !== "number") throw new TypeError("a");
  if (typeof b !== "string") throw new TypeError("b");
}
function validateReturns(value: any) {
  if (typeof value !== "string") {
    return;
  }
}
async function validateAsync(value: any) {
  if (typeof value !== "string") throw new TypeError("v");
}
function validateLate(value: any, k: number) {
  if (k > 100) return;
  if (typeof value !== "string") throw new TypeError("v");
}
function validateDefault(value: any = "x") {
  if (typeof value !== "string") throw new TypeError("v");
}
function validateCaught(value: any) {
  if (typeof value !== "string") {
    try { throw new TypeError("v"); } catch (e) {}
  }
}
/*DECL*/
function f(...params: any[]) {
  /*BODY*/
  return 0;
}
f(process.argv[2], process.argv[3]);
f({ startsWith: (s: string) => s.length, slice: (a: number) => a }, 1);
f(Number(process.argv.length), 2);
"#;

fn t(decl: &str, body: &str) -> String {
    T.replace("/*DECL*/", decl).replace("/*BODY*/", body)
}

// a1: the call narrows the const it is handed.
#[test]
fn a1_assert_call_narrows_const() {
    proven(
        &t(
            "",
            "const m = params[0]; validateString(m, 'm'); if (m.startsWith('T')) return 1;",
        ),
        "startsWith",
    );
}

// a2: the workbench shape: a parameter, an optional suffix checked first.
#[test]
fn a2_basename_shape_narrows_parameter() {
    proven(
        &t(
            "function base(path: any, suffix?: any) {
  if (suffix !== undefined) { validateString(suffix, 'suffix'); }
  validateString(path, 'path');
  return path.slice(1);
}",
            "base(params[0]); base(params[0], 'x');",
        ),
        "slice",
    );
}

// a3: every leading guard applies; the second guards the second parameter.
#[test]
fn a3_second_guard_second_parameter() {
    proven(
        &t(
            "",
            "const m = params[0]; validatePair(1, m); if (m.startsWith('T')) return 1;",
        ),
        "startsWith",
    );
}

// KEEP c1: a guard that returns completes the call normally.
#[test]
fn c1_guard_returns() {
    not_proven(
        &t(
            "",
            "const m = params[0]; validateReturns(m); if (m.startsWith('T')) return 1;",
        ),
        "startsWith",
    );
}

// KEEP c2: an async callee's throw rejects its promise; the call completes.
#[test]
fn c2_async_callee() {
    not_proven(
        &t(
            "",
            "const m = params[0]; validateAsync(m); if (m.startsWith('T')) return 1;",
        ),
        "startsWith",
    );
}

// KEEP c3: a statement that may return before the guard.
#[test]
fn c3_return_before_guard() {
    not_proven(
        &t(
            "",
            "const m = params[0]; validateLate(m, params[1]); if (m.startsWith('T')) return 1;",
        ),
        "startsWith",
    );
}

// KEEP c4: a defaulted parameter is not the argument value.
#[test]
fn c4_default_parameter() {
    not_proven(
        &t(
            "",
            "const m = params[0]; validateDefault(m); if (m.startsWith('T')) return 1;",
        ),
        "startsWith",
    );
}

// KEEP c5: the local is written after the call.
#[test]
fn c5_written_after_call() {
    not_proven(
        &t(
            "",
            "let m = params[0]; validateString(m, 'm'); m = params[1]; if (m.startsWith('T')) return 1;",
        ),
        "startsWith",
    );
}

// KEEP c6: inside a `try`: the read after it runs after a caught throw too.
#[test]
fn c6_call_inside_try() {
    not_proven(
        &t(
            "",
            "const m = params[0]; try { validateString(m, 'm'); } catch (e) {} if (m.startsWith('T')) return 1;",
        ),
        "startsWith",
    );
}

// KEEP c7: the guarded parameter is another argument.
#[test]
fn c7_other_parameter_guarded() {
    not_proven(
        &t(
            "",
            "const m = params[0]; validateString(params[1], m); if (m.startsWith('T')) return 1;",
        ),
        "startsWith",
    );
}

// KEEP c8: a closure that writes the local runs after the call.
#[test]
fn c8_closure_writes_local() {
    not_proven(
        &t(
            "",
            "let m = params[0]; const w = () => { m = params[1]; }; validateString(m, 'm'); w(); if (m.startsWith('T')) return 1;",
        ),
        "startsWith",
    );
}

// KEEP c9: the guard's branch catches its own throw.
#[test]
fn c9_branch_catches_throw() {
    not_proven(
        &t(
            "",
            "const m = params[0]; validateCaught(m); if (m.startsWith('T')) return 1;",
        ),
        "startsWith",
    );
}

// a4: the workbench shape exactly: an object-literal method (`posix.basename`).
#[test]
fn a4_object_literal_method() {
    proven(
        &t(
            "var posix = {
  basename(path: any, suffix?: any) {
    if (suffix !== void 0) {
      validateString(suffix, 'suffix');
    }
    validateString(path, 'path');
    let start = 0;
    let end = -1;
    for (let i = path.length - 1; i >= 0; --i) {
      if (path.charCodeAt(i) === 47) { start = i + 1; break; }
      if (end === -1) end = i + 1;
    }
    return path.slice(start, end);
  },
};",
            "posix.basename(params[0]); posix.basename(params[0], 'x');",
        ),
        "slice",
    );
}

// b1 (ALIAS-GUARD): the inliner's shape of `validateString(path)`: a let
// copies the parameter, the guard tests the copy.
#[test]
fn b1_alias_guard_narrows_source() {
    proven(
        &t(
            "",
            "const m = params[0]; const value = m; if (typeof value !== 'string') { throw new TypeError('m'); } if (m.startsWith('T')) return 1;",
        ),
        "startsWith",
    );
}

// b2: two lets and two guards in a run (an inlined two-guard callee).
#[test]
fn b2_alias_guard_run() {
    proven(
        &t(
            "",
            "const m = params[0]; const a = params[1]; const b = m; if (typeof a !== 'number') throw new TypeError('a'); if (typeof b !== 'string') throw new TypeError('b'); if (m.startsWith('T')) return 1;",
        ),
        "startsWith",
    );
}

// b3: the CLI path: the inliner (perry-transform) inlines `validateString`
// into the object-literal method before the facts run.
#[test]
fn b3_inlined_basename() {
    // workbench.js:12397 and 13293-13354 (posix.basename), as JavaScript.
    let src = r#"
function validateString(value, name) {
  if (typeof value !== "string") {
    throw new TypeError(name);
  }
}
var CHAR_FORWARD_SLASH = 47;
var posix = {
  basename(path, suffix) {
    if (suffix !== void 0) {
      validateString(suffix, "suffix");
    }
    validateString(path, "path");
    let start = 0;
    let end = -1;
    let matchedSlash = true;
    let i6;
    if (suffix !== void 0 && suffix.length > 0 && suffix.length <= path.length) {
      if (suffix === path) {
        return "";
      }
      let extIdx = suffix.length - 1;
      let firstNonSlashEnd = -1;
      for (i6 = path.length - 1; i6 >= 0; --i6) {
        const code = path.charCodeAt(i6);
        if (code === CHAR_FORWARD_SLASH) {
          if (!matchedSlash) {
            start = i6 + 1;
            break;
          }
        } else {
          if (firstNonSlashEnd === -1) {
            matchedSlash = false;
            firstNonSlashEnd = i6 + 1;
          }
          if (extIdx >= 0) {
            if (code === suffix.charCodeAt(extIdx)) {
              if (--extIdx === -1) {
                end = i6;
              }
            } else {
              extIdx = -1;
              end = firstNonSlashEnd;
            }
          }
        }
      }
      if (start === end) {
        end = firstNonSlashEnd;
      } else if (end === -1) {
        end = path.length;
      }
      return path.slice(start, end);
    }
    for (i6 = path.length - 1; i6 >= 0; --i6) {
      if (path.charCodeAt(i6) === CHAR_FORWARD_SLASH) {
        if (!matchedSlash) {
          start = i6 + 1;
          break;
        }
      } else if (end === -1) {
        matchedSlash = false;
        end = i6 + 1;
      }
    }
    if (end === -1) {
      return "";
    }
    return path.slice(start, end);
  }
};
function f(...params) {
  posix.basename(params[0]);
  posix.basename(params[0], "x");
  return 0;
}
f(process.argv[2]);
f({ slice: (a) => a, length: 2, charCodeAt: (i) => 47 });
f(Number(process.argv.length));
"#;
    let module = perry_parser::parse_typescript(&src, "a.ts").expect("parses");
    let mut hir = perry_hir::lower_module(&module, "a", "a.ts").expect("lowers");
    let e = std::collections::HashMap::new();
    let e2 = std::collections::HashMap::new();
    let e3 = std::collections::HashMap::new();
    let e4 = std::collections::HashMap::new();
    perry_transform::inline_functions(&mut hir, &e, &e2, &e3, &e4);
    let inlined = hir
        .functions
        .iter()
        .any(|f| f.name.contains("basename") && format!("{:?}", f.body).contains("TypeOf"));
    assert!(
        inlined,
        "the inliner no longer inlines validateString: {:?}",
        hir.functions
            .iter()
            .map(|f| (&f.name, f.body.len()))
            .collect::<Vec<_>>()
    );
    let list = vec![("a.ts".to_string(), &hir)];
    let cfg = FactsConfig {
        unit_io: true,
        ..Default::default()
    };
    let pf = crate::compute(&list, &cfg);
    let v = reads(&pf, "slice");
    assert!(
        !v.is_empty() && v.iter().all(|x| !x.starts_with("No(")),
        "{v:?}"
    );
}

// KEEP d1: the source is written between the let and the guard.
#[test]
fn d1_source_written_before_guard() {
    not_proven(
        &t(
            "",
            "let m = params[0]; const value = m; m = params[1]; if (typeof value !== 'string') { throw new TypeError('m'); } if (m.startsWith('T')) return 1;",
        ),
        "startsWith",
    );
}

// KEEP d2: a statement that may write between them (not a guard or a let).
#[test]
fn d2_statement_between() {
    not_proven(
        &t(
            "",
            "let m = params[0]; const value = m; if (params.length > 5) { m = params[1]; } if (typeof value !== 'string') { throw new TypeError('m'); } if (m.startsWith('T')) return 1;",
        ),
        "startsWith",
    );
}

// KEEP d3: the guard's own test writes the source.
#[test]
fn d3_test_writes_source() {
    not_proven(
        &t(
            "",
            "let m = params[0]; const value = m; if (typeof value !== ((m = params[1]), 'string')) { throw new TypeError('m'); } if (m.startsWith('T')) return 1;",
        ),
        "startsWith",
    );
}

// KEEP d4: the let copies something else (a property read of the source).
#[test]
fn d4_not_a_local_copy() {
    not_proven(
        &t(
            "",
            "const m = params[0]; const value = m.name; if (typeof value !== 'string') { throw new TypeError('m'); } if (m.startsWith('T')) return 1;",
        ),
        "startsWith",
    );
}

fn facts_sabotaged(src: &str) -> crate::ProgramFacts {
    let h = hirs(src);
    let list: Vec<(String, &Module)> = h.iter().map(|(p, m)| (p.clone(), m)).collect();
    let cfg = FactsConfig {
        unit_io: true,
        sabotage: Some("aliaswrite".to_string()),
        ..Default::default()
    };
    crate::compute(&list, &cfg)
}

/// Not proven, and proven under `PERRY_FACTS_SABOTAGE=aliaswrite` (the
/// check of the copy is what holds the fact back).
fn alias_refused(body: &str) {
    let src = t("", body);
    not_proven(&src, "startsWith");
    let pf = facts_sabotaged(&src);
    let v = reads(&pf, "startsWith");
    assert!(
        !v.is_empty() && v.iter().all(|x| !x.starts_with("No(")),
        "sabotage does not bite: {v:?}"
    );
}

// KEEP e1: a call in an earlier guard's test writes the copy through a
// closure (ECMA-262 9.1.1.1.5); the guard then tests the written value,
// which the source never held.
#[test]
fn e1_call_writes_copy_before_guard() {
    alias_refused(
        "const m = params[0]; const set = () => { value = 'T'; return false; }; let value = m; if (set()) return 2; if (typeof value !== 'string') { throw new TypeError('m'); } if (m.startsWith('T')) return 1;",
    );
}

// KEEP e2: the call is in the guard's own test, before the read of the copy.
#[test]
fn e2_call_in_same_test_writes_copy() {
    alias_refused(
        "const m = params[0]; const set = () => { value = 'T'; return false; }; let value = m; if (set() || typeof value !== 'string') { throw new TypeError('m'); } if (m.startsWith('T')) return 1;",
    );
}

// KEEP e3: a chain; the middle link is the written one.
#[test]
fn e3_chain_middle_link_written() {
    alias_refused(
        "const m = params[0]; const set = () => { value = 'T'; return false; }; let value = m; if (set()) return 2; const w = value; if (typeof w !== 'string') { throw new TypeError('m'); } if (m.startsWith('T')) return 1;",
    );
}

// KEEP e4: the writer is a getter the test reads.
#[test]
fn e4_getter_writes_copy() {
    alias_refused(
        "const m = params[0]; const o = { get p() { value = 'T'; return false; } }; let value = m; if (o.p) return 2; if (typeof value !== 'string') { throw new TypeError('m'); } if (m.startsWith('T')) return 1;",
    );
}

// KEEP e5: the writer is a function declaration hoisted over the let.
#[test]
fn e5_hoisted_function_writes_copy() {
    alias_refused(
        "const m = params[0]; let value = m; if (inner()) return 2; if (typeof value !== 'string') { throw new TypeError('m'); } if (m.startsWith('T')) return 1; function inner() { value = 'T'; return false; }",
    );
}

// e6: a call between them that cannot write the copy (no closure writes
// it) keeps the fact.
#[test]
fn e6_call_between_copy_unwritten() {
    proven(
        &t(
            "",
            "const m = params[0]; const other = () => params.length > 9; let value = m; if (other()) return 2; if (typeof value !== 'string') { throw new TypeError('m'); } if (m.startsWith('T')) return 1;",
        ),
        "startsWith",
    );
}

// e7: a `const` copy a closure declared before it reads (a hoisted box
// holds it) is still written once, by its initialization.
#[test]
fn e7_const_copy_in_box() {
    proven(
        &t(
            "",
            "const m = params[0]; const peek = () => typeof value; const value = m; if (peek() === 'x') return 2; if (typeof value !== 'string') { throw new TypeError('m'); } if (m.startsWith('T')) return 1;",
        ),
        "startsWith",
    );
}

// KEEP n1 (ASSERT-CALL): a function declaration hoisted in the asserting
// callee writes the parameter in the first guard's test; the second guard
// then tests the written value, not the argument.
#[test]
fn n1_hoisted_function_writes_asserted_parameter() {
    not_proven(
        &t(
            "function validateHoisted(a: any) { if (inner()) throw new TypeError('e'); if (typeof a !== 'string') throw new TypeError('a'); function inner() { a = 'T'; return false; } }",
            "const m = params[0]; validateHoisted(m); if (m.startsWith('T')) return 1;",
        ),
        "startsWith",
    );
}

// KEEP n2 (predicate call): the same writer in a one-return predicate.
#[test]
fn n2_hoisted_function_writes_predicate_parameter() {
    not_proven(
        &t(
            "function isStringHoisted(a: any) { return inner() || typeof a === 'string'; function inner() { a = 'T'; return false; } }",
            "const m = params[0]; if (!isStringHoisted(m)) return 2; if (m.startsWith('T')) return 1;",
        ),
        "startsWith",
    );
}

// KEEP h1: a second `var` declarator of the copy stores into the same
// binding (ECMA-262 14.3.2.1); the guard tests the second value.
#[test]
fn h1_var_copy_declared_again() {
    not_proven(
        &t(
            "",
            "const m = params[0]; const o = params[1]; var value = m; var value = o; if (typeof value !== 'string') { throw new TypeError('m'); } if (m.startsWith('T')) return 1;",
        ),
        "startsWith",
    );
}

// KEEP h2: a `var` declarator rewrites the source after the copy.
#[test]
fn h2_var_source_declared_again() {
    not_proven(
        &t(
            "",
            "var m = params[0]; const o = params[1]; var value = m; var m = o; if (typeof value !== 'string') { throw new TypeError('m'); } if (m.startsWith('T')) return 1;",
        ),
        "startsWith",
    );
}
