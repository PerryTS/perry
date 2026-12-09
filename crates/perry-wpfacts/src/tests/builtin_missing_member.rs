//! Missing members call only values supplied by the program.
use super::*;

fn check(body: &str, proven: bool) {
    check_at(body, "o.field", "field", proven);
}

fn check_at(body: &str, observe: &str, key: &str, proven: bool) {
    let src = [
        r#"
declare function external(x: any): void;
declare function unknown(): any;
const o: any = { field: 1 };
const N: any = Object;
function g(p: any) { p.field = 2; external(p); }
"#,
        body,
        &format!("\nconsole.log({observe}); // OBSERVE\n"),
    ]
    .concat();
    let marker = src.find("// OBSERVE").unwrap();
    let start = src[..marker].rfind('\n').unwrap() as u32;
    let pf = facts_with(&src, interp_cfg());
    let sites: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| !s.is_call && s.key == key && (start..marker as u32).contains(&s.byte_offset))
        .collect();
    assert_eq!(
        sites.len(),
        1,
        "missing named observation: {}",
        pf.dump_text()
    );
    assert_eq!(
        !matches!(sites[0].verdict, Verdict::No(_)),
        proven,
        "{body}\n{:?}\n{}",
        sites[0].verdict,
        pf.dump_text()
    );
}

#[test]
fn string_or_object_prototype_method_missing_last_index_of() {
    check(
        r#"const dict: any = { text: "text" };
const str = dict[process.argv[2]];
str.lastIndexOf(o, 0);"#,
        true,
    );
}

#[test]
fn array_or_object_constructor_missing_for_each() {
    check_at(
        r#"o.result = { value: 1 };
const original: any = process.argv[2] ? [o.result] : Object;
original.forEach((value: any) => { o.result = value; });"#,
        "o.result.value",
        "value",
        true,
    );
}

#[test]
fn namespace_missing_member_does_not_escape_argument() {
    check("const M: any = Math; M.zzNoSuchMember(o);", true);
    check("N.zzNoSuchMember(o);", true);
}

#[test]
fn namespace_program_store_is_called() {
    check("Object.zap = g; N.zap(o);", false);
}

#[test]
fn namespace_inherited_program_store_is_called() {
    for parent in ["Function.prototype", "Object.prototype"] {
        for call in ["N.zap(o);", "const r = N.zap; r(o);"] {
            check(&format!("{parent}.zap = g; {call}"), true);
        }
    }
}

#[test]
fn namespace_unknown_key_store_is_called() {
    check("Object[process.argv[2]] = g; N.zap(o);", false);
    // A store into ⊤ writes a built-in object only once that object, or the
    // global object, was handed to unknown code (`native_protocol::written_by`,
    // `top_store_handed_builtins`): `Object` was not, `N.zap` stays absent.
    check("unknown()[process.argv[2]] = g; N.zap(o);", true);
}

#[test]
fn namespace_accessors_are_called() {
    check(
        "Object.defineProperty(Object, 'zap', { get() { return g; } }); N.zap(o);",
        false,
    );
    check("N.__defineGetter__('zap', () => g); N.zap(o);", false);
}

#[test]
fn namespace_replaced_chain_is_called() {
    check(
        "Object.setPrototypeOf(Object, { zap: g }); N.zap(o);",
        false,
    );
    check("Object.__proto__ = { zap: g }; N.zap(o);", false);
}

/// Interpreted code writes no builtin member, a realm-declared global such as
/// `Object` included (owner rule 2026-11-29), so
/// `N.zap` stays absent and the call throws; what it may write is what it is
/// handed. A direct eval is handed the module scope: it may write `o.field`
/// itself. A `Function` body runs as global code and sees no module binding.
#[test]
fn dynamic_code_writes_only_what_it_is_handed() {
    check("eval(process.argv[2]); N.zap(o);", false);
    check("new Function(process.argv[2])(); N.zap(o);", true);
    // A global the realm does not declare is the program's own: interpreted
    // code holding the global object may replace it.
    check(
        "(globalThis as any).P = N; new Function(process.argv[2])(); (globalThis as any).P.zap(o);",
        false,
    );
}

