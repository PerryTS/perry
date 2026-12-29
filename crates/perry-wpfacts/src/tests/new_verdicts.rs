//! NEWVERD (DESIGN_SCOPE64 choice (b), owner 2026-11-13): four verdicts
//! that prove a site without a layout slot or a callee body.
//! - Dead: no value reaches the receiver (callee) at the fixpoint of the
//!   inclusion solve, and unknown code cannot enter the body with other
//!   values (an escaped function's parameters and receiver hold ⊤).
//! - IntrinsicCall: a value call whose callee set is exactly one builtin
//!   function object (its [[Call]], ECMA-262 10.3.1).
//! - NsExport: a named read on module namespace exotic objects only, of a
//!   name the module exports itself: the export binding's current value
//!   (10.4.6.8 [[Get]]); the claim is the binding, not a value.
//! - OwnDataOrAbsent: an own data lookup of the receiver or `undefined`:
//!   no accessor, no [[Prototype]] write, the chain proven not to hold the
//!   key (10.1.8.1 OrdinaryGet).
//!   Each has a control that must stay unproven. Verdicts are compared by
//!   their `Debug` name so the module builds before the verdicts exist.
use super::*;

fn one(src: &str) -> ProgramFacts {
    let path = "t.ts".to_string();
    let module = perry_parser::parse_typescript(src, &fixture_source_path(&path)).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &fixture_source_path(&path)).expect("lowers");
    crate::compute(
        &[(path, &hir)],
        &FactsConfig {
            // DECISIONS 217: the Node treatment of a computed or copied
            // `__proto__` key (`--allow-computed-proto-writes`); the default is
            // `tests::computed_proto_writes`.
            computed_proto_writes: true,
            ..FactsConfig::default()
        },
    )
}

fn modules(mods: &[(&str, &str)]) -> ProgramFacts {
    modules_sabotage(mods, None)
}

fn modules_sabotage(mods: &[(&str, &str)], sabotage: Option<&str>) -> ProgramFacts {
    let cfg = FactsConfig {
        sabotage: sabotage.map(str::to_string),
        ..FactsConfig::default()
    };
    modules_with(mods, cfg, |_| {})
}

/// The modules solved under `cfg`, with `edit` run on every import after
/// the `./` resolution.
fn modules_with(
    mods: &[(&str, &str)],
    mut cfg: FactsConfig,
    edit: impl Fn(&mut perry_hir::Import),
) -> ProgramFacts {
    let hirs: Vec<(String, perry_hir::Module)> = mods
        .iter()
        .map(|(name, src)| {
            let path = format!("{name}.ts");
            let module =
                perry_parser::parse_typescript(src, &fixture_source_path(&path)).expect("parses");
            let mut hir = perry_hir::lower_module(&module, name, &fixture_source_path(&path))
                .expect("lowers");
            for imp in &mut hir.imports {
                if let Some(n) = imp.source.strip_prefix("./") {
                    imp.resolved_path = Some(format!("{n}.ts"));
                }
                edit(imp);
            }
            (path, hir)
        })
        .collect();
    // Re-export sources (`export * from "./x"`) resolve as the driver
    // resolves them (`export_sources`).
    for (path, hir) in &hirs {
        for e in &hir.exports {
            let (perry_hir::Export::ReExport { source, .. }
            | perry_hir::Export::ExportAll { source }
            | perry_hir::Export::NamespaceReExport { source, .. }) = e
            else {
                continue;
            };
            if let Some(n) = source.strip_prefix("./") {
                cfg.export_sources
                    .entry(path.clone())
                    .or_default()
                    .insert(source.clone(), format!("{n}.ts"));
            }
        }
    }
    let list: Vec<(String, &perry_hir::Module)> =
        hirs.iter().map(|(p, h)| (p.clone(), h)).collect();
    crate::compute(&list, &cfg)
}

/// The verdict names of the sites of key `key` (`call`: calls, else
/// reads), in source order.
fn names(pf: &ProgramFacts, key: &str, call: bool) -> Vec<String> {
    let mut s: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == key && s.is_call == call && !s.access.is_store())
        .collect();
    s.sort_by_key(|s| (s.module, s.byte_offset));
    let v: Vec<String> = s.iter().map(|s| format!("{:?}", s.verdict)).collect();
    eprintln!("NEWVERD {key} call={call}: {v:?}");
    v
}

fn is(v: &str, want: &str) -> bool {
    v == want || v.starts_with(&format!("{want}("))
}

