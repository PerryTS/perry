//! R-KEY-CONCAT: `c + x` whose value is a computed member key, with `c` one
//! String program literal and every value of `x` a String constant (literal
//! or rule-made), names exactly the keys `{c + t}` (ECMA-262 13.15.3 step
//! 1.c, 7.1.17, 7.1.19). three.webgpu.js `setProtoSwizzle`:
//! `Node.prototype['set' + propUpper] = ...` over rule-made `toUpperCase`
//! names. Any other sum, or an operand that may be no String constant,
//! keeps today's path.

use super::*;

/// The sites of `key` whose verdict is `No` (and how many sites there are).
fn open_sites(pf: &ProgramFacts, key: &str) -> (usize, usize) {
    let all: Vec<_> = pf.sites.iter().filter(|s| s.key == key).collect();
    let open = all
        .iter()
        .filter(|s| matches!(s.verdict, Verdict::No(_)))
        .count();
    (open, all.len())
}

/// The b07 rung of the Chesslings ladder: 32 swizzle setters per alphabet
/// defined on `Node.prototype` by a computed key made of `key` (`pu` the
/// rule-made upper-case name), then `.setIntent` on a `Node | VarNode`.
fn swizzle(key: &str, upper: &str) -> String {
    format!(
        r#"
class Node {{ isNode = true; }}
class SetN extends Node {{ n: any; s: string; constructor(n: any, s: string) {{ super(); this.n = n; this.s = s; }} }}
class VarNode extends Node {{ intent = false; setIntent(v: boolean): any {{ this.intent = v; return this; }} }}
function setProto(property: string, altA: string, altB: string): void {{
  const pu = {upper}, au = altA.toUpperCase(), bu = altB.toUpperCase();
  (Node.prototype as any)[{key}] = function (this: any, value: any) {{ return new SetN(this, property); }};
}}
const A = ['x', 'y', 'z', 'w', 'h', 'i', 'j', 'k'], B = ['r', 'g', 'b', 'a', 'l', 'm', 'n', 'o'], C = ['s', 't', 'p', 'q', 'u', 'v', 'c', 'd'];
for (let a = 0; a < 8; a++) for (let b = 0; b < 4; b++) setProto(A[a] + A[b], B[a] + B[b], C[a] + C[b]);
function make(i: number): any {{ return i > 0 ? new VarNode() : new Node(); }}
const w: any = make(Date.now() % 2);
const r: any = typeof w.setIntent === 'function' ? w.setIntent(true) : w;
const q: any = new VarNode().setIntent(false);
console.log(r.isNode, q.intent);
"#
    )
}

const UPPER: &str = "property.toUpperCase()";

#[test]
fn a_literal_plus_rule_made_names_keys_exactly() {
    for key in ["'set' + pu", "`set${pu}`", "'s' + ('e' + ('t' + pu))"] {
        let pf = facts(&swizzle(key, UPPER));
        let (open, all) = open_sites(&pf, "setIntent");
        assert!(all > 0, "{key}");
        assert_eq!(open, 0, "{key}\n{}", pf.dump_text());
    }
}

#[test]
fn the_mirror_sum_names_keys_exactly() {
    // `x + c`: the setters are `XYset`; `setIntent` is none of them.
    let pf = facts(&swizzle("pu + 'set'", UPPER));
    assert_eq!(open_sites(&pf, "setIntent").0, 0, "{}", pf.dump_text());
}

#[test]
fn a_number_or_object_operand_keeps_todays_path() {
    // ToString of a Number or an object with toString is no constant this
    // rule knows: the sum's keys stay an entry (`set*`), and a `set*` key
    // may be `setIntent`, so the read stays open.
    for upper in [
        "Date.now() > 0 ? property.toUpperCase() : 7",
        "Date.now() > 0 ? property.toUpperCase() : ({ toString() { return 'Intent'; } } as any)",
    ] {
        let pf = facts(&swizzle("'set' + pu", upper));
        assert!(open_sites(&pf, "setIntent").0 > 0, "{upper}");
    }
}

#[test]
fn a_sum_used_as_a_value_keeps_m5b() {
    // The same sum held by a binding first is a value, not a key sum.
    let pf = facts(&swizzle("k", UPPER).replace(
        "const pu = property.toUpperCase(),",
        "const pu = property.toUpperCase(), k = 'set' + pu,",
    ));
    assert!(open_sites(&pf, "setIntent").0 > 0);
}

#[test]
fn a_self_dependent_key_sum_ends() {
    // Key enumeration feeds the key sum back: R-CONCAT's product limit
    // ends the solve (`facts` is bounded: OVER fails the test).
    let pf = facts(
        r#"
const o: any = { a: 1 };
for (let i = 0; i < Date.now() % 7; i++) for (const k in o) o['a' + k] = i;
const v: any = { z: 1 };
console.log(Object.keys(o).length, v.z);
"#,
    );
    assert_eq!(open_sites(&pf, "z").0, 0, "{}", pf.dump_text());
}