/// A namespace handed to code the program does not see gains no member:
/// whole program that code is the runtime and the host, which add no
/// property to an intrinsic (owner premise 2026-11-19, `escape_writes`), or
/// interpreted code, which writes no builtin member either (owner rule
/// 2026-11-29). `N.zap` is absent, the call throws and `o` reaches no one.
#[test]
fn published_namespace_gains_no_member() {
    check("external(N); N.zap(o);", true);
}

#[test]
fn declared_and_undescribed_namespace_keep_their_models() {
    check(
        "Object.assign(o, { get field() { g(o); return 2; } });",
        false,
    );
    // REALMVAL: `process` declares no `zap` and the program stores none:
    // the call has no callee (TypeError), `o` reaches no one.
    check("const P: any = process; P.zap(o);", true);
}

fn natives(body: &str, proven: bool) {
    for f in ["[1].map", "Object.prototype.hasOwnProperty"] {
        check(&format!("const f: any = {f}; {body}"), proven);
    }
}

#[test]
fn native_missing_member_does_not_escape_argument() {
    natives("f.zzNoSuchMember(o);", true);
}

#[test]
fn native_program_store_is_called() {
    natives("f.zap = g; f.zap(o);", false);
}

#[test]
fn native_alias_store_is_called() {
    check("const s = new Set(); const f: any = s.keys; const alias: any = s.values; alias.zap = g; f.zap(o);", false);
}

#[test]
fn native_inherited_program_stores_are_called() {
    // DEC 250: adds throw. The call must agree with the read even where
    // Native::Member conservatively keeps that read open.
    for (f, proven) in [
        ("[1].map", false),
        ("Object.prototype.hasOwnProperty", true),
    ] {
        for parent in ["Function.prototype", "Object.prototype"] {
            for call in ["f.zap(o);", "const r = f.zap; r(o);"] {
                check(
                    &format!("const f: any = {f}; {parent}.zap = g; {call}"),
                    proven,
                );
            }
        }
    }
}

#[test]
fn native_replaced_chain_is_called() {
    natives("Object.setPrototypeOf(f, { zap: g }); f.zap(o);", false);
    natives("f.__proto__ = { zap: g }; f.zap(o);", false);
}

#[test]
fn native_accessors_are_called() {
    natives(
        "Object.defineProperty(f, 'zap', { get() { return g; } }); f.zap(o);",
        false,
    );
    natives(
        "Object.defineProperty(Function.prototype, 'zap', { get() { return g; } }); f.zap(o);",
        false,
    );
    natives("f.__defineGetter__('zap', () => g); f.zap(o);", false);
}

#[test]
fn native_unknown_key_stores_are_called() {
    natives("f[process.argv[2]] = g; f.zap(o);", false);
    // A store into ⊤ writes a built-in object only once that object, or the
    // global object, was handed to unknown code (`native_protocol::written_by`):
    // `hasOwnProperty` was not, `f.zap` stays absent.
    check(
        "const f: any = Object.prototype.hasOwnProperty; unknown()[process.argv[2]] = g; f.zap(o);",
        true,
    );
    // `[1].map` alike: a store into ⊤ writes no built-in function, also with
    // interpreted code that may run (owner rule 2026-11-29: it never weakens
    // a fact).
    check(
        "const f: any = [1].map; unknown()[process.argv[2]] = g; f.zap(o);",
        true,
    );
}

/// A builtin function handed to code the program does not see gains no
/// member, as a namespace does not (`published_namespace_gains_no_member`).
#[test]
fn published_native_gains_no_member() {
    natives("external(f); f.zap(o);", true);
}

