//! Rule FOR-ASSIGN (`gen::narrow`, `Gen::narrow_for`): `for (i = a; c; u) B`
//! runs `i = a`, then test, body and update per iteration (ECMA-262
//! 14.7.4.2, 14.7.4.3). Where no other code writes `i`, an iteration starts
//! with `a`'s value or a value the loop wrote, never with a value an earlier
//! statement of the body wrote. Minified code reuses one `var` for unrelated
//! values: here `i` first holds rows, then counts down over them. The
//! counter loop's `rows[i]` reads under a Number key: an element, never a
//! member of `Array.prototype` (which an object key could name).
use super::*;

const SRC: &str = r#"
class Row { x: number; constructor(x: number) { this.x = x; } }
function walk(rows: any[], n: number) {
  var i: any;
  for (var k = 0; k < n; k++) {
    i = rows[k];
    console.log(i.x);
  }
  for (i = n - 1; 0 <= i; i--) {
    var node = rows[i];
    console.log(node.x); // SITE
  }
  console.log(typeof i);
}
walk([new Row(1), new Row(2)], 2);
"#;

fn site_receivers(pf: &ProgramFacts) -> Vec<String> {
    let m = SRC.find("// SITE").expect("marker");
    let start = SRC[..m].rfind('\n').map_or(0, |i| i + 1) as u32;
    let s: Vec<_> = (pf.sites.iter())
        .filter(|s| !s.is_call && s.key == "x" && (start..m as u32).contains(&s.byte_offset))
        .collect();
    assert!(!s.is_empty(), "no `x` site on the SITE line");
    s.iter().flat_map(|s| s.receivers.iter().cloned()).collect()
}

/// Red without the rule (`PERRY_FACTS_FOR_ASSIGN=0`): the counter's reads
/// see the rows the first loop wrote into `i`, so `rows[i]` reads under any
/// key and `node` holds `Array.prototype`'s members.
#[test]
fn an_assigned_for_counter_reads_only_the_loops_values() {
    let pf = facts(SRC);
    let r = site_receivers(&pf);
    eprintln!("receivers of node.x: {r:?}");
    assert!(
        r.iter()
            .all(|x| !x.contains("builtin") && !x.contains("Array.prototype")),
        "receivers of node.x: {r:?}"
    );
    assert!(
        r.iter().any(|x| x.contains("Row")),
        "receivers of node.x: {r:?}"
    );
}
