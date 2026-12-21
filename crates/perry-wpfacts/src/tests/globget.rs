//! Rule GLOBGET (`Model::global_holder`): a bare global name is read, called
//! and stored on the HIR global sentinel, which is the global object
//! (ECMA-262 9.1.1.4.6 GetBindingValue -> 9.1.1.2.6 -> [[Get]] of the
//! binding object). An accessor the program defines on the global object
//! under a name the realm declares (`Object.defineProperty(globalThis,
//! "Map", { get })`, 10.1.6.3) is found by that lookup: the getter runs with
//! the global object as receiver (10.1.8.1 step 7) and its result is what
//! the name reads to, beside the realm's value a read made before the
//! define holds. Before the rule the lookup was keyed on the sentinel's own
//! token: the getter's body was called inactive (a false fact, verify-facts
//! exit 86) and `new Map()` constructed the realm's Map alone.
//! `PERRY_FACTS_SABOTAGE=globget`: off. A bare-name call through the
//! getter (`Reflect()`) is covered by the parity fixture `getter-call.ts`:
//! its route needs the realm's global-function declarations a compile loads.
use super::*;

/// Realm-declared globals the sentinel routes by name (`ns_by_name`).
const NAMES: [&str; 15] = [
    "Map",
    "Set",
    "WeakMap",
    "Array",
    "Promise",
    "Date",
    "Error",
    "RegExp",
    "Symbol",
    "JSON",
    "Math",
    "Reflect",
    "Uint8Array",
    "performance",
    "crypto",
];

const PRE: &str = "function mark() { return 0; }\n\
     function mark2() { return 0; }\n\
     class H { v: any = 0; }\n\
     class O { k: number = 1; }\n\
     class Alt { marker = 7; tag() { mark2(); return 1; } }\n\
     class Alt2 { marker = 8; }\n\
     const h = new H();\n\
     const o = new O();\n";

fn id_of(src: &str, name: &str) -> u32 {
    let m = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&m, "t", "t.ts").expect("lowers");
    hir.functions
        .iter()
        .find(|f| f.name == name)
        .expect(name)
        .id
}

fn runs(pf: &ProgramFacts, src: &str, name: &str) -> bool {
    assert!(pf.body_reach.complete, "solve completes");
    !pf.body_reach
        .inactive(&("t.ts".to_string(), id_of(src, name), String::new()))
}

fn sabotage() -> FactsConfig {
    FactsConfig {
        sabotage: Some("globget".into()),
        ..Default::default()
    }
}

/// `H.v` holds an instance of class `class` and nothing unknown.
fn sees(pf: &ProgramFacts, class: &str) -> bool {
    let v = field(tmpl(pf, "H"), "v");
    !v.kind.top
        && v.kind
            .objs
            .iter()
            .any(|o| o.ends_with(&format!(":{class}")))
}

/// A getter on the global object under `name` that returns `o`, then
/// `h.v = <read>`.
fn getter_then(name: &str, read: &str) -> String {
    format!(
        "{PRE}Object.defineProperty(globalThis, \"{name}\", {{ get: () => {{ mark(); return o; }}, configurable: true, enumerable: true }});\n\
         h.v = {read};\n\
         console.log(h.v);\n"
    )
}

/// The bare name reads what the getter returns, and the getter's body runs.
#[test]
fn bare_name_read_runs_the_global_getter() {
    for name in NAMES {
        let src = getter_then(name, &format!("({name} as any)"));
        let pf = facts(&src);
        assert!(runs(&pf, &src, "mark"), "{name}: the getter runs");
        assert!(sees(&pf, "O"), "{name}\n{}", pf.dump_text());
    }
}

/// The same read through `globalThis` (the global object's own token).
#[test]
fn global_this_read_runs_the_global_getter() {
    for name in NAMES {
        let src = getter_then(name, &format!("(globalThis as any).{name}"));
        let pf = facts(&src);
        assert!(runs(&pf, &src, "mark"), "{name}: the getter runs");
        assert!(sees(&pf, "O"), "{name}\n{}", pf.dump_text());
    }
}

