//! A literal that spreads a source and suspends (`{ ...src, v: await p }`)
//! is built by a builder function, whose copy is the runtime call
//! `js_object_literal_spread` (CopyDataProperties, ECMA-262 7.3.25): it
//! copies the source's own enumerable properties only. The methods of
//! `Object.prototype` on the source's chain are no part of the copy, as in
//! a literal built in one expression (`{ ...src, v: 1 }`).
//!
//! Each fixture calls a method on what the copy holds under `cb`: with the
//! `Object.prototype` methods there, the call's receivers hold builtin
//! functions next to `obj`.

use super::call_shadow::call_of;
use super::*;

fn fixture(src: &str, value: &str) -> String {
    format!(
        r#"
        declare function external(x?: unknown): any;
class V {{ k = 1; len() {{ return this.k; }} }}
const obj = new V();
async function make(src: any) {{
  return {{ ...src, value: {value} }};
}}
async function main() {{
  const o: any = await make({src});
  const c = o.cb;
  console.log(c.len());
}}
main();
"#
    )
}

/// Is `obj` (class `V`) the one object receiver of `c.len()`? (The
/// builder's keys are not definite, so `undefined` may stand next to it.)
fn len_proven(src: &str, value: &str) -> bool {
    let pf = facts(&fixture(src, value));
    let s = call_of(&pf, "len");
    !s.top
        && s.receivers.iter().any(|r| r == "t.ts:V")
        && s.receivers
            .iter()
            .all(|r| r == "t.ts:V" || r.starts_with("primitive:"))
}

/// The builder copy (the literal suspends) reads the source's own keys
/// only: `o.cb` is `obj`, and `c.len()` is proven.
#[test]
fn a_suspending_spread_copies_own_keys_only() {
    assert!(len_proven("{ cb: obj }", "await Promise.resolve(1)"));
}

/// Control: the one-expression literal (no suspension) copies the same.
#[test]
fn a_plain_spread_copies_own_keys_only() {
    assert!(len_proven("{ cb: obj }", "1"));
}

/// Sabotage twin: an own key of the source that holds a value from unknown
/// code is copied: the call on it stays unproven.
#[test]
fn a_suspending_spread_copies_an_unknown_own_value() {
    assert!(!len_proven(
        "{ cb: external() }",
        "await Promise.resolve(1)"
    ));
}
