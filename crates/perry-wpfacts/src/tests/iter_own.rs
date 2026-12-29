//! Rule R-ITER-OWN: a builtin iterator is born with no own property, only
//! internal slots (ECMA-262 23.1.5.1 CreateArrayIterator, 22.1.3.36,
//! 24.1.5.1 CreateMapIterator, 24.2.6.1 CreateSetIterator, 22.2.9.1
//! CreateRegExpStringIterator, 27.1.2.1 iterator helpers, 27.1.6.1), so a
//! copy of its own properties (`Object.values`, `Object.entries`, a spread,
//! `Object.assign`) and a property descriptor read what the program stored
//! on it, never an unknown value.
//!
//! Each fixture calls whatever the copy holds under `cb` with `obj`: an
//! unknown value there is called with it, so `obj` escapes and the call
//! `obj.len()` after it is unproven.

use super::call_shadow::{call_of, proven};
use super::*;

/// One iterator of each builtin kind, none yielding a function.
const KINDS: [&str; 14] = [
    "[1, 2][Symbol.iterator]()",
    "[1, 2].values()",
    "[1, 2].keys()",
    "[1, 2].entries()",
    "new Uint8Array(2).values()",
    "\"ab\"[Symbol.iterator]()",
    "new Map([[1, 2]]).entries()",
    "new Map([[1, 2]]).keys()",
    "new Set([1]).values()",
    "new Set([1])[Symbol.iterator]()",
    "\"ab\".matchAll(/a/g)",
    "[1, 2].values().map((x: number) => x + 1)",
    "[1, 2].values().take(1)",
    "new URLSearchParams(\"a=1\").entries()",
];

/// How the program reads the own property `cb` of `src` into `f`.
const COPIES: [&str; 5] = [
    "const f: any = (Object.values(src) as any)[0];",
    "const e: any = Object.entries(src)[0]; const f: any = e === undefined ? undefined : e[1];",
    "const o: any = { a: 1, ...src }; const f: any = o.cb;",
    "const o: any = Object.assign({ a: 1 }, src); const f: any = o.cb;",
    "const d: any = Object.getOwnPropertyDescriptor(src, \"cb\"); const f: any = d === undefined ? undefined : d.value;",
];

fn fixture(source: &str, before: &str, copy: &str, after: &str) -> String {
    format!(
        r#"
declare function external(x?: unknown): any;
class V {{ k = 1; len() {{ return this.k; }} }}
const obj = new V();
const src: any = {source};
{before}
{copy}
if (typeof f === "function") f(obj);
{after}
console.log(obj.len());
"#
    )
}

fn len_proven(program: &str, cfg: FactsConfig) -> bool {
    let pf = facts_with(program, cfg);
    proven(&call_of(&pf, "len").verdict)
}

fn sabotage() -> FactsConfig {
    FactsConfig {
        sabotage: Some("iterown".into()),
        ..Default::default()
    }
}

const STORE: &str = "src.cb = (x: any) => external(x);";

#[test]
fn a_copy_of_a_builtin_iterator_holds_no_unknown_value() {
    for kind in KINDS {
        for copy in COPIES {
            assert!(
                len_proven(&fixture(kind, "", copy, ""), FactsConfig::default()),
                "{kind} / {copy}"
            );
        }
    }
}

/// Negative control: with the rule off the copy holds an unknown value.
#[test]
fn sabotage_iterown_a_copy_of_a_builtin_iterator_is_unknown() {
    for kind in KINDS {
        for copy in COPIES {
            assert!(
                !len_proven(&fixture(kind, "", copy, ""), sabotage()),
                "{kind} / {copy}"
            );
        }
    }
}

/// Twin: a program store on the iterator is an own enumerable property, and
/// the copy holds it: the host function stored under `cb` is called with
/// `obj`.
#[test]
fn a_program_store_on_an_iterator_before_the_copy_is_copied() {
    for kind in KINDS {
        for copy in COPIES {
            assert!(
                !len_proven(&fixture(kind, STORE, copy, ""), FactsConfig::default()),
                "{kind} / {copy}"
            );
        }
    }
}

/// A store of a program function is read back as that function, exactly:
/// `obj` reaches `keep` only, and stays unescaped.
#[test]
fn a_program_function_stored_on_an_iterator_is_the_copied_value() {
    for kind in KINDS {
        for copy in COPIES {
            let p = fixture(
                kind,
                "src.cb = function keep(x: any) { return x.k; };",
                copy,
                "",
            );
            assert!(len_proven(&p, FactsConfig::default()), "{kind} / {copy}");
        }
    }
}

/// An iterator handed to unknown code first: that code may store any value
/// on it, so the copy stays unknown, as its fields say.
#[test]
fn an_iterator_that_escaped_to_unknown_code_stays_unknown() {
    for kind in KINDS {
        for copy in COPIES {
            let p = unseen(&fixture(kind, "(globalThis as any).ext(src);", copy, ""));
            assert!(!len_proven(&p, FactsConfig::default()), "{kind} / {copy}");
        }
    }
}

/// The shape of the first unknown value of a large program: an iterator
/// method of an object literal whose `this` set holds builtin iterators
/// beside program objects (its `[Symbol.iterator]` is found on a mixed
/// receiver), reading `Object.values(this)`.
#[test]
fn object_values_of_a_mixed_this_with_builtin_iterators_is_known() {
    let p = r#"
declare function external(x?: unknown): any;
class V { k = 1; len() { return this.k; } }
const obj = new V();
const inputs: any = {
  a: 1,
  [Symbol.iterator]() {
    let i = 0;
    const values: any[] = Object.values(this);
    return { next: () => ({ value: values[i++], done: i > values.length }) };
  },
};
const mixed: any[] = [inputs, [1, 2].values(), "ab"[Symbol.iterator]()];
for (const m of mixed) {
  const it = inputs[Symbol.iterator].call(m);
  const f = it.next().value;
  if (typeof f === "function") f(obj);
}
console.log(obj.len());
"#;
    assert!(len_proven(p, FactsConfig::default()));
    assert!(!len_proven(p, sabotage()));
}
