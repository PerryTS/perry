//! Rule NS-OWN-ACC (`Model::load_from`): a read of a builtin object's own
//! property the realm declares (`Math.sign`, `JSON.parse`, `Reflect.get`)
//! ends at the object (ECMA-262 10.1.8.1 OrdinaryGet), and an accessor the
//! program defined over that property (`Object.defineProperty(Math, "sign",
//! { get })`, 10.1.6.3) is the own property the lookup finds: its getter
//! runs with the receiver as `this` (steps 5-8) and its result is what the
//! read gives, beside the realm's value a read made before the define
//! holds. Before the rule the read was answered from the realm's
//! declaration alone: the getter's body was called inactive (a false fact,
//! verify-facts exit 86) and what the getter wrote was missing from the
//! facts of the code that read it. `PERRY_FACTS_SABOTAGE=nsownacc`: off.
use super::*;

/// Non-callable builtin objects and one own function property of each.
const MEMBERS: [(&str, &str); 6] = [
    ("Math", "sign"),
    ("Math", "max"),
    ("JSON", "parse"),
    ("JSON", "stringify"),
    ("Reflect", "ownKeys"),
    ("Reflect", "get"),
];

const PRE: &str = "function mark() { return 0; }\n\
     function mark2() { return 0; }\n\
     class H { v: any = 0; }\n\
     class O { k: number = 1; }\n\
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
        sabotage: Some("nsownacc".into()),
        ..Default::default()
    }
}

/// `H.v` may hold an instance of class `O`: by name, or as part of an
/// unknown value (the realm's member is replaced, so the read may also hold
/// one; no read may miss its run-time value).
fn sees_o(pf: &ProgramFacts) -> bool {
    let v = field(tmpl(pf, "H"), "v");
    v.kind.top || v.kind.objs.iter().any(|o| o.ends_with(":O"))
}

/// A getter on `ns` under `key` that returns `ret`, then `h.v = <read>`.
fn getter_then(ns: &str, key: &str, ret: &str, read: &str) -> String {
    format!(
        "{PRE}Object.defineProperty({ns}, \"{key}\", {{ get: () => {{ mark(); return {ret}; }}, configurable: true }});\n\
         h.v = {read};\n\
         console.log(h.v);\n"
    )
}

/// The named read gives what the getter returns, and the getter's body runs.
#[test]
fn a_named_read_runs_the_own_getter() {
    for (ns, key) in MEMBERS {
        let src = getter_then(ns, key, "o", &format!("({ns} as any).{key}"));
        let pf = facts(&src);
        assert!(runs(&pf, &src, "mark"), "{ns}.{key}: the getter runs");
        assert!(sees_o(&pf), "{ns}.{key}\n{}", pf.dump_text());
    }
}

/// Negative control: the read ends at the realm's value, the getter's body
/// is called inactive (the false fact).
#[test]
fn sabotage_leaves_the_getter_inactive() {
    let src = getter_then("Math", "sign", "o", "(Math as any).sign");
    let pf = facts_with(&src, sabotage());
    assert!(!runs(&pf, &src, "mark"), "{}", pf.dump_text());
}

/// A member call reads the member first (13.3.6.1 EvaluateCall, 7.3.2
/// GetV): the getter runs, and what it returns is called.
#[test]
fn a_member_call_runs_the_own_getter_and_calls_its_result() {
    for (ns, key) in MEMBERS {
        let src = getter_then(
            ns,
            key,
            "function () { mark2(); return o; }",
            &format!("({ns} as any).{key}(1)"),
        );
        // The driver's order: the scan records the replaced member, so the
        // call is lowered as a member call, not as the builtin's own node
        // (`Reflect.ownKeys(x)` is `Expr::ReflectOwnKeys` without it).
        let ast = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
        let mut patched = perry_hir::patched_builtins::PatchedBuiltins::new();
        perry_hir::scan_patched_builtins(&ast, &mut patched);
        perry_hir::set_patched_builtins(std::sync::Arc::new(patched));
        let pf = facts(&src);
        assert!(runs(&pf, &src, "mark"), "{ns}.{key}: the getter runs");
        assert!(runs(&pf, &src, "mark2"), "{ns}.{key}: its result runs");
        assert!(sees_o(&pf), "{ns}.{key}\n{}", pf.dump_text());
        perry_hir::clear_patched_builtins();
    }
}

/// The read forms that are [[Get]] of the key on the object: a constant
/// computed key, a destructuring pattern, an alias of the object, a helper's
/// parameter, `Reflect.get`.
#[test]
fn every_read_form_runs_the_own_getter() {
    for read in [
        "(Math as any)[\"sign\"]",
        "(() => { const { sign } = Math as any; return sign; })()",
        "(() => { const M: any = Math; return M.sign; })()",
        "((m: any) => m.sign)(Math)",
        "Reflect.get(Math, \"sign\")",
    ] {
        let src = getter_then("Math", "sign", "o", read);
        let pf = facts(&src);
        assert!(runs(&pf, &src, "mark"), "{read}: the getter runs");
        assert!(sees_o(&pf), "{read}\n{}", pf.dump_text());
    }
}

