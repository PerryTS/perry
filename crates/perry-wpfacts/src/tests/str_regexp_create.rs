//! STR-REGEXP-CREATE: `s.match(p)`, `s.matchAll(p)` and `s.search(p)` call
//! `p[@@match]` (`@@matchAll`, `@@search`) where `p` has one; otherwise they
//! create a RegExp and invoke that method on it (ECMA-262 22.1.3.13 / .14 /
//! .22). The result is what that call returns: an Array, an iterator, a
//! number or null, never an object of another prototype. A clone
//! `Object.create(Object.getPrototypeOf(r))` of such a result finds no
//! `emit`: it throws a TypeError and `x` reaches no code (pino `this.emit`
//! on @pinojs/redact clones). `PERRY_FACTS_STRRX=0`: off.
use super::call_shadow::call_of;
use super::*;

const SRC: &str = r#"class H { v: number; constructor(v: number) { this.v = v; } }
function clone(v: any) { return Object.create(Object.getPrototypeOf(v)); }
function run(s: any, p: any) {
  const vals: any[] = [s.match(p), s.match(), s.match("z"), s.search(p)];
  for (const v of vals) {
    if (v === null || typeof v !== "object") { console.log(String(v)); continue; }
    const c = clone(v);
    try { console.log(c.emit(new H(1))); } catch (e) { console.log("threw"); }
  }
}
run("a.b", ".");
run("xyz", /y/);
"#;

#[test]
fn a_string_regexp_method_result_has_a_described_prototype() {
    let pf = facts(SRC);
    assert_eq!(tmpl(&pf, "H").escape, None, "{}", pf.dump_text());
}

/// A String pattern takes RegExpCreate (no `@@match` lookup on a
/// primitive): the match is an Array whose `[0]` is a String.
#[test]
fn a_string_pattern_match_holds_its_strings() {
    let src = r#"
class V { k = 1; len() { return this.k; } }
const obj = new V();
const s: any = ("ab" as any).match("a");
const v = s[0] || obj;
console.log(v.len());
"#;
    let pf = facts(src);
    let c = call_of(&pf, "len");
    assert!(!c.top, "{}", pf.dump_text());
    assert_ne!(
        c.receiver_prims & crate::model::prim::STR,
        0,
        "{}",
        pf.dump_text()
    );
}