fn all_pf(pf: &ProgramFacts, src: &str, key: &str, call: bool, want: &str) {
    let v = names(pf, key, call);
    assert!(
        !v.is_empty() && v.iter().all(|v| is(v, want)),
        "{key} call={call}: want {want}, got {v:?}\n{src}\n{}",
        pf.dump_text()
    );
}

fn none_pf(pf: &ProgramFacts, src: &str, key: &str, call: bool, not: &str) {
    let v = names(pf, key, call);
    assert!(
        !v.is_empty() && v.iter().all(|v| !is(v, not)),
        "{key} call={call}: want not {not}, got {v:?}\n{src}\n{}",
        pf.dump_text()
    );
}

fn all(src: &str, key: &str, call: bool, want: &str) {
    all_pf(&one(src), src, key, call, want)
}

fn none(src: &str, key: &str, call: bool, not: &str) {
    none_pf(&one(src), src, key, call, not)
}

// Dead (design fixture A). `C.enabled` is only ever `false`: after
// `if (this.enabled === false) return;` no receiver flows to `.files`.
const DEAD: &str = "const C: any = { enabled: false, files: {} as any, \
    get(k: string) { if (this.enabled === false) return; return this.files[k]; } };\n";

#[test]
fn dead_receiver_never_flows() {
    let src = format!("{DEAD}console.log(C.get(\"a\"));");
    all(&src, "files", false, "Dead");
}

#[test]
fn dead_control_enabled_written() {
    let src = format!("{DEAD}if (process.argv[2]) C.enabled = true;\nconsole.log(C.get(\"a\"));");
    none(&src, "files", false, "Dead");
}

#[test]
fn dead_control_method_given_to_unknown_code() {
    let src = format!(
        "declare function sink(x: any): void;\n{DEAD}sink(C.get);\nconsole.log(C.get(\"a\"));"
    );
    none(&src, "files", false, "Dead");
}

// R-LATE-SLOTS: a key a named store writes after the birth of a literal that
// is evaluated once is a late key of the literal's family: it has a slot,
// the hole until the store runs, and the read is that slot's (`undefined`
// for the hole), not a lookup.
#[test]
fn late_slot_named_store_after_birth() {
    let src = "const a: any = {};\nif (process.argv[2]) a.FOO = \"x\";\nconsole.log(a.FOO);";
    all(src, "FOO", false, "T0Mono");
}

// A key one of the receiver's literals holds from birth and the other never
// gains (no store names it there, so it is no late key of that family): the
// read is own data on the one and absent on the other.
#[test]
fn own_or_absent_key_of_one_of_two_literals() {
    let src = "const o: any = process.argv[2] ? { a: 1, b: 2 } : { b: 3 };\nconsole.log(o.a);";
    all(src, "a", false, "OwnDataOrAbsent");
}

// R-LATE-SLOTS: a data definition under a key of the literal that is no birth
// key (it may meet the key present, which takes the object off its family):
// the literal has no late slots, and the read of its stored key is the own
// data lookup again.
#[test]
fn late_slot_control_data_definition() {
    let src = "const a: any = {};\nif (process.argv[2]) a.FOO = \"x\";\n\
        Object.defineProperty(a, \"BAR\", { value: 1, enumerable: false });\nconsole.log(a.FOO);";
    all(src, "FOO", false, "OwnDataOrAbsent");
}

#[test]
fn own_or_absent_control_object_prototype_written() {
    let src = "(Object.prototype as any).FOO = 1;\nconst a: any = {};\n\
        if (process.argv[2]) a.FOO = \"x\";\nconsole.log(a.FOO);";
    none(src, "FOO", false, "OwnDataOrAbsent");
}

#[test]
fn own_or_absent_control_given_to_unknown_code() {
    let src = "declare function sink(x: any): void;\nconst a: any = {};\n\
        if (process.argv[2]) a.FOO = \"x\";\nsink(a);\nconsole.log(a.FOO);";
    none(src, "FOO", false, "OwnDataOrAbsent");
}

#[test]
fn own_or_absent_control_getter_defined() {
    let src = "const a: any = {};\nif (process.argv[2]) a.FOO = \"x\";\n\
        Object.defineProperty(a, \"FOO\", { get() { return 1; } });\nconsole.log(a.FOO);";
    none(src, "FOO", false, "OwnDataOrAbsent");
}