#[test]
fn native_declared_members_keep_their_models() {
    let has_own = "const f: any = Object.prototype.hasOwnProperty;";
    check(
        &format!("{has_own} f.call(o, {{ toString() {{ g(o); return 'x'; }} }});"),
        false,
    );
    check(
        &format!("{has_own} f.bind(o)({{ toString() {{ g(o); return 'x'; }} }});"),
        false,
    );
    // `map` is generic over `this`: it runs its callback over the
    // receiver's elements (one is `o`); on `o` (no `length`: 0) with a
    // callback that is no function it throws before it runs anything
    // (ECMA-262 23.1.3.21 step 3).
    let map = "const f: any = [1].map;";
    check(
        &format!("{map} f.call({{ length: 1, 0: o }}, (x: any) => g(x));"),
        false,
    );
    check(
        &format!("{map} f.bind({{ length: 1, 0: o }})((x: any) => g(x));"),
        false,
    );
    check(
        &format!("{map} f.call(o, {{ toString() {{ g(o); return 'x'; }} }});"),
        true,
    );
    natives(
        "f.hasOwnProperty({ toString() { external(o); return 'x'; } });",
        false,
    );
}

#[test]
fn anonymous_native_keeps_its_model() {
    check(
        "const f = Object.getOwnPropertyDescriptor(unknown(), 'x').get; f.zap(o);",
        false,
    );
}

#[test]
fn direct_namespace_form_retains_hir_dispatch() {
    // member_tail.rs:129 collapses direct static-call receivers to the
    // intrinsic sentinel; an undescribed receiver keeps today's path.
    // Neither declares the member and nothing writes it (interpreted code
    // writes no builtin, owner 2026-11-29): the call throws, `o` reaches no
    // code.
    check("Math.zzNoSuchMember(o);", true);
    check("Object.zzNoSuchMember(o);", true);
}

#[test]
fn stored_members_keep_the_receiver_as_this() {
    check(
        "N.arg = o; N.zap = function() { g(this.arg); }; N.zap();",
        false,
    );
    natives(
        "f.arg = o; f.zap = function() { g(this.arg); }; f.zap();",
        false,
    );
}

/// SEEDK: `Object[Symbol.iterator]` is a named member of the described
/// namespace: absent on Object, Function.prototype and Object.prototype, so
/// iterating the namespace throws (GetIterator) and nothing unknown runs.
fn sym_iter(setup: &str, iterated: &str, proven: bool) {
    check_at(
        &format!(
            "{setup}\no.result = {{ value: 1 }};
const original: any = {iterated};
for (const value of original) {{ o.result = value; }}"
        ),
        "o.result.value",
        "value",
        proven,
    );
}

#[test]
fn namespace_symbol_iterator_absent_runs_nothing() {
    for iterated in ["N", "Function", "Object.prototype.hasOwnProperty"] {
        sym_iter("", iterated, true);
    }
}

/// Controls: every way a program adds `@@iterator` to the namespace keeps
/// the call on what it added (the generator yields an unknown value).
#[test]
fn namespace_symbol_iterator_program_added_is_called() {
    let r#gen = "function* () { yield unknown(); }";
    for setup in [
        format!("(Object as any)[Symbol.iterator] = {gen};"),
        format!("(Object as any)[process.argv[3]] = {gen};"),
        format!("Object.defineProperty(Object, Symbol.iterator, {{ get() {{ return {gen}; }} }});"),
        format!("Object.setPrototypeOf(Object, {{ [Symbol.iterator]: {gen} }});"),
        "eval(process.argv[3]);".to_string(),
    ] {
        sym_iter(&setup, "N", false);
    }
    // Handed to code the program does not see, `Object` gains no @@iterator
    // (`published_namespace_gains_no_member`): GetIterator throws.
    sym_iter("external(N);", "N", true);
    // A store into ⊤ writes a built-in object only once that object, or the
    // global object, was handed to unknown code (`native_protocol::written_by`):
    // `Object` was not, so it gains no @@iterator.
    sym_iter(&format!("unknown()[Symbol.iterator] = {gen};"), "N", true);
}

