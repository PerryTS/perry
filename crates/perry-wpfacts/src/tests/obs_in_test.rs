//! Rule R-OBS-IN: `k in o` in a summarized function. The facts of the
//! function's locals are read off its shared (observation) body, so that
//! body must answer the test too: an arm the test selects in some run opens
//! there, and what the arm writes reaches the local's facts.
use super::*;

/// The `# rep` line of local `local` (module 0) in `src`'s facts dump.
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
fn an_in_test_opens_its_arm_in_the_shared_body() {
    // `s` holds 0 and 5: the arm runs (`"0" in [7]` is true).
    let r = rep_of(
        r#"
function f(a: any): number { let s = 0; if ("0" in a) s += 5; return s; }
console.log(f([7]));
"#,
        1,
    );
    assert!(!r.contains("range=[0,0]"), "the arm's write is seen: {r}");
}

#[test]
fn an_in_test_with_a_computed_key_opens_its_arm() {
    // The loop's `i in a` arm adds the elements: `sum` is no constant 0.
    let r = rep_of(
        r#"
function digest(a: any): number {
  let sum = 0;
  for (let i = 0; i < a.length; i++) {
    if (i in a) sum += a[i];
  }
  return sum;
}
console.log(digest(new Array(3).fill(7)));
"#,
        1,
    );
    assert!(!r.contains("range=[0,0]"), "the arm's write is seen: {r}");
}

#[test]
fn a_fraction_written_under_an_in_test_stays_a_double() {
    // `s` may hold 0.5: never an int32 claim.
    let r = rep_of(
        r#"
function f(a: any): number { let s = 0; if (0 in a) s += 0.5; return s; }
console.log(f([1]));
"#,
        1,
    );
    assert!(!r.contains("rep=i32") && !r.contains("range=[0,0]"), "{r}");
}