/// The brief's input-key store: `k` is an unknown string. Without
/// `--allow-computed-proto-writes` the program checks the key (DECISIONS
/// 217): the store runs no `__proto__` setter (B.2.2.1.2) and `a`'s chain
/// stays Object.prototype: `a.FOO` is own data or absent. With the flag the
/// unknown String may be "__proto__": the stored object may be the chain.
#[test]
fn own_or_absent_control_input_key_object_value() {
    let src =
        "const a: any = {};\nconst k = process.argv[2];\na[k] = { n: 1 };\nconsole.log(a.FOO);";
    let path = "t.ts".to_string();
    let module = perry_parser::parse_typescript(src, &fixture_source_path(&path)).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &fixture_source_path(&path)).expect("lowers");
    let checked = crate::compute(&[(path, &hir)], &FactsConfig::default());
    all_pf(&checked, src, "FOO", false, "OwnDataOrAbsent");
    none(src, "FOO", false, "OwnDataOrAbsent");
}

/// KEEP: a key whose known strings include "__proto__" still runs the
/// setter: the chain is the stored value's, not proven absent.
#[test]
fn own_or_absent_control_known_proto_key_object_value() {
    let src = "const a: any = {};\nconst k = process.argv[2] ? \"x\" : \"__proto__\";\na[k] = { n: 1 };\nconsole.log(a.FOO);";
    none(src, "FOO", false, "OwnDataOrAbsent");
}

// IntrinsicCall: a value call whose callee is one intrinsic function object,
// while no unknown code exists.
#[test]
fn intrinsic_call_one_builtin_callee() {
    let src = "const f = Math.sin;\nconst y = f(1);\nconst g = Math.cos;\nconst z = g(2);";
    all(src, "()", true, "IntrinsicCall");
}

/// The program stores another function onto the member: the callee set
/// holds it beside the intrinsic.
#[test]
fn intrinsic_call_control_member_replaced() {
    let src = "if (process.argv[2]) (Math as any).sin = (x: number) => x + 1;\n\
        const f = Math.sin;\nconst y = f(1);";
    none(src, "()", true, "IntrinsicCall");
}

/// A computed store whose key may be `sin` reaches the member too.
#[test]
fn intrinsic_call_control_computed_store() {
    let src = "const k = process.argv[2];\n(Math as any)[k] = (x: number) => x + 1;\n\
        const f = Math.sin;\nconst y = f(1);";
    none(src, "()", true, "IntrinsicCall");
}

/// Unknown code exists, but K8 (owner 2026-11-23) says a call of unknown code
/// holds no realm in whole-program mode and P-N1 that it writes no intrinsic
/// member: the call stays the one intrinsic. (The controls that replace the
/// member are `intrinsic_call_control_member_replaced` and `_computed_store`.)
#[test]
fn intrinsic_call_control_realm_held() {
    let src = "declare function sink(x: any): void;\nsink(0);\n\
        const f = Math.sin;\nconst y = f(1);";
    all(src, "()", true, "IntrinsicCall");
}

// NsExport: a named read on the program's own module namespaces of a name
// the module exports itself.
const NS_A: &str = "export let v = 1;\nexport const w = { n: 2 };\nexport function bump() { v++; }";

#[test]
fn ns_export_own_binding() {
    let main = "import * as ns from \"./a\";\nconst y = ns.v;\nconst z = ns.w;";
    let pf = modules(&[("a", NS_A), ("main", main)]);
    all_pf(&pf, main, "v", false, "NsExport");
    all_pf(&pf, main, "w", false, "NsExport");
}

/// The claim is the binding: `v` reassigned by its module is still read
/// through the binding (10.4.6.8), and unknown code holding the namespace
/// cannot write it (10.4.6.9).
#[test]
fn ns_export_reassigned_and_given_to_unknown_code() {
    let main = "declare function sink(x: any): void;\nimport * as ns from \"./a\";\n\
        sink(ns);\nns.bump();\nconst y = ns.v;";
    let pf = modules(&[("a", NS_A), ("main", main)]);
    all_pf(&pf, main, "v", false, "NsExport");
}

/// The receiver may be an ordinary object: no claim.
#[test]
fn ns_export_control_receiver_may_be_object() {
    let main = "import * as ns from \"./a\";\n\
        const o: any = process.argv[2] ? ns : { v: 3 };\nconst y = o.v;";
    let pf = modules(&[("a", NS_A), ("main", main)]);
    none_pf(&pf, main, "v", false, "NsExport");
}

