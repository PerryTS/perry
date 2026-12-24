//! Rule R-OBS-SUPERSET: every shared (observation) node of a summarized
//! body observes every instance's copy of it. The facts of the body's
//! locals are read off the shared body, which runs read rules only; a value
//! only the runs compute (a Proxy element read, a nested for-in body) must
//! still reach it, or an arm tested on it stays closed there and a local
//! the arm writes keeps its entry range.
use super::*;

/// The `# rep` line of local `local` (module 0) in `src`'s facts dump.
fn rep_of(src: &str, local: u32, sabotage: Option<&str>) -> String {
    let pf = facts_with(
        src,
        FactsConfig {
            diagnostics: true,
            sabotage: sabotage.map(Into::into),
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

const PROXY_LOOP: &str = r#"
function f(bs) { let s = 0; for (let i = 0; i < bs.length; i++) s += bs[i].x; return s; }
console.log(f(new Proxy([{ x: 1 }, { x: 2.5 }], {})));
"#;

#[test]
fn a_loop_over_a_proxy_reaches_the_shared_accumulator() {
    // `s` gains 1 and 2.5 (node prints 3.5): never the constant 0.
    let r = rep_of(PROXY_LOOP, 1, None);
    assert!(!r.contains("range=[0,0]") && !r.contains("rep=i32"), "{r}");
}

#[test]
fn without_the_rule_the_proxy_loop_accumulator_is_a_constant() {
    // Negative control: the shared body alone claims `s` = 0.
    let r = rep_of(PROXY_LOOP, 1, Some("obsall"));
    assert!(r.contains("range=[0,0]"), "{r}");
}

#[test]
fn an_arm_in_a_nested_for_in_reaches_the_shared_local() {
    // `h` gains 0.5 per element of the inner list (node prints 1.5).
    let r = rep_of(
        r#"
function f(src) {
  let h = 0;
  for (const u in src) {
    for (const p in src[u]) {
      const v = src[u][p];
      if (v.length !== undefined) { for (let i = 0; i < v.length; i++) h += 0.5; }
    }
  }
  return h;
}
console.log(f({ a: { l: [1, 2, 3] } }));
"#,
        13,
        None,
    );
    assert!(!r.contains("range=[0,0]"), "{r}");
}

#[test]
fn an_arm_after_instanceof_in_a_nested_for_in_reaches_the_shared_local() {
    // The `cloneUniforms` shape (language/object/own-store-read): `h` is 1 and 0.5.
    let r = rep_of(
        r#"
class V { n: number; constructor(n: number) { this.n = n; } clone(): V { return new V(this.n + 1); } }
function cloneUniforms(src: any): any {
  const dst: any = {};
  for (const u in src) {
    dst[u] = {};
    for (const p in src[u]) {
      const property = src[u][p];
      if (property instanceof V) {
        dst[u][p] = property.clone();
      } else if (property.length !== undefined) {
        let h = 0;
        for (let i = 0; i < property.length; i++) h += 0.5;
        dst[u][p] = h;
      } else {
        dst[u][p] = property;
      }
    }
  }
  return dst;
}
const out = cloneUniforms({ a: { value: new V(1), list: [new V(10), new V(20)], tag: "t" } });
console.log(out.a.list, out.a.value.n, out.a.tag);
"#,
        19,
        None,
    );
    assert!(!r.contains("range=[0,0]"), "{r}");
}
