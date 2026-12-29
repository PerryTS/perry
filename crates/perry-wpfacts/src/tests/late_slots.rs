//! R-LATE-SLOTS + DEL-KEY on laid-out literals: a literal stored into a
//! dictionary whose other keys named stores add later, in other functions
//! and through other bindings (jpeg-js's `component`), lays them out after
//! its birth keys as reserved slots (slot known, presence not); a named
//! delete of one of its layout keys is no HARD mark. The dictionary gets no
//! late slots: its adds are computed-key stores.
use super::*;

fn one(src: &str) -> ProgramFacts {
    let path = "t.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    crate::compute(&[(path, &hir)], &FactsConfig::default())
}

const JPEG: &str = r#"
const frame: any = { components: {} as any, order: [] as number[] };
function birth(id: number, h: number, v: number) {
  frame.components[id] = { h, v, quantizationIdx: id };
  frame.order.push(id);
}
function decode(components: any[]) {
  for (let i = 0; i < components.length; i++) components[i].pred = 0;
}
function prepare() {
  for (const id in frame.components) {
    if (!frame.components.hasOwnProperty(id)) continue;
    const component = frame.components[id];
    component.blocksPerLine = component.h * 8;
    component.blocks = [component.v];
  }
}
function tables(cp: any[]) {
  for (let j = 0; j < cp.length; j++) {
    cp[j].quantizationTable = [cp[j].quantizationIdx];
    delete cp[j].quantizationIdx;
  }
}
birth(1, 2, 2);
birth(2, 1, 1);
const all = frame.order.map((id: number) => frame.components[id]);
prepare();
decode(all);
tables(all);
let s = 0;
for (const c of all) s += c.blocks[0] + c.pred + c.blocksPerLine + c.quantizationTable[0];
console.log(s);
"#;

#[test]
fn component_late_keys_are_reserved_slots_and_the_delete_is_no_hard_mark() {
    let pf = one(JPEG);
    let t = pf
        .templates
        .iter()
        .find(|t| t.birth_keys.first().is_some_and(|k| k == "h"))
        .unwrap_or_else(|| panic!("no component template\n{}", pf.dump_text()));
    assert!(
        t.hard.is_none(),
        "the named delete is no HARD mark: {:?}",
        t.hard
    );
    assert!(t.prefix_stable, "{}", pf.dump_text());
    assert!(!t.fixed_layout);
    // First store sites in source order: pred (decode), blocksPerLine and
    // blocks (prepare), quantizationTable (tables).
    assert_eq!(
        t.late_keys,
        ["pred", "blocksPerLine", "blocks", "quantizationTable"],
        "{}",
        pf.dump_text()
    );
    assert_eq!(t.deleted, ["quantizationIdx"]);
    let f = |k: &str| t.fields.iter().find(|f| f.key == k).unwrap();
    let blocks = f("blocks");
    assert_eq!(blocks.slot, Some(5));
    assert!(blocks.reserved && !blocks.definite);
    let q = f("quantizationIdx");
    assert_eq!(q.slot, Some(2));
    assert!(q.reserved && !q.definite && !q.readonly);
    let h = f("h");
    assert_eq!(h.slot, Some(0));
    assert!(h.definite && !h.reserved);
    // The dictionary: computed-key adds make no late key.
    assert!(
        pf.templates
            .iter()
            .filter(|t| t.birth_keys.is_empty())
            .all(|t| t.late_keys.is_empty()),
        "{}",
        pf.dump_text()
    );
}

#[test]
fn a_delete_of_a_key_outside_the_layout_stays_hard() {
    let pf = one(
        "const d: any = {}; function mk(i: number) { d[i] = { h: i }; }\n\
         function drop(o: any) { delete o.zz; }\n\
         mk(1); drop(d[1]); console.log(d[1].h);",
    );
    let t = pf
        .templates
        .iter()
        .find(|t| t.birth_keys.first().is_some_and(|k| k == "h"))
        .unwrap();
    assert!(
        t.hard.as_deref().is_some_and(|h| h.contains("E7")),
        "{:?}",
        t.hard
    );
    assert!(!t.prefix_stable);
    assert!(t.late_keys.is_empty());
}

/// A store of several keys in an order nobody knows makes no late key:
/// `o["k" + i]`, which the solve meets with the key of the first turn and then with
/// any key, and `o[k]` in a `for...in`. A store of one of those keys elsewhere does.
#[test]
fn a_store_of_several_keys_in_no_known_order_makes_no_late_key() {
    let late = |stores: &str| {
        let pf = one(&format!(
            "const o: any = {{}};\nconst p: any = {{ k0: 1, k1: 2 }};\n{stores}\n\
             console.log(o.k0, o.z);"
        ));
        let keys = pf.templates.iter().map(|t| t.late_keys.clone());
        keys.max_by_key(Vec::len).expect("the literals")
    };
    let computed = "for (let i = 0; i < 9; i++) o['k' + i] = i;";
    let copied = "for (const k in p) o[k] = p[k];";
    assert_eq!(late(&format!("console.log('k1'); {copied}")), [""; 0]);
    for stores in [computed, copied] {
        assert_eq!(late(stores), [""; 0], "{stores}");
        let named = format!("{stores}\no.k0 = 1;\no.z = 1;");
        assert_eq!(late(&named), ["k0", "z"], "{named}");
    }
}

/// The late keys of the object that `names` gives its keys.
fn keys_of_table(names: &str) -> Vec<String> {
    let src = format!(
        r#"
const names = [{names}];
function make(id: number) {{
  const out: Record<string, number> = {{}};
  for (let i = 0; i < names.length; i++) out[names[i]] = id + i;
  return out;
}}
console.log(make(1), make(2));
"#
    );
    let pf = one(&src);
    let made = |t: &&crate::TemplateFacts| t.birth_keys.is_empty() && !t.fields.is_empty();
    let t = pf.templates.iter().find(made);
    let t = t.unwrap_or_else(|| panic!("no template\n{}", pf.dump_text()));
    t.late_keys.clone()
}

#[test]
fn the_keys_of_one_store_are_in_the_order_of_the_program() {
    assert_eq!(keys_of_table(r#""z", "slug", "a""#), ["z", "slug", "a"]);
}