/// ROW9B: `export *` resolved per ResolveExport (ECMA-262 16.2.1.6.3).
/// A name reached through star exports of two files, one of them through
/// a second star (recursive), and a local export that shadows a star one.
#[test]
fn ns_export_star_reexport() {
    let main = "import * as ns from \"./a\";\nconst y = ns.u;\nconst z = ns.t;\nconst q = ns.s;";
    let pf = modules(&[
        ("d", "export const t = 5;"),
        ("b", "export const u = 4;\nexport const s = 1;"),
        ("c", "export * from \"./d\";"),
        (
            "a",
            "export * from \"./b\";\nexport * from \"./c\";\nexport const s = 2;",
        ),
        ("main", main),
    ]);
    all_pf(&pf, main, "u", false, "NsExport");
    all_pf(&pf, main, "t", false, "NsExport");
    all_pf(&pf, main, "s", false, "NsExport");
}

/// The same binding through two star paths (a diamond) is one binding.
#[test]
fn ns_export_star_diamond() {
    let main = "import * as ns from \"./a\";\nconst y = ns.u;";
    let pf = modules(&[
        ("d", "export const u = 4;"),
        ("b", "export * from \"./d\";"),
        ("c", "export * from \"./d\";"),
        ("a", "export * from \"./b\";\nexport * from \"./c\";"),
        ("main", main),
    ]);
    all_pf(&pf, main, "u", false, "NsExport");
}

/// Two star sources with different bindings of `u`: ambiguous, the name is
/// no export of `a` (`ns.u` is undefined): no claim.
#[test]
fn ns_export_control_star_ambiguous() {
    let main = "import * as ns from \"./a\";\nconst y = ns.u;";
    let pf = modules(&[
        ("b", "export const u = 4;"),
        ("c", "export const u = 5;"),
        ("a", "export * from \"./b\";\nexport * from \"./c\";"),
        ("main", main),
    ]);
    none_pf(&pf, main, "u", false, "NsExport");
}

/// `export *` never re-exports `default`: no claim.
#[test]
fn ns_export_control_star_default() {
    let main = "import * as ns from \"./a\";\nconst y = ns.default;";
    let pf = modules(&[
        ("b", "export default 4;"),
        ("a", "export * from \"./b\";"),
        ("main", main),
    ]);
    none_pf(&pf, main, "default", false, "NsExport");
}

/// Cyclic star exports terminate: a name one of them exports is proven, a
/// name neither exports is not.
#[test]
fn ns_export_star_cycle() {
    let main = "import * as ns from \"./a\";\nconst y = ns.u;\nconst z = ns.w;";
    let pf = modules(&[
        ("b", "export * from \"./a\";\nexport const u = 4;"),
        ("a", "export * from \"./b\";"),
        ("main", main),
    ]);
    all_pf(&pf, main, "u", false, "NsExport");
    none_pf(&pf, main, "w", false, "NsExport");
}

// Rule R-NS-GET (ECMA-262 10.4.6.8): a namespace read of a name bound to
// one binding is that binding's value: no `undefined`, no prototype chain.
// The read `y.n` is proven only when `y` holds the object alone.
#[test]
fn ns_get_bound_export_reads_the_binding() {
    let main = "import * as ns from \"./a\";\nconst y = ns.w;\nconst z = y.n;";
    let pf = modules(&[("a", "export const w = { n: 2 };"), ("main", main)]);
    all_pf(&pf, main, "n", false, "T0Mono");
}

/// Through `export *` (one binding): the binding's value.
#[test]
fn ns_get_star_binding() {
    let main = "import * as ns from \"./a\";\nconst y = ns.w;\nconst z = y.n;";
    let pf = modules(&[
        ("b", "export const w = { n: 2 };"),
        ("a", "export * from \"./b\";"),
        ("main", main),
    ]);
    all_pf(&pf, main, "n", false, "T0Mono");
}

/// Two star sources bind `w` differently: no export, `ns.w` is undefined.
#[test]
fn ns_get_control_star_ambiguous_keeps_undefined() {
    let main = "import * as ns from \"./a\";\nconst y = ns.w;\nconst z = y.n;";
    let pf = modules(&[
        ("b", "export const w = { n: 2 };"),
        ("c", "export const w = { n: 3 };"),
        ("a", "export * from \"./b\";\nexport * from \"./c\";"),
        ("main", main),
    ]);
    none_pf(&pf, main, "n", false, "T0Mono");
}

