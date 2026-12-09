//! CREATE-PROPS: `Object.create(O, Properties)` defines `Properties` as
//! `Object.defineProperties(obj, Properties)` does (ECMA-262 20.1.2.2 step
//! 3, 20.1.2.3.1 ObjectDefineProperties). A literal map of known keys
//! defines each key by its descriptor: the object is written under no
//! computed key, so a for-in over it (pino `setLevel`, `for (key in values)
//! this[key] = genLog(...)`) visits the program's keys only and writes no
//! other member of its target (pino `this.emit`, `this.onChild`).
//! `PERRY_FACTS_CREATEPROPS=0`: off.
use super::*;

/// The direct form and a call of the intrinsic as a value.
const CREATES: &[&str] = &["Object.create", "create"];

/// pino levels.js: `mappings` builds `values` on `Object.create` with a
/// descriptor map, `setLevel` writes a method per key onto the logger.
fn levels_src(c: &str, props: &str) -> String {
    format!(
        r#"
const create: any = Object.create;
function genLog(n: any): any {{
  return function (x: any) {{ return n + x; }};
}}
function mappings(): any {{
  const values = Object.assign({c}(Object.prototype, {props}), {{ info: 30, warn: 40 }});
  return {{ values }};
}}
const lg: any = {{
  levels: mappings(),
  emit(x: any) {{ return x; }},
  setLevel(this: any) {{
    const {{ values }} = this.levels;
    for (const key in values) this[key] = genLog(values[key]);
  }},
}};
lg.setLevel();
console.log(lg.emit(1), lg.info(2));
"#
    )
}

/// The post-construction writers of the logger literal's `emit` (its
/// method): a store under the loop's key may be one when the key may spell
/// `emit`.
fn emit_writers(pf: &ProgramFacts) -> usize {
    let t = pf
        .templates
        .iter()
        .find(|t| t.fields.iter().any(|f| f.key == "setLevel"))
        .unwrap_or_else(|| panic!("logger literal in\n{}", pf.dump_text()));
    field(t, "emit").writers_post
}

#[test]
fn a_literal_map_writes_no_computed_key() {
    let bad: Vec<String> = CREATES
        .iter()
        .filter_map(|c| {
            let pf = facts(&levels_src(c, "{ silent: { value: Infinity } }"));
            let w = emit_writers(&pf);
            (w != 0).then(|| format!("{c}: emit has {w} post-construction writers"))
        })
        .collect();
    assert!(bad.is_empty(), "{bad:#?}");
}

/// A map with a computed key defines under a computed key: the loop may
/// visit `emit`, so its store may write the logger's `emit`.
#[test]
fn an_unknown_map_writes_any_key() {
    for c in CREATES {
        let pf = facts(&levels_src(
            c,
            "{ [String(Math.random())]: { value: 1, enumerable: true } }",
        ));
        assert!(emit_writers(&pf) > 0, "{c}: {}", pf.dump_text());
    }
}