/// The define forms that install the accessor.
#[test]
fn every_define_form_installs_the_own_getter() {
    for define in [
        "Object.defineProperty(Math, \"sign\", { get: g, configurable: true });",
        "Object.defineProperties(Math, { sign: { get: g, configurable: true } });",
        "Reflect.defineProperty(Math, \"sign\", { get: g, configurable: true });",
        "const k = \"si\" + \"gn\"; Object.defineProperty(Math, k, { get: g, configurable: true });",
        "for (const k of [\"sign\", \"trunc\"]) Object.defineProperty(Math, k, { get: g, configurable: true });",
        "function install(t: any, k: string) { Object.defineProperty(t, k, { get: g, configurable: true }); } install(Math, \"sign\");",
    ] {
        let src = format!(
            "{PRE}const g = () => {{ mark(); return o; }};\n{define}\n\
             h.v = (Math as any).sign;\nconsole.log(h.v);\n"
        );
        let pf = facts(&src);
        assert!(runs(&pf, &src, "mark"), "{define}: the getter runs");
        assert!(sees_o(&pf), "{define}\n{}", pf.dump_text());
    }
}

/// A read the solve meets before the define (a function declared first,
/// called after it) runs the getter once it is installed.
#[test]
fn a_read_met_before_the_define_runs_the_getter() {
    let src = format!(
        "{PRE}function rd(): any {{ return (Math as any).sign; }}\n\
         h.v = rd();\n\
         Object.defineProperty(Math, \"sign\", {{ get: () => {{ mark(); return o; }}, configurable: true }});\n\
         h.v = rd();\n\
         console.log(h.v);\n"
    );
    let pf = facts(&src);
    assert!(runs(&pf, &src, "mark"), "{}", pf.dump_text());
    assert!(sees_o(&pf), "{}", pf.dump_text());
}

/// The getter runs with the object as receiver (10.1.8.1 step 7).
#[test]
fn the_getter_receiver_is_the_builtin_object() {
    let src = format!(
        "{PRE}(Math as any).cfg = o;\n\
         Object.defineProperty(Math, \"sign\", {{ get: function (this: any) {{ mark(); return this.cfg; }}, configurable: true }});\n\
         h.v = (Math as any).sign;\n\
         console.log(h.v);\n"
    );
    let pf = facts(&src);
    assert!(runs(&pf, &src, "mark"));
    assert!(sees_o(&pf), "{}", pf.dump_text());
}

/// What the getter writes reaches the code that reads it.
#[test]
fn what_the_getter_writes_is_seen() {
    let src = format!(
        "{PRE}Object.defineProperty(Math, \"sign\", {{ get: () => {{ h.v = o; return 5; }}, configurable: true }});\n\
         const x: any = (Math as any).sign;\n\
         console.log(x, h.v);\n"
    );
    let pf = facts(&src);
    assert!(sees_o(&pf), "{}", pf.dump_text());
}

/// An accessor under another key of the object is not the read's.
#[test]
fn a_getter_under_another_key_does_not_run() {
    let src = format!(
        "{PRE}function later() {{ return (Math as any).trunc; }}\n\
         Object.defineProperty(Math, \"trunc\", {{ get: () => {{ mark(); return o; }}, configurable: true }});\n\
         h.v = (Math as any).sign;\n\
         console.log(h.v, later);\n"
    );
    let pf = facts(&src);
    assert!(!runs(&pf, &src, "mark"), "{}", pf.dump_text());
}

/// Control: without a define the member is the realm's value alone, no
/// program object and nothing unknown.
#[test]
fn without_a_define_the_member_is_the_realms_value() {
    for (ns, key) in MEMBERS {
        let src = format!("{PRE}h.v = ({ns} as any).{key};\nconsole.log(h.v);\n");
        let pf = facts(&src);
        let v = field(tmpl(&pf, "H"), "v");
        assert!(
            !v.kind.top && v.kind.objs.is_empty(),
            "{ns}.{key}: {:?}",
            v.kind
        );
        assert!(!runs(&pf, &src, "mark"));
    }
}

/// A store under a global-object key the program owns (a name the realm
/// does not declare, or a realm global function the program stores over)
/// runs the setter defined there (10.1.9.2 OrdinarySetWithOwnDescriptor
/// step 7), through `globalThis` and through the bare name.
#[test]
fn a_global_store_runs_the_own_setter() {
    for (key, store) in [
        ("parseInt", "(globalThis as any).parseInt = o"),
        ("parseInt", "(parseInt as any) = o"),
        ("ownGlobal", "(globalThis as any).ownGlobal = o"),
    ] {
        let src = format!(
            "{PRE}Object.defineProperty(globalThis, \"{key}\", {{ set: (x: any) => {{ mark(); h.v = x; }}, configurable: true }});\n\
             {store};\n\
             console.log(h.v);\n"
        );
        let pf = facts(&src);
        assert!(runs(&pf, &src, "mark"), "{store}\n{}", pf.dump_text());
        assert!(sees_o(&pf), "{store}\n{}", pf.dump_text());
        let pf = facts_with(&src, sabotage());
        assert!(!runs(&pf, &src, "mark"), "sabotage: {store}");
    }
}