/// A name the module does not export: `undefined`.
#[test]
fn ns_get_control_missing_name_keeps_undefined() {
    let main = "import * as ns from \"./a\";\nconst y: any = (ns as any).q;\nconst z = y.n;";
    let pf = modules(&[("a", "export const w = { n: 2 };"), ("main", main)]);
    none_pf(&pf, main, "n", false, "T0Mono");
}

// Rule R-NS-VAR-EARLY (16.2.1.5.3): an importer on a module-graph cycle
// can read an export before the exporting body ran. A `var` (or the
// synthetic binding of `export default <expr>`) is `undefined` then; a
// `let` / `const` throws, it never reads `undefined`.
// The checks look at the receiver of `y.n`: it holds `undefined` when the
// rule adds it. The verdict alone does not show it, since a nullish
// receiver is the read's TypeError path and stays T0Mono beside one class.
// The program's entry: a module no other imports (a cycle has none).
const ENTRY: &str = "import \"./main\";";
const CYCLE_MAIN: &str = "import * as ns from \"./a\";\nexport function g() {}\n\
    const y = ns.w;\nconst z = y.n;";

/// Per read `y.n` (key `n`), in source order: may its receiver be
/// `undefined`? Every read is T0Mono, also with `undefined` beside the
/// object.
fn n_receiver_undefined(pf: &ProgramFacts, src: &str) -> Vec<bool> {
    all_pf(pf, src, "n", false, "T0Mono");
    let mut s: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "n" && !s.is_call && !s.access.is_store())
        .collect();
    s.sort_by_key(|s| (s.module, s.byte_offset));
    s.iter()
        .map(|s| s.receiver_prims & crate::model::prim::UNDEF != 0)
        .collect()
}

#[test]
fn ns_var_early_cycle_var_keeps_undefined() {
    let a = "import { g } from \"./main\";\ng;\nexport var w = { n: 2 };";
    let pf = modules(&[("a", a), ("main", CYCLE_MAIN), ("entry", ENTRY)]);
    assert_eq!(n_receiver_undefined(&pf, CYCLE_MAIN), [true]);
}

/// Negative control: with the rule's `undefined` dropped
/// (`PERRY_FACTS_SABOTAGE=nsvarearly`) the cycle `var` read (wrongly)
/// holds the object alone: the test above checks the rule.
#[test]
fn ns_var_early_sabotage_drops_the_undefined() {
    let a = "import { g } from \"./main\";\ng;\nexport var w = { n: 2 };";
    let pf = modules_sabotage(
        &[("a", a), ("main", CYCLE_MAIN), ("entry", ENTRY)],
        Some("nsvarearly"),
    );
    assert_eq!(n_receiver_undefined(&pf, CYCLE_MAIN), [false]);
}

#[test]
fn ns_var_early_cycle_const_and_let_read_the_binding() {
    for decl in ["const", "let"] {
        let a = format!("import {{ g }} from \"./main\";\ng;\nexport {decl} w = {{ n: 2 }};");
        let pf = modules(&[("a", &a), ("main", CYCLE_MAIN), ("entry", ENTRY)]);
        assert_eq!(n_receiver_undefined(&pf, CYCLE_MAIN), [false], "{decl}");
    }
}

/// No cycle: the `var` runs before its importer reads it.
#[test]
fn ns_var_early_acyclic_var_reads_the_binding() {
    let main = "import * as ns from \"./a\";\nconst y = ns.w;\nconst z = y.n;";
    let pf = modules(&[("a", "export var w = { n: 2 };"), ("main", main)]);
    assert_eq!(n_receiver_undefined(&pf, main), [false]);
}

/// A cycle through a re-export source counts too; so does `export default
/// <expr>` (its synthetic binding).
#[test]
fn ns_var_early_default_expr_and_reexport_cycle() {
    let main = "import * as ns from \"./a\";\nexport const k = 1;\n\
        const y = ns.default;\nconst z = y.n;";
    let a = "export { k } from \"./main\";\nexport default { n: 2 };";
    let pf = modules(&[("a", a), ("main", main), ("entry", ENTRY)]);
    assert_eq!(n_receiver_undefined(&pf, main), [true]);
    let pf = modules(&[
        ("a", "export default { n: 2 };"),
        ("main", main),
        ("entry", ENTRY),
    ]);
    assert_eq!(n_receiver_undefined(&pf, main), [false]);
}

