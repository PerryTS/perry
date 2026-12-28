//! Rule SUM-ONE-MASK (ECMA-262 13.15.3, 6.1.4) through the whole pass: a sum
//! of more than 256 entries holds one entry per head and suffix, which
//! spells every string its products spell.

use super::*;

const NAMES: &str = r#"const NAMES = ["na", "nb", "nc", "nd", "ne", "nf", "ng", "nh", "ni", "nj", "nk", "nl", "nm", "no", "np", "nq", "nr", "ns", "nt", "nu", "nv", "nw", "nx", "ny"];
"#;

/// The key has no known start: a key that has one is read as `start*`,
/// whatever its entry excludes.
fn sink_is_int(sabotage: Option<&str>) -> (bool, String) {
    let cfg = crate::FactsConfig {
        sabotage: sabotage.map(str::to_owned),
        ..Default::default()
    };
    let src = format!(
        r#"function sink(m: number): number {{ return m & 7; }}
{NAMES}
function path(i: number, j: number): string {{
  const first = `${{NAMES.join("").length}}<${{NAMES[i]}}>`;
  return first + `<${{NAMES[j]}}>`;
}}
const table: any = {{}};
table["48<nx><nd>"] = 5;
table[path(22, 3)] = "text";
console.log(sink(table["48<nx><nd>"]));
"#
    );
    let module = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let d = crate::compute(&[("t.ts".to_string(), &hir)], &cfg).dump_text();
    let int = d
        .lines()
        .any(|l| l.starts_with("# signature module=0 func=0 params=(i32"));
    (int, d)
}

/// `PERRY_FACTS_SABOTAGE=onemask` in the environment makes this test red.
#[test]
fn a_joined_key_reaches_every_property_it_can_name() {
    let env = std::env::var("PERRY_FACTS_SABOTAGE").ok();
    let (int, d) = sink_is_int(env.as_deref());
    assert!(!int, "{d}");
}

/// Negative control `onemask`: the store misses the property.
#[test]
fn the_sabotage_loses_a_key() {
    let (int, d) = sink_is_int(Some("onemask"));
    assert!(int, "{d}");
}

/// Inside the limit each name keeps its own excluded set: `get_pow_x` is
/// made of letters of `pos` and `uvw`, but no key of the loop.
#[test]
fn names_inside_the_limit_stay_apart() {
    let pf = facts(
        r#"
const KINDS = ["pos", "nrm", "uvw"];
const table: Record<string, number> = {};
for (let i = 0; i < KINDS.length; i++) table["get_" + KINDS[i] + "_x"] = i + 1;
table["get_pow_x"] = 100;
console.log(table["get_pow_x"], table["get_pos_x"], table["get_nrm_x"], table["get_uvw_x"]);
"#,
    );
    let open: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key.starts_with("get_") && matches!(s.verdict, Verdict::No(_)))
        .map(|s| s.key.clone())
        .collect();
    assert!(open.is_empty(), "{open:?}\n{}", pf.dump_text());
}

/// The flow text of a node inside its parent's, `+=` in a loop.
#[test]
fn a_text_grown_from_itself_ends() {
    let pf = facts(&format!(
        r#"{NAMES}
class FlowNode {{
  name: string;
  kids: FlowNode[] = [];
  constructor(i: number) {{ this.name = NAMES[i % NAMES.length]; }}
}}
function flowOf(node: FlowNode): string {{
  let flow = "// code\n\n";
  for (const kid of node.kids) {{
    const slotName = kid.name;
    if (slotName) {{
      if (flow.length > 0) flow += "\n";
      flow += `\t// flow -> ${{slotName}}\n`;
    }}
    flow += `${{flowOf(kid)}}\n\t`;
  }}
  return flow;
}}
const root = new FlowNode(0);
for (let i = 1; i < 40; i++) {{
  const n = new FlowNode(i);
  for (let j = 0; j < 3; j++) n.kids.push(new FlowNode(i * 7 + j));
  root.kids.push(n);
}}
console.log(flowOf(root).length);
"#
    ));
    assert!(
        !pf.sites
            .iter()
            .any(|s| s.key == "kids" && matches!(s.verdict, Verdict::No(_))),
        "{}",
        pf.dump_text()
    );
}