/// The `RegExp` constructor owns its realm declaration only (`length`,
/// `name`, `prototype`, `escape`, `@@species`), then `Function.prototype`'s
/// chain: no `@@iterator`, so GetIterator throws (7.4.3) and nothing runs.
/// A program store of `@@iterator` on it is called as it is.
#[test]
fn regexp_namespace_symbol_iterator_absent_runs_nothing() {
    sym_iter("", "RegExp", true);
    sym_iter(
        "(RegExp as any)[Symbol.iterator] = function* () { yield unknown(); };",
        "RegExp",
        false,
    );
}

/// The source paths of the builtin summaries `builtins.rs` declares, by
/// which a birth injection is booked to an opaque builtin.
const BUILTIN_SUMMARY_FILES: [&str; 8] = [
    "src/builtins.rs",
    "src/builtins/call_effects/",
    "src/builtins/intrinsic/",
    "src/builtins/namespace_calls/",
    "src/builtins/namespace_lookup.rs",
    "src/builtins/namespace_members/",
    "src/builtins/promise_settle.rs",
    "src/builtins/proto_chain/",
];

/// The callees of the iteration call of `for (const v of N)`, as the solve
/// records them: an opaque builtin summary run for the call (the census'
/// builtin injections at a call) and an unknown callee (`unknown-call`).
/// The iteration protocol's calls are the program's only calls.
fn iteration_callees(iterated: &str) -> Vec<String> {
    let src =
        format!("const it: any = {iterated};\nfor (const value of it) {{ value.field = 1; }}\n");
    let cfg = FactsConfig {
        diagnostics: true,
        birth_census: true,
        ..Default::default()
    };
    let pf = facts_with(&src, cfg);
    let field = |l: &str, k: &str| {
        let s = l.find(&format!("\"{k}\":"))? + k.len() + 3;
        Some(
            l[s..]
                .split([',', '}'])
                .next()?
                .trim_matches('"')
                .to_string(),
        )
    };
    let lines = pf.diagnostics.iter().flat_map(|(_, l)| l);
    let mut callees: Vec<String> = lines
        .filter_map(|l| {
            if l.starts_with("{\"record\":\"unknown-call\"") {
                Some(format!("unknown callee (call {})", field(l, "call")?))
            } else if l.starts_with("{\"record\":\"birth-injection\"")
                && BUILTIN_SUMMARY_FILES
                    .iter()
                    .any(|f| field(l, "injector").is_some_and(|i| i.contains(f)))
                && field(l, "call")? != u32::MAX.to_string()
            {
                Some(format!("opaque builtin: {}", field(l, "why")?))
            } else {
                None
            }
        })
        .collect();
    callees.sort();
    callees.dedup();
    callees
}

/// Fact level: the iteration call of a described namespace has no callee
/// (GetIterator throws: no unknown callee, no opaque summary). `RegExp`'s
/// statics are its realm declaration, which holds no `@@iterator`.
#[test]
fn namespace_iteration_call_callee_set() {
    for ns in [
        "Object",
        "Function",
        "Object.prototype.hasOwnProperty",
        "RegExp",
    ] {
        let c = iteration_callees(ns);
        assert!(c.is_empty(), "{ns}: {c:?}");
    }
}

#[test]
fn an_own_function_under_an_absent_collection_member_runs() {
    check(
        "const s: any = new Set(); s.get = g; const f = s.get; f(o);",
        false,
    );
}

/// A Date owns no property (21.4.5): a member `Date.prototype` does not own
/// and no prototype of its chain declares reads `undefined` (10.1.8.1), never
/// the opaque builtin function, so calling it calls nothing that
/// gets the argument (workbench: `uri.scheme.toLowerCase()` on a Date).
#[test]
fn date_absent_member_reads_undefined() {
    check(
        "const d: any = new Date(); const s: any = d.zzScheme; s(o);",
        true,
    );
}

#[test]
fn date_own_store_is_called() {
    check(
        "const d: any = new Date(); d.zzScheme = g; d.zzScheme(o);",
        false,
    );
}

#[test]
fn date_prototype_store_is_called() {
    check(
        "const d: any = new Date(); (Date.prototype as any).zap = g; d.zap(o);",
        false,
    );
}