/// An import that resolves to nothing (an optional `require('pg-native')`
/// in a `try`) throws when it runs: it closes no cycle. One of an
/// interpreted module outside the program may import any module: it does.
#[test]
fn ns_var_early_unresolved_import_closes_no_cycle() {
    let main = "import * as ns from \"./a\";\nconst y = ns.w;\nconst z = y.n;";
    let a = "import * as p from \"pg-native\";\nexport var w = { n: 2 };\nexport const q = p;";
    let pf = modules(&[("a", a), ("main", main)]);
    assert_eq!(n_receiver_undefined(&pf, main), [false]);
    let pf = modules_with(&[("a", a), ("main", main)], FactsConfig::default(), |imp| {
        if imp.source == "pg-native" {
            imp.resolved_path = Some("/outside/pg-native.js".into());
            imp.module_kind = perry_hir::ModuleKind::Interpreted;
        }
    });
    assert_eq!(n_receiver_undefined(&pf, main), [true]);
}

/// R-NS-GET and R-NS-VAR-EARLY do not depend on the worklist order: a
/// namespace program with a cycle `var`, a cycle `const`, a star source and
/// an acyclic `var` gives the same order-free dump (ORDERFIX1) under FIFO,
/// LIFO and seeded shuffles.
#[test]
fn ns_get_and_var_early_do_not_depend_on_the_worklist_order() {
    use crate::model::WlOrder;
    let mods: &[(&str, &str)] = &[
        (
            "a",
            "import { g } from \"./main\";\ng;\nexport var w = { n: 2 };\n\
             export const c = { n: 3 };\nexport * from \"./b\";",
        ),
        ("b", "export var s = { n: 4, m() { return 1; } };"),
        ("d", "export var v = { n: 5 };\nexport default { n: 6 };"),
        (
            "main",
            "import * as ns from \"./a\";\nimport * as nd from \"./d\";\n\
             export function g() {}\nconst y = [ns.w, ns.c, ns.s, nd.v, nd.default];\n\
             for (const o of y) console.log(o.n);\nconsole.log(ns.s.m(), ns.w.n, nd.default.n);",
        ),
        ("entry", ENTRY),
    ];
    let solve = |order| {
        let cfg = FactsConfig {
            wl_order: Some(order),
            ..FactsConfig::default()
        };
        let dump = modules_with(mods, cfg, |_| {}).dump_text();
        super::order_independence::order_free(&dump)
    };
    let fifo = solve(WlOrder::Fifo);
    assert!(fifo.lines().any(|l| l.starts_with("S ")), "no sites");
    for order in [
        WlOrder::Lifo,
        WlOrder::Shuffle(1),
        WlOrder::Shuffle(2),
        WlOrder::Shuffle(3),
    ] {
        assert!(fifo == solve(order), "FIFO and {order:?} differ");
    }
}

#[test]
fn native_dispatch_imported_binding_needs_single_program_target() {
    let classes = "export class P { m() {return 7;} } export class Q { m() {return 8;} }";
    for (init, direct) in [
        ("new P()", true),
        ("process.argv.length > 5 ? new P() : new Q()", false),
    ] {
        let main =
            format!("import {{P,Q}} from './classes'; const p = {init}; console.log(p.m());");
        let pf = modules(&[("classes", classes), ("main", &main)]);
        let site = pf
            .sites
            .iter()
            .find(|s| s.is_call && s.key == "m")
            .expect("live method call");
        assert_eq!(
            !site.dispatch_obligation().unwrap().redispatch,
            direct,
            "{}",
            pf.dump_text()
        );
        if direct {
            assert_eq!(site.target_fns.len(), 1);
        }
    }
}

fn assert_imported_call_redispatches(setup: &str) {
    let main = format!("import {{P}} from './classes'; {setup} p.m();");
    let pf = modules(&[
        ("classes", "export class P { m() {return 7;} }"),
        ("main", &main),
    ]);
    let mut sites = pf
        .sites
        .iter()
        .filter(|s| s.is_call && s.key == "m")
        .peekable();
    assert!(sites.peek().is_some(), "missing imported call: {main}");
    assert!(
        sites.all(|s| s.dispatch_obligation().unwrap().redispatch),
        "{main}\n{}",
        pf.dump_text()
    );
}

#[test]
fn native_dispatch_imported_instance_own_method_write() {
    assert_imported_call_redispatches("const p = new P(); p.m = () => 9;");
}

#[test]
fn native_dispatch_imported_instance_prototype_method_write() {
    assert_imported_call_redispatches("const p = new P(); P.prototype.m = () => 9;");
}

#[test]
fn native_dispatch_imported_instance_mutable_binding() {
    assert_imported_call_redispatches("let p = new P();");
}