/// Negative control: keyed on the sentinel, the bare read finds no accessor
/// and the getter's body is called inactive (the false fact).
#[test]
fn sabotage_leaves_the_getter_inactive() {
    let src = getter_then("Map", "(Map as any)");
    let pf = facts_with(&src, sabotage());
    assert!(!runs(&pf, &src, "mark"), "{}", pf.dump_text());
    assert!(!sees(&pf, "O"));
}

/// `new Map()` constructs what the getter returns.
#[test]
fn new_on_the_bare_name_constructs_the_getter_result() {
    for new in ["new Map()", "new (globalThis as any).Map()"] {
        let src = format!(
            "{PRE}Object.defineProperty(globalThis, \"Map\", {{ get: () => {{ mark(); return Alt; }}, configurable: true, enumerable: true }});\n\
             h.v = {new};\n\
             console.log(h.v.marker);\n"
        );
        let pf = facts(&src);
        assert!(runs(&pf, &src, "mark"), "{new}: the getter runs");
        assert!(sees(&pf, "Alt"), "{new}\n{}", pf.dump_text());
    }
}

/// A getter that returns a different class per call: every class it may
/// return is constructed.
#[test]
fn a_getter_with_a_class_per_call_constructs_each() {
    let src = format!(
        "{PRE}let n = 0;\n\
         Object.defineProperty(globalThis, \"Map\", {{ get: () => {{ mark(); return n++ === 0 ? Alt : Alt2; }}, configurable: true, enumerable: true }});\n\
         h.v = new Map();\n\
         h.v = new Map();\n\
         console.log(h.v.marker);\n"
    );
    let pf = facts(&src);
    assert!(runs(&pf, &src, "mark"));
    assert!(sees(&pf, "Alt") && sees(&pf, "Alt2"), "{}", pf.dump_text());
}

/// A getter installed through a helper, twice: both installs are the
/// binding's getters.
#[test]
fn a_getter_installed_through_a_helper_runs() {
    let src = format!(
        "{PRE}function install(g: () => any): void {{\n\
           Object.defineProperty(globalThis, \"Map\", {{ get: g, configurable: true, enumerable: true }});\n\
         }}\n\
         install(() => Alt2);\n\
         h.v = new Map();\n\
         install(() => {{ mark(); return Alt; }});\n\
         h.v = new Map();\n\
         console.log(h.v.marker);\n"
    );
    let pf = facts(&src);
    assert!(runs(&pf, &src, "mark"));
    assert!(sees(&pf, "Alt") && sees(&pf, "Alt2"), "{}", pf.dump_text());
}

/// `Map.prototype` is the prototype of what the getter returns: a method
/// read off it is that class's.
#[test]
fn prototype_read_on_the_bare_name_is_the_getter_results() {
    for proto in [
        "(Map as any).prototype",
        "(globalThis as any).Map.prototype",
    ] {
        let src = format!(
            "{PRE}Object.defineProperty(globalThis, \"Map\", {{ get: () => {{ mark(); return Alt; }}, configurable: true, enumerable: true }});\n\
             const p: any = {proto};\n\
             h.v = p.tag.call(new Alt());\n\
             console.log(h.v);\n"
        );
        let pf = facts(&src);
        assert!(runs(&pf, &src, "mark"), "{proto}: the getter runs");
        assert!(
            runs(&pf, &src, "mark2"),
            "{proto}: the method runs\n{}",
            pf.dump_text()
        );
    }
}

