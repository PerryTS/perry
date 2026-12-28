//! A `for` condition runs before every iteration, after the update clause of
//! the one before: a value it computes from a loop-carried local sees every
//! value the update gives that local, not only its value at loop entry.
use super::*;

/// The `# rep` line of local `local` (module 0) in `src`'s facts dump, from
/// a solve that completed (an aborted one has no rep lines at all).
fn rep_of(src: &str, local: u32) -> String {
    let pf = facts_with(
        src,
        FactsConfig {
            diagnostics: true,
            ..Default::default()
        },
    );
    assert!(!pf.stats.aborted, "the solve completes: {:?}", pf.stats);
    let prefix = format!("# rep module=0 local={local} ");
    pf.dump_text()
        .lines()
        .find(|l| l.starts_with(&prefix))
        .unwrap_or_else(|| panic!("no rep line for local {local}"))
        .to_string()
}

#[test]
fn a_condition_write_from_the_loop_counter_sees_every_iteration() {
    // `s` holds 5 on the first test and "g1", "g2" after: not a Number.
    let r = rep_of(
        r#"
function gen(i: number): any { return i < 1 ? 5 : "g" + i; }
function condFor(n: number): any {
  let x: any = 0;
  let s: any = 1;
  for (let i = 0; (s = gen(i)), i < n; i++) {
    x = x + s;
  }
  return x;
}
function main(): void { console.log(condFor(3)); }
main();
"#,
        3,
    );
    assert!(r.contains("rep=boxed"), "a string reaches `s`: {r}");
}

#[test]
fn a_string_concatenated_with_a_guarded_parameter_is_a_string() {
    // `"g" + i` reads `i` through the guard's node, whose value arrives after
    // the String operand's: the result is still a String.
    let r = rep_of(
        r#"
function gen(i: number): any { return i >= 1 ? "g" + i : 5; }
let s: any = 1;
s = gen(2);
console.log(s);
"#,
        0,
    );
    assert!(r.contains("rep=boxed"), "a string reaches `s`: {r}");
}

#[test]
fn a_numeric_sum_with_an_empty_operand_keeps_its_number_rep() {
    use crate::model::{Cons, prim};
    let mut m = copy_solver_model();
    let (a, b) = (m.node_l("a"), m.node_l("b"));
    let (str_n, num_n) = (m.node_l("str"), m.node_l("num"));
    m.cons(
        a,
        Cons::Plus {
            nested: [false; 2],
            key: false,
            str: str_n,
            num: num_n,
            other: b,
            right: false,
        },
    );
    m.solve();
    m.add_prim(a, prim::NUM);
    m.solve();
    assert_eq!(m.nodes[str_n as usize].prim & prim::STR, 0, "no String");
    assert_ne!(m.nodes[num_n as usize].prim & prim::NUM, 0, "a Number");
}
