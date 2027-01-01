//! The CommonJS wrapper's `require(specifier)` (cjs_wrap `wrap.rs`) is one
//! switch on its parameter with string-literal cases (rule M1, ECMA-262
//! 14.12.4): `const { X } = require("lit")` takes only the case `"lit"`
//! selects, not every module the file requires and not the computed loader
//! of the default clause.
use super::*;

const SHIM: &str = "class A { p = 1; }
 class B { p = 2; }
 class C { p = 3; }
 const a = { A: new A() };
 const b = { B: new B() };
 function computed(s: string): any { return { A: new C(), B: new C() }; }
 function require(specifier: any): any {
   if (typeof specifier !== 'string') throw new TypeError('id');
   if (specifier === '') throw new TypeError('empty');
   switch (specifier) {
     case './a': return a;
     case 'node:b': if (process.argv.length > 0) { return b; } throw new Error('MODULE_NOT_FOUND');
     default:
     if (process.argv.length > 0) { return computed(specifier); } else { throw new Error('MODULE_NOT_FOUND'); }
   }
 }
 const { A: x } = require('./a');
 const { B: y } = require('node:b');
 console.log(x.p, y.p);";

fn per_read(pf: &ProgramFacts) -> Vec<Vec<String>> {
    let mut v: Vec<Vec<String>> = pf
        .sites
        .iter()
        .filter(|s| s.key == "p" && !s.is_call)
        .map(|s| {
            let mut r: Vec<String> = s
                .receivers
                .iter()
                .map(|r| r.rsplit(':').next().unwrap_or(r).to_string())
                .collect();
            r.sort();
            r.dedup();
            r
        })
        .collect();
    v.sort();
    v
}

#[test]
fn a_literal_require_takes_its_own_case_only() {
    let pf = facts(SHIM);
    assert_eq!(
        per_read(&pf),
        vec![vec!["A"], vec!["B"]],
        "{}",
        pf.dump_text()
    );
}

#[test]
fn a_computed_require_takes_the_default() {
    let src = SHIM.replace("require('node:b')", "require(String(process.argv[2]))");
    let v = per_read(&facts(&src));
    assert!(
        v.iter().any(|r| r.iter().any(|i: &String| i == "C")),
        "{v:?}"
    );
}

/// The wrapper writes its built-in cases with a block, `case 'x': { return
/// _req_0; }`: the block ends the clause as the bare `return` does
/// (R-CASE-ENDS).
#[test]
fn a_case_in_braces_takes_its_own_case_only() {
    let src = SHIM.replace("case './a': return a;", "case './a': { return a; }");
    assert_ne!(src, SHIM);
    let pf = facts(&src);
    assert_eq!(
        per_read(&pf),
        vec![vec!["A"], vec!["B"]],
        "{}",
        pf.dump_text()
    );
}