/// The getter runs with the global object as receiver (10.1.8.1 step 7).
#[test]
fn the_getter_receiver_is_the_global_object() {
    let src = format!(
        "{PRE}(globalThis as any).cfg = o;\n\
         Object.defineProperty(globalThis, \"Map\", {{ get: function (this: any) {{ mark(); return this.cfg; }}, configurable: true }});\n\
         h.v = (Map as any);\n\
         console.log(h.v);\n"
    );
    let pf = facts(&src);
    assert!(runs(&pf, &src, "mark"));
    assert!(sees(&pf, "O"), "{}", pf.dump_text());
}

/// A data redefinition: the name reads the defined value.
#[test]
fn a_data_redefinition_is_the_bare_names_value() {
    let src = format!(
        "{PRE}Object.defineProperty(globalThis, \"Map\", {{ value: Alt, writable: true, configurable: true }});\n\
         h.v = new Map();\n\
         console.log(h.v.marker);\n"
    );
    let pf = facts(&src);
    assert!(sees(&pf, "Alt"), "{}", pf.dump_text());
}

/// A getter, then a data redefinition, then a delete: the name reads the
/// getter's result, the defined value, and `undefined` once deleted.
#[test]
fn getter_then_data_then_delete() {
    let src = format!(
        "{PRE}class K {{ a: any = 0; b: any = 0; c: any = 0; }}\n\
         const k = new K();\n\
         Object.defineProperty(globalThis, \"Map\", {{ get: () => {{ mark(); return Alt; }}, configurable: true, enumerable: true }});\n\
         k.a = new Map();\n\
         Object.defineProperty(globalThis, \"Map\", {{ value: Alt2, writable: true, configurable: true }});\n\
         k.b = new Map();\n\
         delete (globalThis as any).Map;\n\
         k.c = typeof Map === \"undefined\" ? undefined : (Map as any);\n\
         console.log(k.a.marker, k.b.marker, k.c);\n"
    );
    let pf = facts(&src);
    assert!(runs(&pf, &src, "mark"));
    // Each read holds what it reads at run time (ECMA-262 10.1.8.1 step 7,
    // 10.1.6.3, 10.1.10): the getter's class, the defined value, and
    // `undefined` once deleted. The realm's `Map` is replaced by an
    // accessor and then a data property, so the solve may also hold an
    // unknown value there; no read may miss its run-time value.
    let objs = |f: &str| field(tmpl(&pf, "K"), f).kind.clone();
    let holds = |f: &str, class: &str| {
        let v = objs(f);
        v.top || v.objs.iter().any(|o| o.ends_with(&format!(":{class}")))
    };
    assert!(holds("a", "Alt"), "a: {:?}\n{}", objs("a"), pf.dump_text());
    assert!(holds("b", "Alt2"), "b: {:?}\n{}", objs("b"), pf.dump_text());
    let c = objs("c");
    assert!(c.top || c.prims & crate::model::prim::UNDEF != 0, "{c:?}");
}

/// A store through the bare name runs the setter defined on the global
/// object (9.1.1.2.5 SetMutableBinding -> [[Set]], 10.1.9.2 step 6).
#[test]
fn bare_name_store_runs_the_global_setter() {
    let src = format!(
        "{PRE}Object.defineProperty(globalThis, \"Map\", {{ get: () => Alt, set: (x: any) => {{ mark(); h.v = x; }}, configurable: true }});\n\
         (Map as any) = o;\n\
         console.log(h.v);\n"
    );
    let pf = facts(&src);
    assert!(runs(&pf, &src, "mark"), "{}", pf.dump_text());
    assert!(sees(&pf, "O"), "{}", pf.dump_text());
}

/// Control: without a define the bare name is the realm's value alone, no
/// program object and nothing unknown.
#[test]
fn without_a_define_the_name_is_the_realms_value() {
    let src = format!("{PRE}h.v = (Map as any);\nconsole.log(h.v);\n");
    let pf = facts(&src);
    let v = field(tmpl(&pf, "H"), "v");
    assert!(!v.kind.top && v.kind.objs.is_empty(), "{:?}", v.kind);
    assert!(!runs(&pf, &src, "mark"));
}
