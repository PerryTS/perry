// GUARDS3 (2026-11-26): the per-class shadow-write blockers
// (`ProgramFacts::shadow_writes`) codegen's prototype-census binding sites
// read instead of the shadow-bit tests. A program that shadows a method (an
// own store, a definition, a computed-key store, a relink, a prototype
// store) blocks that class; one that does not leaves it free.
use super::*;
use perry_hir::Module;

fn facts(src: &str) -> crate::ProgramFacts {
    let path = "a.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "a", &path).expect("lowers");
    let h: Vec<(String, Module)> = vec![(path, hir)];
    let list: Vec<(String, &Module)> = h.iter().map(|(p, m)| (p.clone(), m)).collect();
    let cfg = FactsConfig {
        unit_io: true,
        ..Default::default()
    };
    crate::compute(&list, &cfg)
}

const BASE: &str = "class A { foo(): number { return 1; } bar(): number { return 10; } }
class B extends A { foo(): number { return 2; } }
class C extends B { baz(): number { return 3; } }
function run(xs: A[]): number { let s = 0; for (let i = 0; i < xs.length; i++) { s += xs[i].foo() * 7 + xs[i].bar(); } return s; }
const keys = JSON.parse('[\"zz\",\"yy\"]') as string[];
const plain: any = {}; for (const k of keys) plain[k] = k.length;
const other: any = { q: 1 }; Object.setPrototypeOf(other, { r: 2 });
const xs: A[] = [new A(), new B(), new C(), new B()];
console.log(run(xs), plain.zz, other.r);
";

fn class(pf: &crate::ProgramFacts, name: &str) -> crate::ShadowWrites {
    let id = pf
        .templates
        .iter()
        .filter(|t| t.class_id.is_some())
        .find(|t| {
            t.display
                .split(|c: char| !c.is_alphanumeric())
                .any(|w| w == name)
        })
        .and_then(|t| t.class_id)
        .unwrap_or_else(|| panic!("class {name}"));
    pf.shadow_writes
        .get(&id)
        .map(|w| w.with_lists(&pf.shadow_lists))
        .unwrap_or_else(|| panic!("no entry for {name}"))
}

fn inst_free(w: &crate::ShadowWrites, m: &str) -> bool {
    w.inst_any.is_none() && !w.inst_names.contains(m)
}

fn proto_free(w: &crate::ShadowWrites, m: &str) -> bool {
    w.proto_any.is_none() && w.proto_relinked.is_none() && !w.proto_names.contains(m)
}

#[test]
fn guards3_plain_program_shadows_nothing() {
    let pf = facts(BASE);
    for c in ["A", "B", "C"] {
        let w = class(&pf, c);
        for m in ["foo", "bar"] {
            assert!(inst_free(&w, m), "{c}.{m}: {w:?}");
            assert!(proto_free(&w, m), "{c}.{m}: {w:?}");
        }
    }
}

#[test]
fn guards3_own_store_blocks_instance() {
    let pf = facts(&format!(
        "{BASE} (xs[1] as any).foo = function () {{ return 50; }};"
    ));
    let w = class(&pf, "B");
    assert!(!inst_free(&w, "foo"), "{w:?}");
}

#[test]
fn guards3_define_property_blocks_instance() {
    let pf = facts(&format!(
        "{BASE} Object.defineProperty(xs[2], \"foo\", {{ value: function () {{ return 60; }} }});"
    ));
    let w = class(&pf, "C");
    assert!(!inst_free(&w, "foo"), "{w:?}");
}

#[test]
fn guards3_unknown_key_store_blocks_instance() {
    let pf = facts(&format!(
        "{BASE} const names = JSON.parse('[\"foo\"]') as string[]; for (const n of names) (xs[3] as any)[n] = function () {{ return 70; }};"
    ));
    let w = class(&pf, "B");
    assert!(!inst_free(&w, "foo"), "{w:?}");
    // The store wrote an instance, not the prototype (a different object).
    assert!(proto_free(&w, "foo"), "{w:?}");
}

#[test]
fn guards3_set_prototype_of_blocks_instance() {
    let pf = facts(&format!(
        "{BASE} class D {{ foo(): number {{ return 4; }} }} Object.setPrototypeOf(xs[0], D.prototype);"
    ));
    let w = class(&pf, "A");
    assert!(w.inst_any.is_some(), "{w:?}");
}

#[test]
fn guards3_prototype_computed_store_blocks_prototype() {
    let pf = facts(&format!(
        "{BASE} const m = JSON.parse('[\"bar\"]') as string[]; (B.prototype as any)[m[0]] = function () {{ return 90; }};"
    ));
    let w = class(&pf, "B");
    assert!(!proto_free(&w, "bar"), "{w:?}");
}

#[test]
fn guards3_prototype_relink_blocks_prototype() {
    let pf = facts(&format!(
        "{BASE} Object.setPrototypeOf(B.prototype, {{ bar() {{ return 5; }} }});"
    ));
    let w = class(&pf, "B");
    assert!(w.proto_relinked.is_some(), "{w:?}");
}

// TOARRAY2 (rule NUMAPP): a computed-key store whose every application on a
// class's instances stores under a number-only key writes only numeric
// names there, although other applications of the same body store under a
// string key into other objects.
const PUT: &str =
    "function put(a: any, o: any, v: number): any { a[o] = v; a[o + 1] = v; return a; }";
const VEC: &str = "class V { x = 1; toArray(a: any = [], o: any = 0): any { a[o] = this.x; a[o + 1] = this.x; return a; } } const v = new V();";

#[test]
fn numapp_number_key_application_leaves_class_free() {
    let pf = facts(&format!(
        "{BASE} {PUT} put(xs[1], 0, 1); put([], keys[0], 2);"
    ));
    let w = class(&pf, "B");
    assert!(inst_free(&w, "foo"), "{w:?}");
}

#[test]
fn numapp_method_number_key_application_leaves_class_free() {
    // Two receivers: a method body has one context per receiver, so the
    // String-key call is another application than the B one.
    let pf = facts(&format!(
        "{BASE} {VEC} const u = new V(); v.toArray(xs[1], 0); u.toArray([], keys[0]);"
    ));
    let w = class(&pf, "B");
    assert!(inst_free(&w, "foo"), "{w:?}");
}

#[test]
fn numapp_string_key_application_blocks_class() {
    let pf = facts(&format!("{BASE} {PUT} put(xs[1], keys[0], 1);"));
    let w = class(&pf, "B");
    assert!(!inst_free(&w, "foo"), "{w:?}");
}

#[test]
fn numapp_number_key_only_and_escaped_leave_class_free() {
    for extra in [
        format!("{PUT} put(xs[1], 0, 1);"),
        format!("{PUT} put(xs[1], 0, 1); (globalThis as any).put = put;"),
        format!("{VEC} v.toArray(xs[1], 0); (globalThis as any).V = V;"),
    ] {
        let pf = facts(&format!("{BASE} {extra}"));
        let w = class(&pf, "B");
        assert!(inst_free(&w, "foo"), "{extra}: {w:?}");
    }
}

#[test]
fn numapp_number_key_writes_numeric_prototype_name() {
    let pf = facts(&format!(
        "{BASE} {PUT} class N {{ 0(): number {{ return 1; }} foo(): number {{ return 2; }} }} const n: any = new N(); put(n, 0, 1); console.log(n.foo());"
    ));
    let w = class(&pf, "N");
    assert!(
        w.inst_any.is_none() && w.inst_names.contains("0") && !w.inst_names.contains("foo"),
        "{w:?}"
    );
}
