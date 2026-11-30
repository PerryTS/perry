//! A `for` condition runs before every iteration, after the update clause of
//! the one before: a value it computes from a loop-carried local sees every
//! value the update gives that local, not only its value at loop entry.
use super::*;

/// The `# rep` lines of `src`'s facts dump.
fn reps(src: &str) -> Vec<String> {
    let pf = facts_with(
        src,
        FactsConfig {
            diagnostics: true,
            ..Default::default()
        },
    );
    pf.dump_text()
        .lines()
        .filter(|l| l.starts_with("# rep "))
        .map(str::to_string)
        .collect()
}

#[test]
fn a_condition_write_from_the_loop_counter_sees_every_iteration() {
    // `s` holds 5 on the first test and "g1", "g2" after: not a Number.
    let r = reps(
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
    );
    assert!(
        !r.iter().any(|l| l.contains("rep=f64 prims=0x1 other=0 range=[1,5]")),
        "a string reaches `s`: {r:#?}"
    );
}

fn zz_has_numeric_s(src: &str) -> bool {
    reps(src).iter().any(|l| l.contains("rep=f64 prims=0x1 other=0 range=[1,5]"))
}

#[test]
fn a_string_concatenated_with_a_guarded_parameter_is_a_string() {
    // `"g" + i` reads `i` through the guard's node, whose value arrives after
    // the String operand's: the result is still a String.
    let r = reps(
        r#"
function gen(i: number): any { return i >= 1 ? "g" + i : 5; }
let s: any = 1;
s = gen(2);
console.log(s);
"#,
    );
    assert!(
        !r.iter().any(|l| l.contains("local=0 ") && l.contains("rep=f64")),
        "a string reaches `s`: {r:#?}"
    );
}
