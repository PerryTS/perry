//! R-SUBSTR-SPAN (AWFYBLOW1): rule KEY2b (22.1.3.25 `substring`) gives one
//! span entry for a receiver constant and operand intervals, the set of
//! every pair's substring, instead of one interned string per pair. The
//! bundled AWFY Json parser (`this.input.substring(this.index,
//! this.index + 1)` over a 25,820-character constant) made 666 M pairs.
//! F1 the 4-line fixture finishes with few nodes and little work; K1 a
//! computed key over a short constant reads exactly the keys its members
//! name; K2 the case map of a span key reads the mapped names.

use super::*;

fn long_literal(n: usize) -> String {
    let unit = r#"{\"ab\":[1,\"x\"],\"c\":true}"#;
    let mut s = String::new();
    while s.len() < n {
        s.push_str(unit);
    }
    s
}

#[test]
fn substr1_f1_counter_over_long_constant_is_one_entry() {
    let pf = facts(&format!(
        r#"const s = "{}";
let n = 0;
for (let i = 0; i < s.length; i++) {{ if (s.substring(i, i + 1) === "x") n++; }}
console.log(n);
"#,
        long_literal(4000)
    ));
    eprintln!("SUBSTR1 F1 nodes={} work={}", pf.stats.nodes, pf.stats.work);
    assert!(pf.stats.work < 50_000_000, "work {}", pf.stats.work);
}

fn keyed(s: &str, key: &str) -> Vec<String> {
    let pf = facts(&format!(
        r#"class A {{ p = 1; }}
class B {{ p = 2; }}
class C {{ p = 3; }}
const d: any = {{ ab: new A(), ZQ: new C(), other: new B() }};
const s: string = "{s}";
for (let i = 0; i < s.length; i++) {{
  const k: any = {key};
  if (d[k] !== undefined) console.log(d[k].p);
}}
"#
    ));
    key2::recv(&pf, "p")
}

#[test]
fn substr1_k1_span_key_reads_its_member_names() {
    let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let r = keyed("abzq", "s.substring(i, i + 2)");
    eprintln!("SUBSTR1 K1a {r:?}");
    assert_eq!(r, v(&["A", "undefined (TypeError)"]));
    let r = keyed("xzqy", "s.substring(i, i + 2)");
    eprintln!("SUBSTR1 K1b {r:?}");
    assert!(r.is_empty(), "{r:?}");
}

#[test]
fn substr1_k2_case_mapped_span_key() {
    let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let r = keyed("abzq", "s.substring(i, i + 2).toUpperCase()");
    eprintln!("SUBSTR1 K2 {r:?}");
    assert_eq!(r, v(&["C", "undefined (TypeError)"]));
}
