use std::sync::Arc;

use perry_diagnostics::SourceCache;
use perry_parser::parse_typescript_with_cache;

use super::*;
use crate::ir::{Expr, Stmt};
use crate::lower_module;

fn scan(src: &str) -> PatchedBuiltins {
    let mut cache = SourceCache::new();
    let parsed = parse_typescript_with_cache(src, "test.ts", &mut cache).expect("parse");
    let mut out = PatchedBuiltins::new();
    scan_module(&parsed.module, &mut out);
    out
}

/// The entries besides what the program hands on and what it stores through
/// a value nobody follows.
fn patches(set: &PatchedBuiltins) -> usize {
    set.iter()
        .filter(|(ns, _)| {
            ![reach::HANDED_ON, stores::STORED, STATIC_ESCAPED].contains(&ns.as_str())
                && !ns.starts_with(STATIC_HOLDER)
        })
        .count()
}

fn pair(r: &str, m: &str) -> (String, String) {
    (r.to_string(), m.to_string())
}

// The scanner also carries array-iteration safety facts in a pseudo-namespace.
// These are distinct from a patch to a named namespace/prototype member.
fn assert_array_iteration_facts(set: &PatchedBuiltins, expected: &[&str]) {
    let facts: Vec<_> = set
        .iter()
        .filter(|(namespace, _)| namespace == ARRAY_ITERATION)
        .map(|(_, member)| member.as_str())
        .collect();
    assert_eq!(facts, expected, "{set:?}");
}

#[test]
fn scans_member_writes_on_namespaces() {
    let s = scan(
        r#"
        console.log = () => {};
        (Math as any)["max"] = () => 0;
        globalThis.JSON.stringify = () => "";
        Object.defineProperty(Reflect, "ownKeys", { value: () => [] });
        Object.assign(Number, { isNaN() { return false; } });
        "#,
    );
    assert!(s.contains(&pair("console", "log")));
    assert!(s.contains(&pair("Math", "max")));
    assert!(s.contains(&pair("JSON", "stringify")));
    assert!(s.contains(&pair("Reflect", "ownKeys")));
    assert!(s.contains(&pair("Number", "isNaN")));
    assert_array_iteration_facts(&s, &["elements", "write"]);
    assert_eq!(
        s.iter()
            .filter(|(ns, _)| {
                ![
                    ARRAY_ITERATION,
                    NS_ESCAPED,
                    STATIC_ESCAPED,
                    reach::HANDED_ON,
                    stores::STORED,
                ]
                .contains(&ns.as_str())
                    && !ns.starts_with(STATIC_HOLDER)
            })
            .count(),
        5,
        "{s:?}"
    );
}

#[test]
fn an_optional_chain_names_the_same_receiver() {
    for (src, receiver, member) in [
        ("delete globalThis?.JSON.parse;", "JSON", "parse"),
        ("delete globalThis?.Math?.max;", "Math", "max"),
        (
            "Object.assign(globalThis?.JSON, { parse() {} });",
            "JSON",
            "parse",
        ),
        ("delete Array?.prototype.map;", "Array.prototype", "map"),
    ] {
        let set = scan(src);
        assert!(set.contains(&pair(receiver, member)), "{src}: {set:?}");
    }
}

#[test]
fn dynamic_key_and_whole_namespace_writes_are_wildcards() {
    let s = scan(
        r#"
        for (const m of ["log", "error"]) (console as any)[m] = () => {};
        globalThis.JSON = { parse: () => 1 } as any;
        "#,
    );
    assert!(s.contains(&pair("console", ANY_MEMBER)));
    assert!(s.contains(&pair("JSON", ANY_MEMBER)));
}

#[test]
fn prototype_writes_are_not_namespace_patches() {
    let s = scan(
        r#"
        Array.prototype.join = function () { return "J"; };
        Object.defineProperty(String.prototype, "trim", { value: () => "" });
        "#,
    );
    assert!(!s.contains(&pair("Array", "join")), "{s:?}");
    assert!(!s.contains(&pair("Array", ANY_MEMBER)), "{s:?}");
    assert!(!s.iter().any(|(ns, _)| ns.starts_with("String")), "{s:?}");
}

#[test]
fn scans_builtin_prototype_method_writes() {
    let s = scan(
        r#"
        Array.prototype.push = function () { return 0; };
        (Map.prototype as any)["get"] = () => 1;
        globalThis.Function.prototype.bind = function () { return this; };
        Object.defineProperty(Set.prototype, "add", { value: () => 0 });
        String.prototype.trim = () => "";
        class Foo {}
        (Foo.prototype as any).push = () => 0;
        "#,
    );
    assert!(s.contains(&pair("Array.prototype", "push")));
    assert!(s.contains(&pair("Map.prototype", "get")));
    assert!(s.contains(&pair("Function.prototype", "bind")));
    assert!(s.contains(&pair("Set.prototype", "add")));
    assert_array_iteration_facts(&s, &["elements", "write"]);
    assert_eq!(patches(&s), 6, "{s:?}");
    assert_eq!(
        patched_prototype_methods(&s),
        vec![
            "add",
            "bind",
            "get",
            "push",
            ARRAY_ITERATOR_WRITABLE,
            ARRAY_ELEMENT_DESCRIPTORS
        ]
    );
}

#[test]
fn write_through_a_prototype_alias_is_a_patch() {
    let s = scan(
        r#"
        const AP: any = Array.prototype;
        AP.push = function () { return 0; };
        const o: any = {};
        o.pop = () => 0;
        "#,
    );
    assert!(s.contains(&pair("Array.prototype", "push")), "{s:?}");
    assert_eq!(patches(&s), 1, "{s:?}");
}

#[test]
fn numeric_key_prototype_write_is_an_index_not_every_method() {
    let s = scan(
        r#"
        Object.defineProperty(Array.prototype, 7, { get() { return 1; }, configurable: true });
        (Array.prototype as any)[3] = 1;
        "#,
    );
    assert_array_iteration_facts(&s, &["elements", "write"]);
    assert_eq!(s.len(), 2, "no named method was patched: {s:?}");
}

#[test]
fn dynamic_key_prototype_write_patches_every_method() {
    let s = scan(
        r#"
        const k = "push";
        (Array.prototype as any)[k] = () => 0;
        "#,
    );
    assert!(s.contains(&pair("Array.prototype", ANY_MEMBER)), "{s:?}");
    assert_eq!(
        patched_prototype_methods(&s),
        vec![ANY_MEMBER, ARRAY_ITERATOR_WRITABLE]
    );
}

#[test]
fn reads_and_ordinary_objects_are_not_patches() {
    let s = scan(
        r#"
        const f = console.log;
        const o = { log() {} };
        o.log = () => {};
        Math.max(1, 2);
        process.stdout.write = (() => true) as any;
        (globalThis as any)["x"] = 1;
        Object.assign(globalThis, { foo: 1 });
        "#,
    );
    assert_array_iteration_facts(&s, &["write"]);
    // NXCALL3: `process.stdout.write = f` is a store into node:process.
    assert!(s.contains(&pair("node:process", "stdout.write")), "{s:?}");
    assert_eq!(
        patches(&s),
        2,
        "ordinary writes add no namespace/prototype patch: {s:?}"
    );
}

#[cfg(not(feature = "native-frontend-host"))]
/// DEC 255: a store into the global object under a key the scan cannot read
/// may rebind any namespace. It records the global pseudo-namespace (not
/// "every namespace replaced"), and every direct namespace call is GUARDED on
/// `Pristine(ns)`: the intrinsic stays behind the runtime's bit.
#[test]
fn non_static_global_store_guards_namespace_calls() {
    for src in [
        "const k: any = process.argv[2]; (globalThis as any)[k] = {};",
        "Object.assign(globalThis, (process as any).shims);",
        "const k: any = process.argv[2]; Object.defineProperty(globalThis, k, { value: 1 });",
        "const k: any = process.argv[2]; Reflect.set(globalThis, k, 1);",
        "const k: any = process.argv[2]; [(globalThis as any)[k]] = [1];",
    ] {
        let s = scan(src);
        assert!(
            s.contains(&pair(GLOBAL_ANY_KEY, ANY_MEMBER)),
            "{src}: {s:?}"
        );
        let m = lower_with_patches(&format!(
            "{src}\nconst r = Object.keys({{ a: 1 }});\nconst t = Math.max(1, 2);"
        ));
        // `r` and `t` are the program's last two declarations.
        let lets = m
            .init
            .iter()
            .filter(|s| matches!(s, Stmt::Let { init: Some(_), .. }))
            .count();
        let r = init_of(&m, lets - 2);
        assert!(
            r.starts_with("Conditional { condition: NamespacePatched(\"Object\")"),
            "{src}: {r}"
        );
        assert!(r.contains("property: \"keys\""), "generic arm: {r}");
        let t = init_of(&m, lets - 1);
        assert!(
            t.contains("NamespacePatched(\"Math\")") && t.contains("MathMax"),
            "{src}: {t}"
        );
    }
    // A static non-namespace key names no namespace: no guard.
    let m = lower_with_patches(
        "(globalThis as any).foo = 1; Object.assign(globalThis, { bar: 2 });\nconst r = Object.keys({ a: 1 });",
    );
    assert!(
        !init_of(&m, 0).contains("NamespacePatched"),
        "{}",
        init_of(&m, 0)
    );
}

#[cfg(not(feature = "native-frontend-host"))]
/// DEC 255 hunk 3: a parenthesized or TS-typed target that names a namespace
/// (`(Object as any) = w`) is the store `Object = w` is. The lowering peels
/// the target to the ident, so the scan does too, and the namespace call
/// reads the binding.
#[test]
fn parenthesized_and_ts_as_global_targets_rebind_the_namespace() {
    for src in [
        "(Object as any) = w;",
        "(Object) = w;",
        "Object! = w;",
        "(<any>Object) = w;",
        "(Object satisfies any) = w;",
    ] {
        let s = scan(&format!("const w: any = {{}};\n{src}"));
        assert!(s.contains(&pair("Object", ANY_MEMBER)), "{src}: {s:?}");
        let m = lower_with_patches(&format!(
            "const w: any = {{}};\n{src}\nconst r = Object.keys({{ a: 1 }});"
        ));
        // `r` is the program's last declaration.
        let lets = m
            .init
            .iter()
            .filter(|s| matches!(s, Stmt::Let { init: Some(_), .. }))
            .count();
        let r = init_of(&m, lets - 1);
        assert!(is_dynamic_member_call(&r, "keys"), "{src}: {r}");
    }
    // The same wrapped target inside a destructuring assignment is the same
    // store. (The lowering rejects this form today, so only the scan is read.)
    let s = scan("const w: any = {};\n[(Object as any)] = [w];");
    assert!(s.contains(&pair("Object", ANY_MEMBER)), "{s:?}");
    // A wrapped target that names a local is no store into the global object:
    // the call keeps its intrinsic.
    let m = lower_with_patches(
        "let x: any = 1;\nconst w: any = {};\n(x as any) = w;\n(x) = w;\nconst r = Object.keys({ a: 1 });",
    );
    let lets = m
        .init
        .iter()
        .filter(|s| matches!(s, Stmt::Let { init: Some(_), .. }))
        .count();
    let r = init_of(&m, lets - 1);
    assert!(
        !is_dynamic_member_call(&r, "keys") && !r.contains("NamespacePatched"),
        "{r}"
    );
}

fn lower_with_patches(src: &str) -> crate::Module {
    let src = src.to_string();
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = SourceCache::new();
            let parsed = parse_typescript_with_cache(&src, "test.ts", &mut cache).expect("parse");
            let mut set = PatchedBuiltins::new();
            scan_module(&parsed.module, &mut set);
            set_patched_builtins(Arc::new(set));
            let module = lower_module(&parsed.module, "test", "test.ts").expect("lower");
            clear_patched_builtins();
            module
        })
        .expect("spawn")
        .join()
        .expect("lowering thread")
}

/// [`lower_with_patches`] as the facts lowering runs it: with namespace pairs.
fn lower_with_pairs(src: &str) -> crate::Module {
    let src = src.to_string();
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = SourceCache::new();
            let parsed = parse_typescript_with_cache(&src, "test.ts", &mut cache).expect("parse");
            let mut set = PatchedBuiltins::new();
            scan_module(&parsed.module, &mut set);
            set.namespace_pairs = true;
            set_patched_builtins(Arc::new(set));
            let module = lower_module(&parsed.module, "test", "test.ts").expect("lower");
            clear_patched_builtins();
            module
        })
        .expect("spawn")
        .join()
        .expect("lowering thread")
}

/// A namespace handed on as a value beside another object: the store through
/// that value may land on the namespace (10.1.9.2). A call whose arguments
/// hold a definition gets no pair, so it reads the live member. Node prints
/// `MINE`.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn a_pairless_call_on_an_escaped_namespace_stays_dynamic() {
    let m = lower_with_pairs(
        r#"
        const c: any = {};
        const r: any = c.a ? c : Math;
        r.max = () => "MINE";
        const v = Math.max(1, (() => 2)());
        "#,
    );
    let v = init_of(&m, 2);
    assert!(is_dynamic_member_call(&v, "max"), "{v}");
}

/// KEEP: a namespace no value names keeps the intrinsic.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn a_pairless_call_on_an_unescaped_namespace_keeps_the_intrinsic() {
    let m = lower_with_pairs(
        r#"
        const c: any = {};
        const r: any = c.a ? c : JSON;
        r.stringify = () => "MINE";
        const v = Math.max(1, (() => 2)());
        "#,
    );
    let v = init_of(&m, 2);
    assert!(v.starts_with("MathMax"), "{v}");
}

/// The initializer of the module-level binding `name`.
fn named_init(module: &crate::Module, name: &str) -> String {
    let init = module.init.iter().find_map(|s| match s {
        Stmt::Let {
            name: n,
            init: Some(e),
            ..
        } if n == name => Some(format!("{e:?}")),
        _ => None,
    });
    init.unwrap_or_else(|| panic!("no binding {name}"))
}

/// The global object handed on, and a store of a namespace's name on an
/// unresolved receiver: the store may replace the binding `Number`, so a call
/// without a verdict reads the live holder, with namespace pairs or without.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn a_call_on_a_namespace_the_handed_on_global_may_replace_stays_dynamic() {
    let src = r#"
        const c: any = {};
        const r: any = c.a ? c : globalThis;
        r.Number = () => "MINE";
        const v = Number.parseFloat((() => "2")());
        "#;
    for m in [lower_with_pairs(src), lower_with_patches(src)] {
        let v = init_of(&m, 2);
        assert!(is_dynamic_member_call(&v, "parseFloat"), "{v}");
    }
}

/// The init statement `const r = <init>;` for local `r`.
fn init_of(module: &crate::Module, idx: usize) -> String {
    let lets: Vec<_> = module
        .init
        .iter()
        .filter_map(|s| match s {
            Stmt::Let { init: Some(e), .. } => Some(e),
            _ => None,
        })
        .collect();
    format!("{:?}", lets[idx])
}

fn is_dynamic_member_call(dbg: &str, property: &str) -> bool {
    dbg.starts_with("Call {") && dbg.contains(&format!("property: \"{property}\""))
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn patched_namespace_call_lowers_dynamically() {
    let m = lower_with_patches(
        r#"
        (Math as any).max = () => "MINE";
        const r = Math.max(1, 2);
        const s = Math.min(1, 2);
        "#,
    );
    let r = init_of(&m, 0);
    assert!(is_dynamic_member_call(&r, "max"), "{r}");
    let s = init_of(&m, 1);
    assert!(
        s.starts_with("MathMin"),
        "unpatched sibling keeps the intrinsic: {s}"
    );
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn unpatched_program_keeps_intrinsics() {
    let m = lower_with_patches("const r = Math.max(1, 2);");
    let r = init_of(&m, 0);
    assert!(r.starts_with("MathMax"), "{r}");
    assert!(!matches!(
        m.init.first(),
        Some(Stmt::Expr(Expr::Call { .. }))
    ));
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn patched_console_call_lowers_dynamically() {
    let m = lower_with_patches(
        r#"
        const seen: any[] = [];
        console.error = (...a: any[]) => { seen.push(a); };
        console.error("x");
        "#,
    );
    let last = format!("{:?}", m.init.last().expect("stmt"));
    assert!(
        last.contains("Call {") && last.contains("property: \"error\""),
        "{last}"
    );
    assert!(!last.contains("NativeMethodCall"), "{last}");
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn patched_prototype_method_call_lowers_dynamically() {
    let m = lower_with_patches(
        r#"
        (Array.prototype as any).push = function () { return 0; };
        const a: number[] = [1];
        const r = a.push(2);
        const mp = new Map<string, number>();
        const g = mp.get("k");
        "#,
    );
    let r = init_of(&m, 1);
    assert!(is_dynamic_member_call(&r, "push"), "{r}");
    let g = init_of(&m, 3);
    assert!(
        is_dynamic_member_call(&g, "get"),
        "the reified Map prototype is read by ordinary property lookup: {g}"
    );
}

#[test]
fn unpatched_program_keeps_array_push_intrinsic() {
    let m = lower_with_patches(
        r#"
        const a: number[] = [1];
        const r = a.push(2);
        "#,
    );
    let r = init_of(&m, 1);
    assert!(r.starts_with("ArrayPush"), "{r}");
}

/// #10848: a write through a local bound to the namespace patches it too.
#[test]
fn scans_member_writes_through_a_namespace_alias() {
    let s = scan(
        r#"
        const M: any = Math;
        M.min = () => "mine";
        const C = globalThis.console;
        Object.assign(C, { info() {} });
        const notNs = { max: 1 };
        notNs.max = 2;
        "#,
    );
    assert!(s.contains(&pair("Math", "min")), "{s:?}");
    assert!(s.contains(&pair("console", "info")), "{s:?}");
    assert_array_iteration_facts(&s, &["write"]);
    assert_eq!(
        s.iter()
            .filter(|(ns, _)| {
                ![
                    ARRAY_ITERATION,
                    NS_ESCAPED,
                    reach::HANDED_ON,
                    stores::STORED,
                ]
                .contains(&ns.as_str())
            })
            .count(),
        2,
        "{s:?}"
    );
}

/// #11772: patching `Symbol.iterator` is not patching `push`/"any member".
#[test]
fn symbol_iterator_patch_is_not_any_member() {
    let s = scan(
        r#"
        (Array.prototype as any)[Symbol.iterator] = function* () { yield 1; };
        "#,
    );
    assert!(s.contains(&pair("Array.prototype", "@@iterator")), "{s:?}");
    assert!(!s.contains(&pair("Array.prototype", "*")), "{s:?}");
    assert!(!s.contains(&pair("Array.prototype", "push")), "{s:?}");
}

#[test]
fn parsed_constant_sources_contribute_static_prototype_writes() {
    let set = scan("eval(\"Array.prototype.join = function () { return 'changed'; }\");");
    assert!(set.contains(&("Array.prototype".into(), "join".into())));
    assert!(set.dynamic_code_reach.is_empty());
    let set = scan("Function(\"Map.prototype.get = function () {};\");");
    assert!(set.contains(&("Map.prototype".into(), "get".into())));
}

fn lower_with_global_reach(src: &str) -> crate::Module {
    let src = src.to_string();
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = SourceCache::new();
            let parsed = parse_typescript_with_cache(&src, "test.ts", &mut cache).expect("parse");
            let mut set = PatchedBuiltins::new();
            scan_module(&parsed.module, &mut set);
            set.dynamic_code_reach
                .record_global("new Function(...) @ test".to_string());
            set_patched_builtins(Arc::new(set));
            let module = lower_module(&parsed.module, "test", "test.ts").expect("lower");
            clear_patched_builtins();
            module
        })
        .expect("spawn")
        .join()
        .expect("lowering thread")
}

#[cfg(not(feature = "native-frontend-host"))]
/// Under global dynamic reach a namespace call binds its intrinsic: dynamic
/// code writes no builtin namespace member (owner rule 2026-11-29).
#[test]
fn reachable_namespace_call_binds_its_intrinsic() {
    let m = lower_with_global_reach(
        r#"
        const r = Math.max(1, 2);
        const k = Object.keys({ a: 1 });
        const t = typeof JSON.stringify;
        "#,
    );
    let r = init_of(&m, 0);
    assert!(
        !r.contains("NamespacePatched") && r.contains("MathMax"),
        "{r}"
    );
    let k = init_of(&m, 1);
    assert!(!k.contains("NamespacePatched"), "{k}");
    let t = init_of(&m, 2);
    assert!(is_typeof_read(&t, "stringify"), "{t}");
}

#[cfg(not(feature = "native-frontend-host"))]
/// Under global dynamic reach a call with a definition in its arguments
/// stays the call it was, and a program write still makes the call dynamic.
#[test]
fn reachable_namespace_call_with_closure_or_program_write_is_dynamic() {
    let m = lower_with_global_reach(
        r#"
        (Math as any).min = () => 0;
        const r = Array.from([1], (x: number) => x + 1);
        const s = Math.min(1, 2);
        "#,
    );
    let r = init_of(&m, 0);
    assert!(!r.contains("NamespacePatched"), "{r}");
    let s = init_of(&m, 1);
    assert!(is_dynamic_member_call(&s, "min"), "{s}");
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn unreachable_namespace_call_has_no_guard() {
    let m = lower_with_patches("const r = Math.max(1, 2); const t = typeof JSON.parse;");
    assert!(!init_of(&m, 0).contains("NamespacePatched"));
    let t = init_of(&m, 1);
    assert_eq!(t, "String(\"function\")");
}

/// Is `init` a `typeof` of a read that names `name`, and no answer from the
/// name?
fn is_typeof_read(init: &str, name: &str) -> bool {
    init.starts_with("TypeOf(")
        && init.contains(&format!("\"{name}\""))
        && !init.contains("String(\"function\")")
        && !init.contains("NamespacePatched")
}

#[cfg(not(feature = "native-frontend-host"))]
/// `typeof` of a builtin static, prototype member or global function is the
/// type of the value the read gives (ECMA-262 13.5.3.1). A name that no store
/// of the program can reach still holds its function: a constant.
#[test]
fn typeof_of_a_builtin_function_no_store_reaches_is_a_constant() {
    for operand in [
        "Number.parseFloat",
        "(Array.from)",
        "Promise.resolve",
        "Math.min",
        "Math[\"max\"]",
        "Array.prototype.slice",
        "fetch",
        "setTimeout",
    ] {
        for rest in [
            "",
            "const o: any = {}; o.fetch = 1; o.min = 2;",
            "console.log(Math.max(1, 2), globalThis.setTimeout, fetch, typeof globalThis);",
            "class A { k: any; m() { this.k = 1; return this; } } new A().m();",
        ] {
            let m = lower_with_patches(&format!("const t = typeof {operand}; {rest}"));
            assert_eq!(init_of(&m, 0), "String(\"function\")", "{operand}; {rest}");
        }
    }
}

#[cfg(not(feature = "native-frontend-host"))]
/// No declaration says that the name is a function, or the name is not the
/// global.
#[test]
fn typeof_of_another_member_reads_the_member() {
    for (operand, name) in [
        ("Response.json", "json"),
        ("Math.min.call", "call"),
        ("Math.PI", "PI"),
        ("Function.prototype", "prototype"),
        ("[].slice", "slice"),
        ("\"\".trim", "trim"),
        ("Function", "Function"),
        ("gc", "gc"),
    ] {
        let t = init_of(
            &lower_with_patches(&format!("const t = typeof {operand};")),
            0,
        );
        assert!(t.starts_with("TypeOf("), "{operand}: {t}");
        assert!(name == "PI" || is_typeof_read(&t, name), "{operand}: {t}");
    }
    for (operand, scope) in [
        ("fetch", "import { fetch } from \"./other\";"),
        ("fetch", "declare function fetch(): any;"),
        ("Math.min", "import { Math } from \"./other\";"),
    ] {
        let t = init_of(
            &lower_with_patches(&format!("{scope} const t = typeof {operand};")),
            0,
        );
        assert!(t.starts_with("TypeOf("), "{scope} {operand}: {t}");
    }
}

#[cfg(not(feature = "native-frontend-host"))]
/// A declared global function that the program replaces is the global.
#[test]
fn a_replaced_declared_global_function_is_called_through_the_binding() {
    for name in ["gc", "queueMicrotask"] {
        let m = lower_with_patches(&format!(
            "declare function {name}(...a: any[]): any; (globalThis as any).{name} = 1; const r = {name}(1);"
        ));
        let r = init_of(&m, 0);
        assert!(
            r.contains(&format!("property: \"{name}\"")) && !r.contains("ExternFuncRef"),
            "{r}"
        );
    }
}

#[cfg(not(feature = "native-frontend-host"))]
/// Each way a store can reach the member, alone in the program.
#[test]
fn typeof_of_a_reachable_builtin_function_reads_the_value() {
    let of_global = [
        "const g: any = c ? {} : globalThis; g.fetch = 1;",
        "function f(o: any) { o.fetch = 1; } f(globalThis);",
        "(globalThis as any)[k] = 1;",
        "const o = { globalThis }; put(o);",
        "(globalThis as any).install(); ",
        "(function () { return this; })().fetch = 1;",
        "function F() { this.fetch = 1; }",
        "new Function(\"return this\")().fetch = 1;",
        "with (globalThis) { put(1); }",
    ];
    let own = [
        ("fetch", "globalThis.fetch = 1;"),
        ("fetch", "fetch = 1;"),
        ("fetch", "fetch++;"),
        ("fetch", "delete (globalThis as any).fetch;"),
        ("fetch", "for (fetch of xs) {}"),
        ("Math.min", "Math.min = 1;"),
        ("Math.min", "(Math as any)[k] = 1;"),
        ("Math.min", "delete Math.min;"),
        ("Math.min", "Math.min++;"),
        ("Math.min", "for ((Math as any).min of xs) {}"),
        ("Math.min", "put(Math);"),
        ("Math.min", "put(globalThis.Math);"),
        (
            "Math.min",
            "Math.install = function () { this.min = 1; }; Math.install();",
        ),
        (
            "Number.parseFloat",
            "const r: any = c ? {} : Number; r.parseFloat = 5;",
        ),
        (
            "Number.parseFloat",
            "(0 as any).constructor.parseFloat = 5;",
        ),
        (
            "Number.parseFloat",
            "const { constructor: C } = 0 as any; C.parseFloat = 5;",
        ),
        ("Array.isArray", "put(([] as any).constructor);"),
        ("Array.isArray", "put(([] as any)?.constructor);"),
        ("Array.isArray", "globalThis.Array = X;"),
        (
            "Array.from",
            "class A extends Array {} put(Object.getPrototypeOf(A));",
        ),
        ("Array.prototype.slice", "Array.prototype.slice = 1;"),
        ("Array.prototype.slice", "(Array.prototype as any)[k] = 1;"),
    ];
    let every = [
        "fetch",
        "Math.min",
        "Number.parseFloat",
        "Array.prototype.slice",
    ];
    let cases = of_global
        .iter()
        .flat_map(|store| every.iter().map(move |operand| (*operand, *store)))
        .chain(own);
    for (operand, store) in cases {
        let t = named_init(
            &lower_with_patches(&format!("const t = typeof {operand}; {store}")),
            "t",
        );
        assert!(t.starts_with("TypeOf("), "{operand} beside {store}: {t}");
    }
    // Interpreted code, a module loaded under a name known only at run time.
    for operand in every {
        let t = named_init(
            &lower_with_global_reach(&format!("const t = typeof {operand};")),
            "t",
        );
        assert!(t.starts_with("TypeOf("), "{operand}: {t}");
    }
}

#[cfg(not(feature = "native-frontend-host"))]
/// A builtin constructor is reached without its name: each store counts by
/// the key it names, a run-time key names every member.
#[test]
fn typeof_beside_a_store_through_an_unseen_constructor_reads_the_value() {
    let named = [
        "x[k].isArray = 5;",
        "x[k].isArray++;",
        "x[k][\"isArray\"] = 5;",
        "(x[k] as any).isArray ??= 5;",
        "delete x[k].isArray;",
        "delete x?.[k]?.isArray;",
        "[x[k].isArray] = [5];",
        "({ a: x[k].isArray } = y);",
        "for (x[k].isArray of y) {}",
        "const C = Reflect.get(x, \"constructor\"); C.isArray = 5;",
        "const o = {}; function f(o: any) { o.isArray = 5; }",
        "class A { m() { this.isArray = 5; } }",
        "class A extends B { constructor() { super(); this.isArray = 5; } }",
        "class A { constructor() { (function () { this.isArray = 5; })(); } }",
        "class A { m() { super.isArray = 5; } }",
        "Object.defineProperty(y, \"isArray\", d);",
        "Object.defineProperties(y, { isArray: d });",
        "Object.assign(y, {}, { isArray() {} });",
        "const C = @dec class {}; C.isArray = 5;",
        "Reflect.set(y, \"isArray\", 5);",
        "Reflect.set({}, \"isArray\", 5, y);",
        "Reflect.deleteProperty(y, \"isArray\");",
        "x[k].__defineGetter__(\"isArray\", f);",
    ];
    let any = [
        "x[k][q] = 5;",
        "x[k][q]++;",
        "delete x[k][q];",
        "[x[k][q]] = [5];",
        "x[k][\"is\" + q] = 5;",
        "const i = \"is\", j = \"Array\"; x[k][i + j] = 5;",
        "let i = 0; i = q; x[k][i] = 5;",
        "function f(i: number) { x[k][i] = 5; }",
        "for (const i in x) y[i] = x[i];",
        "Object.defineProperty(x[k], q, d);",
        "Object.defineProperties(x[k], y);",
        "Object.assign(x[k], y);",
        "Object.assign(x[k], { ...y });",
        "Object.assign(x[k], { [q]: 5 });",
        "Object.assign(...y);",
        "Reflect.set(x[k], q, 5);",
        "Reflect.deleteProperty(x[k], q);",
        "x[k].__defineSetter__(q, f);",
        "const f = Object.defineProperty; f(x[k], \"isArray\", d);",
        "Object.assign.call(null, x[k], y);",
        "const { defineProperty } = Object; defineProperty(x[k], \"isArray\", d);",
        "const { set } = Reflect; set(x[k], \"isArray\", 5);",
        "Object[q](x[k], \"isArray\", d);",
        "x[k][q](y, \"isArray\", d);",
        "const s = Symbol(\"a\"); x[k][s] = 5; Symbol.for = f;",
        "const { [k]: C } = x; C.isArray = 5;",
        "const m = new Map([[\"c\", x[k]]]); m.get(\"c\").isArray = 5;",
        "let o: any = {}; o = x[k]; o.isArray = 5;",
        // `x[k]` may be `Object.defineProperty`.
        "put(x[k]);",
        "const f = x[k]; f(y, \"isArray\", d);",
        "function pick(o: any, q: any) { return o[q]; }",
        "const { [q]: f } = Object;",
        "({ [q]: y.f } = x);",
        "const f = Object.getOwnPropertyDescriptor(x, k)!.value;",
        "const f = Object.getOwnPropertyDescriptors(x);",
        "const f = Reflect.get(x, k);",
        "const f = Object.getOwnPropertyDescriptor; f(Object, k)!.value(y, \"isArray\", d);",
        "const { getOwnPropertyDescriptors: f } = Object;",
        "const f = Reflect.get; f(Object, k)(y, \"isArray\", d);",
        "Object.getOwnPropertyDescriptor.call(Object, x, k);",
        "const { [k]: { [q]: f } } = { a: x };",
        "const { a: { [k]: f } } = { a: x };",
        "x[k].call(Object, y, \"isArray\", d);",
        "x[\"define\" + q].bind(Object);",
    ];
    let same = [
        "x.a = 5; x.b++; delete x.c;",
        "x.a[0] = 5; for (let i = 0; i < 3; i++) { x[i] = x[i + 2]; x[i + 1] = 1; }",
        "let i = 0; i += 2; x[i - 1] = 5; x[Symbol.iterator] = f;",
        "const s = Symbol(\"a\"); x[s] = 5; const a = \"a\"; x[a] = 5;",
        "const o: any = class {}; o.isArray = 5;",
        "const o: any = {}; o.isArray = 5; o[q] = 5;",
        "const o = Object.assign({}, x, y); Object.defineProperty({}, q, d);",
        "class A { isArray; from = 1; constructor() { this.isArray = 5; this[q] = 1; } }",
        "class A { static from = 1; static { this.isArray = 5; } }",
        "function F() {} F.isArray = f; F.from = f;",
        "if (typeof Object.assign !== \"function\") put(1);",
        "x.set(\"isArray\", 5); put(x[k](1)); put(x[k].a); x[k].b(1);",
        "const o = { a: 1 }; put(o[k]); const { [k]: b } = o; put(typeof x[k], x[k] === y);",
        "let b; const o = { a: 1 }; ({ [k]: b } = o);",
        "put(Object.getOwnPropertyDescriptor(x, \"a\")); put(Object.getOwnPropertyDescriptor({}, k));",
        "put(typeof Object.getOwnPropertyDescriptor, Reflect.get(x, \"a\"), x.get(k)); y.get = x.get;",
    ];
    let of = |store: &str, operand: &str| {
        named_init(
            &lower_with_patches(&format!("const t = typeof {operand}; {store}")),
            "t",
        )
    };
    for store in named {
        let t = of(store, "Array.isArray");
        assert!(t.starts_with("TypeOf("), "{store}: {t}");
        assert_eq!(of(store, "Array.from"), "String(\"function\")", "{store}");
    }
    for store in any {
        for operand in ["Array.isArray", "Number.parseFloat"] {
            let t = of(store, operand);
            assert!(t.starts_with("TypeOf("), "{operand}, {store}: {t}");
        }
    }
    for store in same {
        assert_eq!(
            of(store, "Array.isArray"),
            "String(\"function\")",
            "{store}"
        );
    }
    // No constructor leads to a plain namespace, and the runtime refuses a
    // store onto `Array.prototype`.
    for operand in ["Math.min", "Array.prototype.slice"] {
        let t = of("x[k][q] = 5; x[k].min = 5; x[k].slice = 5;", operand);
        assert_eq!(t, "String(\"function\")", "{operand}");
    }
}

/// The `Expr` statement at `idx` of the module init.
fn expr_stmt_of(module: &crate::Module, idx: usize) -> String {
    let exprs: Vec<_> = module
        .init
        .iter()
        .filter_map(|s| match s {
            Stmt::Expr(e) => Some(e),
            _ => None,
        })
        .collect();
    format!("{:?}", exprs[idx])
}

#[test]
fn scans_global_function_rebinds() {
    let s = scan(
        r#"
        (globalThis as any).setTimeout = (f: any) => 0;
        global.setInterval = (f: any) => 0;
        Object.defineProperty(globalThis, "clearTimeout", { value: () => {} });
        Object.assign(globalThis, { queueMicrotask() {} });
        setImmediate = (f: any) => 0;
        const g = globalThis as any;
        g.clearImmediate = () => {};
        "#,
    );
    for name in [
        "setTimeout",
        "setInterval",
        "clearTimeout",
        "queueMicrotask",
        "setImmediate",
        "clearImmediate",
    ] {
        assert!(s.contains(&pair(GLOBAL_FUNCTION, name)), "{name}: {s:?}");
    }
    assert!(
        !s.contains(&pair(GLOBAL_FUNCTION, "clearInterval")),
        "{s:?}"
    );
    // A read, or a store onto an ordinary object, rebinds nothing.
    let s = scan("const t = globalThis.setTimeout; const o: any = {}; o.setTimeout = t;");
    assert!(!s.iter().any(|(ns, _)| ns == GLOBAL_FUNCTION), "{s:?}");
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn rebound_timer_call_reads_the_global_binding() {
    let m = lower_with_patches(
        r#"
        const orig = globalThis.setTimeout;
        (globalThis as any).setTimeout = (f: any, ms: any) => orig(f, ms);
        setTimeout(() => {}, 1);
        setInterval(() => {}, 1);
        queueMicrotask(() => {});
        "#,
    );
    // Statement 0 is the store itself.
    let call = expr_stmt_of(&m, 1);
    assert!(
        call.starts_with("Call { callee: PropertyGet {")
            && call.contains("object: GlobalGet(0), property: \"setTimeout\""),
        "rebound setTimeout reads the binding: {call}"
    );
    let untouched = expr_stmt_of(&m, 2);
    assert!(
        untouched.contains("ExternFuncRef { name: \"setInterval\""),
        "unwritten sibling keeps the direct call: {untouched}"
    );
    let micro = expr_stmt_of(&m, 3);
    assert!(micro.starts_with("QueueMicrotask("), "{micro}");
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn rebound_queue_microtask_call_reads_the_global_binding() {
    let m = lower_with_patches(
        r#"
        globalThis.queueMicrotask = (f: any) => {};
        queueMicrotask(() => {});
        "#,
    );
    let call = expr_stmt_of(&m, 1);
    assert!(
        !call.starts_with("QueueMicrotask(") && call.contains("property: \"queueMicrotask\""),
        "{call}"
    );
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn unwritten_program_keeps_direct_timer_calls() {
    let m = lower_with_patches(
        r#"
        setTimeout(() => {}, 1);
        clearTimeout(0 as any);
        queueMicrotask(() => {});
        const k = typeof setTimeout;
        "#,
    );
    let call = expr_stmt_of(&m, 0);
    assert!(
        call.contains("ExternFuncRef { name: \"setTimeout\""),
        "{call}"
    );
    let clear = expr_stmt_of(&m, 1);
    assert!(
        clear.contains("ExternFuncRef { name: \"clearTimeout\""),
        "{clear}"
    );
    assert!(expr_stmt_of(&m, 2).starts_with("QueueMicrotask("));
    let k = init_of(&m, 0);
    assert_eq!(k, "String(\"function\")");
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn non_static_global_store_rebinds_timers() {
    let m = lower_with_patches(
        r#"
        const k: any = process.argv[2];
        (globalThis as any)[k] = () => 0;
        setTimeout(() => {}, 1);
        "#,
    );
    let call = expr_stmt_of(&m, 1);
    assert!(
        call.contains("property: \"setTimeout\"")
            && !call.contains("ExternFuncRef { name: \"setTimeout\""),
        "{call}"
    );
}

/// A computed store into the global object may rebind a global FUNCTION, but
/// never turns a program class or other non-global-function name into a
/// global read.
#[test]
fn any_key_global_store_rebinds_only_global_functions() {
    let s = scan("const k: any = process.argv[2]; (globalThis as any)[k] = 0;");
    assert!(s.contains(&pair(GLOBAL_ANY_KEY, ANY_MEMBER)), "{s:?}");
    set_patched_builtins(Arc::new(s));
    let foo = global_function_patched("Foo");
    let st = global_function_patched("setTimeout");
    clear_patched_builtins();
    assert!(!foo);
    assert!(st);
}

#[test]
fn dynamic_code_reach_rebinds_only_global_functions() {
    let mut s = PatchedBuiltins::new();
    s.dynamic_code_reach
        .record_global("new Function(...) @ test".to_string());
    set_patched_builtins(Arc::new(s));
    let foo = global_function_patched("Foo");
    let st = global_function_patched("setTimeout");
    clear_patched_builtins();
    assert!(!foo);
    assert!(st);
}

// NXCALL3: node-core namespaces under the same program-wide no-store fact.
#[test]
fn node_core_namespace_writes() {
    let s = scan(
        r#"
        const path = require("path");
        import * as fs from "node:fs";
        const { promises: fsp } = require("fs");
        path.join = () => "";
        path.posix.relative = () => "";
        Object.assign(fs, { existsSync: () => true });
        delete fsp.readFile;
        function f(o: any) {}
        f(require("os"));
        const { sep } = path;
        typeof path;
        path.resolve("a");
        (0, path.normalize)("a");
        "#,
    );
    for (k, m) in [
        ("node:path", "join"),
        ("node:path", "relative"),
        ("node:fs", "existsSync"),
        ("node:fs", "promises.readFile"),
    ] {
        assert!(s.contains(&pair(k, m)), "{k} {m}: {s:?}");
    }
    assert!(
        !s.iter().any(|(k, m)| k == "node:path"
            && matches!(m.as_str(), "*" | "resolve" | "sep" | "normalize")),
        "{s:?}"
    );
    let set = &s;
    assert!(node_ns::member_patched(set, "path", &["join"]));
    assert!(node_ns::member_patched(
        set,
        "node:path",
        &["posix", "join"]
    ));
    assert!(node_ns::member_patched(set, "path", &["win32", "relative"]));
    assert!(!node_ns::member_patched(set, "path", &["resolve"]));
    assert!(node_ns::member_patched(
        set,
        "fs",
        &["promises", "readFile"]
    ));
    assert!(node_ns::member_patched(set, "fs/promises", &["readFile"]));
    assert!(!node_ns::member_patched(set, "fs", &["promises", "stat"]));
    // Handed to `f`, which stores nothing: an escape is not a write.
    assert!(!node_ns::member_patched(set, "os", &["cpus"]));
}

#[test]
fn node_core_namespace_handed_on_is_not_a_write() {
    let s = scan(
        r#"
        import path from "path";
        const w = path.win32;
        export { w };
        module.exports = { fs: require("fs") };
        export * from "util";
        take(process);
        "#,
    );
    assert!(!s.iter().any(|(k, _)| k.starts_with("node:")), "{s:?}");
    assert!(!node_ns::member_patched(&s, "path", &["join"]));
    assert!(!node_ns::member_patched(
        &s,
        "fs",
        &["promises", "readFile"]
    ));
    assert!(!node_ns::member_patched(
        &s,
        "process",
        &["hrtime", "bigint"]
    ));
}

/// The scan counts stores onto the targets it resolves (a binding, an alias,
/// a member chain, a literal `require`, a destructured member). A store onto
/// a target it does not resolve is the gap the module docs name (the same
/// as the #10848 globals scan): it does not make a same-named member generic.
#[test]
fn node_core_store_counts_only_through_resolved_targets() {
    let s = scan(
        r#"
        const path = require("path"), fs = require("fs");
        const p = path;
        p.basename = () => "x";
        require("os").cpus = () => [];
        const { promises: fsp } = fs;
        fsp.stat = async () => 0;
        process.hrtime.bigint = () => 0n;
        function patch(m) { m.join = () => "x"; }
        patch(path);
        const holder = { f: fs };
        holder.f.existsSync = () => true;
        thing.cwd = 1;
        "#,
    );
    assert!(node_ns::member_patched(&s, "path", &["basename"]));
    assert!(node_ns::member_patched(&s, "path", &["posix", "basename"]));
    assert!(node_ns::member_patched(&s, "os", &["cpus"]));
    assert!(node_ns::member_patched(&s, "fs", &["promises", "stat"]));
    assert!(node_ns::member_patched(&s, "fs/promises", &["stat"]));
    assert!(node_ns::member_patched(
        &s,
        "process",
        &["hrtime", "bigint"]
    ));
    assert!(!node_ns::member_patched(&s, "process", &["hrtime"]));
    assert!(node_ns::member_patched(&s, "path", &["join"]));
    assert!(!node_ns::member_patched(&s, "path", &["dirname"]));
    assert!(!node_ns::member_patched(&s, "fs", &["existsSync"]));
    assert!(!node_ns::member_patched(&s, "process", &["cwd"]));
}

/// A function that stores into the module it gets makes only the member its
/// caller names generic.
#[test]
fn a_helper_replaces_the_member_its_call_names() {
    for helper in [
        r#"function wrap(m, n) { const o = m[n]; m[n] = () => o(); } wrap(fs, "existsSync");"#,
        r#"const wrap = (m, n = "x") => { m[n] = 1; }; wrap(fs, "existsSync");"#,
        r#"const wrap = (m) => (n) => { m[n] = 1; }; function w2(m, n) { wrap2(m, n); }
           function wrap2(a, b) { Object.defineProperty(a, b, { value: 1 }); } w2(fs, "existsSync");"#,
        r#"class P { constructor(m) { this.m = m; m.existsSync = 1; } } new P(fs);"#,
        r#"class P { constructor(private a: string, m: any) { m.existsSync = 1; } } new P("a", fs);"#,
        r#"class P { constructor(public m: any = null) { m.existsSync = 1; } } new P(fs);"#,
        r#"const tools = { wrap(m, n) { m[n] = 1; } }; const w = tools.wrap; w(fs, "existsSync");"#,
        r#"function wrap(m, n) { m[n] = 1; } wrap.call(null, fs, "existsSync");"#,
        r#"(function (m) { m.existsSync = 1; })(fs);"#,
        r#"import { mock } from "node:test"; mock.method(fs, "existsSync", () => true);"#,
        r#"function each(m) { m.existsSync = 1; each(m.next); } each(fs);"#,
    ] {
        let s = scan(&format!("import fs from \"node:fs\"; {helper}"));
        assert!(
            node_ns::member_patched(&s, "fs", &["existsSync"]),
            "{helper}"
        );
        assert!(
            !node_ns::member_patched(&s, "fs", &["readFileSync"]),
            "{helper}"
        );
    }
    let any_key = "import fs from \"node:fs\"; function wrap(m, n) { m[n] = 1; }";
    let s = scan(&format!("{any_key} for (const n of names) wrap(fs, n);"));
    assert!(node_ns::member_patched(&s, "fs", &["readFileSync"]));
    // A call that stores nothing leaves the module as it is.
    let s = scan(&format!(
        "{any_key} wrap({{}}, \"existsSync\"); use(fs, \"existsSync\");"
    ));
    assert!(!node_ns::member_patched(&s, "fs", &["existsSync"]));
}

/// A walker over many fields has more calls than the scan follows: the scan
/// ends, and a store past its limit still counts.
#[test]
fn a_recursive_walker_over_many_fields_ends() {
    let calls: String = (0..40).map(|i| format!("walk(n.f{i});")).collect();
    let s = scan(&format!(
        "import fs from \"node:fs\"; function walk(n) {{ n.existsSync = 1; {calls} }} walk(fs);"
    ));
    assert!(node_ns::member_patched(&s, "fs", &["existsSync"]));
    assert!(node_ns::member_patched(
        &s,
        "fs",
        &["f39", "f39", "f39", "f39", "existsSync"]
    ));
    assert!(!node_ns::member_patched(&s, "fs", &["readFileSync"]));
}

/// The helper and its call are in different modules, under different names.
#[test]
fn a_helper_is_followed_across_modules() {
    let helper = "function massWrap(mods, n) {} function wrapIt(m, n) { m[n] = 1; }";
    for (exports, call) in [
        (
            "module.exports.wrap = wrapIt;",
            "const s = require(\"./h\"); s.wrap(fs, \"existsSync\");",
        ),
        (
            "module.exports = wrapIt;",
            "const w = require(\"./h\"); w(fs, \"existsSync\");",
        ),
        (
            "export { wrapIt as w };",
            "import { w as x } from \"./h\"; x(fs, \"existsSync\");",
        ),
        (
            "export default wrapIt;",
            "import x from \"./h\"; x(fs, \"existsSync\");",
        ),
    ] {
        let mut out = PatchedBuiltins::new();
        for src in [
            format!("import * as fs from \"fs\"; {call}"),
            format!("{helper} {exports}"),
        ] {
            let mut cache = SourceCache::new();
            let parsed = parse_typescript_with_cache(&src, "test.ts", &mut cache).expect("parse");
            scan_module(&parsed.module, &mut out);
        }
        assert!(
            node_ns::member_patched(&out, "fs", &["existsSync"]),
            "{call}"
        );
        assert!(
            !node_ns::member_patched(&out, "fs", &["statSync"]),
            "{call}"
        );
    }
}

#[test]
fn node_core_namespace_reads_are_not_patches() {
    let s = scan(
        r#"
        const path = require("path");
        const { join } = path;
        const j = path.join;
        path.join("a", "b");
        process.nextTick(() => {});
        if (typeof process !== "undefined") {}
        "#,
    );
    assert!(
        !s.iter()
            .any(|(k, m)| k.starts_with("node:") && !m.ends_with(".*")),
        "{s:?}"
    );
    assert!(!node_ns::member_patched(&s, "path", &["join"]));
    assert!(!node_ns::member_patched(&s, "process", &["nextTick"]));
}

/// `global.process = process` stores the global `process` into its own slot;
/// with a binding named `process` in the module it may store another value.
#[test]
fn global_process_stored_into_itself_is_not_a_write() {
    let s = scan(
        r#"
        if (process !== global.process) { process.env = global.process.env; global.process = process; }
        "#,
    );
    assert!(
        !node_ns::member_patched(&s, "process", &["nextTick"]),
        "{s:?}"
    );
    assert!(
        node_ns::member_patched(&s, "process", &["env", "X"]),
        "{s:?}"
    );
    let t = scan(
        r#"
        function f(process) { global.process = process; }
        "#,
    );
    assert!(
        node_ns::member_patched(&t, "process", &["nextTick"]),
        "{t:?}"
    );
}

/// The program's patch set installed, `f` run on this thread.
fn with_installed<R>(src: &str, f: impl FnOnce() -> R) -> R {
    set_patched_builtins(Arc::new(scan(src)));
    let r = f();
    clear_patched_builtins();
    r
}

/// SYMGLOB1: a store into the global object under a symbol key (a `const`
/// set by `Symbol.for(..)` / `Symbol(..)`, a well-known symbol) names no
/// namespace: while no other site may replace `Symbol` or `Symbol.for`, it
/// is no any-key store. undici `global.js` / `fetch/global.js`.
#[test]
fn symbol_keyed_global_store_is_no_any_key_store() {
    for src in [
        "const k = Symbol.for('undici.globalDispatcher.1'); (globalThis as any)[k] = {};",
        "const k = Symbol.for('a'); Object.defineProperty(globalThis, k, { value: 1, configurable: true });",
        "const k = Symbol.for('a'); Reflect.set(globalThis, k, 1);",
        "const k = Symbol['for']('a'); const g: any = globalThis; g[k] = g[k] ?? {}; g[k].v = 1;",
        "function f() { const k = Symbol.for('a'); delete (global as any)[k]; } f();",
        "const k = Symbol('a'); (globalThis as any)[k] = 1;",
        "Object.defineProperty(globalThis, Symbol.toStringTag, { value: 'x' });",
        "export function get() { return (globalThis as any)[k]; } const k = Symbol.for('hoisted'); (globalThis as any)[k] = 1;",
    ] {
        let s = scan(src);
        assert!(
            !s.contains(&pair(GLOBAL_ANY_KEY, ANY_MEMBER)),
            "{src}: {s:?}"
        );
        let (guarded, sym_for, timers) = with_installed(src, || {
            (
                namespace_call_guarded_by_scan(),
                namespace_member_replaceable("Symbol", "for"),
                global_function_patched("setTimeout"),
            )
        });
        assert!(!guarded && !sym_for && !timers, "{src}: {s:?}");
    }
    // Only a `Symbol.for` key needs the other sites' answer.
    assert!(
        scan("const k = Symbol.for('a'); (globalThis as any)[k] = 1;")
            .contains(&pair(GLOBAL_SYMBOL_FOR_KEY, ANY_MEMBER))
    );
    assert!(
        !scan("const k = Symbol('a'); (globalThis as any)[k] = 1;")
            .contains(&pair(GLOBAL_SYMBOL_FOR_KEY, ANY_MEMBER))
    );
}

#[cfg(not(feature = "native-frontend-host"))]
/// SYMGLOB1: with only a `Symbol.for`-keyed global store, `Symbol.for(..)`
/// is the intrinsic and namespace calls carry no guard.
#[test]
fn symbol_keyed_global_store_keeps_intrinsics_unguarded() {
    let m = lower_with_patches(
        "const k = Symbol.for('a'); (globalThis as any)[k] = 1;\n\
         const r = Object.keys({ a: 1 });\nconst t = JSON.stringify(r);",
    );
    let k = init_of(&m, 0);
    assert!(k.starts_with("SymbolFor("), "{k}");
    for i in [1, 2] {
        let e = init_of(&m, i);
        assert!(!e.contains("NamespacePatched"), "{e}");
    }
}

/// SYMGLOB1: a site that may replace `Symbol` or `Symbol.for` (or any other
/// any-key global store) makes every `Symbol.for`-keyed store an any-key
/// store again; a key that is not a symbol `const` stays one.
#[test]
fn symbol_keyed_global_store_counts_when_symbol_for_is_replaceable() {
    const STORE: &str = "const k = Symbol.for('a'); (globalThis as any)[k] = 1;";
    for other in [
        "declare const s: string; (globalThis as any)[s] = 1;",
        "(globalThis as any).Symbol = { for: (s: string) => s };",
        "(globalThis as any)['Symbol'] = {};",
        "(Symbol as any).for = (s: string) => s;",
        "(Symbol as any) = {};",
        "declare function take(x: any): void; take(Symbol);",
    ] {
        let src = format!("{STORE}\n{other}");
        let guarded = with_installed(&src, || {
            (
                namespace_call_guarded_by_scan(),
                namespace_member_replaceable("Object", "keys"),
                global_function_patched("setTimeout"),
            )
        });
        assert_eq!(guarded, (true, true, true), "{src}");
    }
    for src in [
        "let k = Symbol.for('a'); (globalThis as any)[k] = 1;",
        "var k = Symbol.for('a'); (globalThis as any)[k] = 1;",
        "declare const a: string[]; const k = Symbol.for(...a); (globalThis as any)[k] = 1;",
        "function f(Symbol: any) { const k = Symbol.for('Math'); (globalThis as any)[k] = 1; }",
        "const k = Symbol.for('a'); function f(k: any) { (globalThis as any)[k] = 1; }",
        "import { k } from './keys'; (globalThis as any)[k] = 1;",
        "declare const o: any; const k = Symbol.for('a'); with (o) { (globalThis as any)[k] = 1; }",
        "const k = (Symbol as any)?.for('a'); (globalThis as any)[k] = 1;",
        "function f(Symbol: any) { Object.defineProperty(globalThis, Symbol.iterator, { value: 1 }); }",
    ] {
        let s = scan(src);
        assert!(
            s.contains(&pair(GLOBAL_ANY_KEY, ANY_MEMBER)),
            "{src}: {s:?}"
        );
    }
}

/// A strict comparison with a namespace hands it on to no code (Babel's
/// `typeof` helper: `o.constructor === Symbol`); a loose one may convert it
/// (ToPrimitive calls its `valueOf`), an argument or an alias hands it on.
#[test]
fn strict_comparison_does_not_escape_a_namespace() {
    for src in [
        "declare const o: any; const t = o && o.constructor === Symbol && o !== Symbol.prototype;",
        "declare const o: any; if (Math !== o) {}",
        "declare const o: any; const t = (Symbol as any) === o.c;",
    ] {
        let s = scan(src);
        assert!(!s.iter().any(|(ns, _)| ns == NS_ESCAPED), "{src}: {s:?}");
    }
    for (src, ns) in [
        ("declare const o: any; const t = o == Symbol;", "Symbol"),
        (
            "declare function f(x: any): void; f(Symbol === Symbol ? Math : 0);",
            "Math",
        ),
        ("const S: any = Symbol;", "Symbol"),
    ] {
        let s = scan(src);
        assert!(s.contains(&pair(NS_ESCAPED, ns)), "{src}: {s:?}");
    }
}

/// A member of the global object under a run-time key, used as a value, may be
/// any namespace, or hold one: a store through it replaces a member of it.
#[test]
fn a_computed_member_of_the_global_escapes_every_namespace() {
    let patched = |src: &str| {
        with_installed(src, || {
            ["Math", "Promise", "Array"].map(|ns| namespace_member_patched(ns, "from"))
        })
    };
    for src in [
        "declare const k: string; const o: any = (globalThis as any)[k];",
        "const g: any = globalThis; function f(k: string) { return g[k]; }",
        "declare const k: string; (globalThis as any)[k].from = 1;",
        "declare const k: string; const o: any = (globalThis as any)?.[k];",
        "declare const k: string, v: any; const g: any = globalThis; g[k][k] = v;",
    ] {
        assert_eq!(patched(src), [true; 3], "{src}");
        assert!(written(
            &format!("{src} declare const x: any; x.from = 1;"),
            "Buffer",
            "from"
        ));
    }
    for src in [
        "declare const k: string; (globalThis as any)[k](1);",
        "declare const k: string; const t = typeof (globalThis as any)[k];",
        "declare const k: string; const t = (globalThis as any)[k] === undefined;",
        "declare const k: string; new (globalThis as any)[k]();",
        "const k = Symbol.for('a'); const o: any = (globalThis as any)[k];",
        "const k = '__state'; const g: any = globalThis; const o: any = g[k] ?? {};",
    ] {
        assert_eq!(patched(src), [false; 3], "{src}");
    }
    // Constant keys hand on what they name.
    let named = "const k = 'Math'; const o: any = (globalThis as any)[k];";
    assert_eq!(patched(named), [true, false, false]);
}

/// The global object handed on, or a namespace read off it: a store of the
/// member's name on an unresolved receiver may replace it.
#[test]
fn a_named_store_reaches_a_namespace_through_the_global() {
    let patched = |src: &str| {
        with_installed(src, || {
            ["abs", "max"].map(|m| namespace_member_patched("Math", m))
        })
    };
    for src in [
        "function f(g: any) { g.Math.abs = 1; } f(globalThis);",
        "declare const c: any; const o: any = c ? c : (globalThis as any).Math; o.abs = 1;",
        "const g: any = globalThis; g.Math.abs = 1;",
    ] {
        assert_eq!(patched(src), [true, false], "{src}");
    }
    assert_eq!(patched("declare const o: any; o.abs = 1;"), [false; 2]);
}

// STATICWRITE1: the written-set of free global holders and global bindings.

fn written(src: &str, holder: &str, member: &str) -> bool {
    static_written_in(&scan(src), holder, member)
}

fn global_written(src: &str, name: &str) -> bool {
    global_written_in(&scan(src), name)
}

#[test]
fn static_member_store_is_written_for_that_member_only() {
    let src = r#"Buffer.from = (x: any) => x; Buffer.alloc(1);"#;
    assert!(written(src, "Buffer", "from"));
    assert!(!written(src, "Buffer", "alloc"));
    assert!(!written(src, "URL", "from"));
    assert!(written(
        r#"(Buffer as any)["concat"] = 1;"#,
        "Buffer",
        "concat"
    ));
    assert!(written(
        r#"delete (Buffer as any).isBuffer;"#,
        "Buffer",
        "isBuffer"
    ));
}

#[test]
fn computed_key_store_names_only_its_constant_strings() {
    // An unknown key names nothing: the runtime refuses that store.
    let src = r#"declare const k: string; (Buffer as any)[k] = 1;"#;
    assert!(!written(src, "Buffer", "from"));
    let copied =
        r#"function f(o: any, k: string) { o[k] = 1; } f(Buffer, "from"); f(globalThis, "isNaN");"#;
    assert!(!written(copied, "Buffer", "from"));
    assert!(!global_written(copied, "isNaN"));
    // Constants name their strings: a binding, a concatenation, a template, a
    // choice, an enum member, a chain of bindings.
    for key in [
        r#"const k = "from"; (Buffer as any)[k] = 1;"#,
        r#"(Buffer as any)["fr" + "om"] = 1;"#,
        r#"const a = "fr"; (Buffer as any)[`${a}om`] = 1;"#,
        r#"declare const c: any; (Buffer as any)[c ? "from" : "of"] = 1;"#,
        r#"enum K { F = "from" } (Buffer as any)[K.F] = 1;"#,
        r#"const a = "fr"; const k = a + "om"; Object.defineProperty(Buffer, k, { value: 1 });"#,
        r#"declare const c: any; const k = c ? "from" : "of"; Reflect.set(Buffer, k, 1);"#,
        r#"Object.assign(Buffer, { 1: 1, from: 1 });"#,
        r#"const k = "from"; function f(o: any) { o[k] = 1; } f(Buffer);"#,
    ] {
        assert!(written(key, "Buffer", "from"), "{key}");
        assert!(!written(key, "Buffer", "alloc"), "{key}");
    }
    // A choice names every string of the set; one unknown part makes the whole
    // key (or copied literal) a run-time one, which names nothing.
    let choice = r#"declare const c: any; (Buffer as any)[c ? "from" : "of"] = 1;"#;
    assert!(written(choice, "Buffer", "of"));
    for key in [
        r#"declare const c: any; (Buffer as any)[c ? "from" : c] = 1;"#,
        r#"declare const c: any; (Buffer as any)[c || "from"] = 1;"#,
        r#"declare const o: any; Object.assign(Buffer, { ...o, from: 1 });"#,
        r#"declare const o: any; Object.assign(Buffer, { [o.k]: 1, from: 1 });"#,
    ] {
        assert!(!written(key, "Buffer", "from"), "{key}");
    }
    // A run-time key that becomes a constant later may be a name another store
    // states: the holder then counts as written for that name, and only it.
    let late = r#"declare const k: any, o: any; (Buffer as any)[k] = 1; o.from = 1;"#;
    assert!(written(late, "Buffer", "from"));
    assert!(!written(late, "Buffer", "alloc"));
    assert!(!written(late, "URL", "from"));
    // The holder replaced through a handed-on global object.
    let holder = r#"function f(o: any) { o.Buffer = 1; } f(globalThis);"#;
    assert!(written(holder, "Buffer", "from"));
    assert!(global_written(
        r#"const k = "isNaN"; (globalThis as any)[k] = 1;"#,
        "isNaN"
    ));
}

#[test]
fn a_stored_into_or_read_holder_is_not_handed_on() {
    let stores = "declare const o: any; o.from = 1; o.isNaN = 1;";
    for kept in [
        "Object.assign(window, { web3d: 1 });",
        "Object.defineProperty(globalThis, \"x\", { value: 1 }), o.y;",
        "const ok = Reflect.set(globalThis, \"x\", 1);",
        "const { crypto } = globalThis;",
        "const { from: f, alloc = 1 } = Buffer as any;",
        "const f = o.f ?? globalThis.fetch.bind(globalThis);",
        "setTimeout.call(window, o.f, 1);",
    ] {
        let src = format!("{stores} {kept}");
        assert!(!written(&src, "Buffer", "from"), "{kept}");
        assert!(!global_written(&src, "isNaN"), "{kept}");
    }
    for handed_on in [
        "const g = Object.assign(globalThis, { a: 1 });",
        "const { ...all } = globalThis;",
        "const { [o.k]: x } = globalThis;",
        "const { Buffer: B } = globalThis; o.f(B);",
        "o.f.call(globalThis);",
        "o.f(Object.assign(o, globalThis));",
    ] {
        let src = format!("{stores} {handed_on}");
        assert!(written(&src, "Buffer", "from"), "{handed_on}");
    }
}

#[test]
fn stores_through_an_alias_resolve_to_the_holder() {
    assert!(written(
        r#"const B = Buffer; B.from = () => 0;"#,
        "Buffer",
        "from"
    ));
    assert!(written(
        r#"const B = globalThis.Buffer; B.from = () => 0;"#,
        "Buffer",
        "from"
    ));
    assert!(written(
        r#"globalThis.Buffer.from = () => 0;"#,
        "Buffer",
        "from"
    ));
    assert!(written(
        r#"const G = globalThis; G.URL.parse = () => 0;"#,
        "URL",
        "parse"
    ));
}

#[test]
fn global_object_store_writes_the_binding_and_replaces_the_holder() {
    let src = r#"globalThis.parseInt = () => 0;"#;
    assert!(global_written(src, "parseInt"));
    assert!(!global_written(src, "isNaN"));
    // Replacing the holder writes every member of it.
    assert!(written(
        r#"globalThis.Buffer = {} as any;"#,
        "Buffer",
        "from"
    ));
    assert!(global_written(
        r#"const P = globalThis; P.isNaN = () => 0;"#,
        "isNaN"
    ));
    assert!(global_written(
        r#"(parseFloat as any) = () => 0;"#,
        "parseFloat"
    ));
}

#[test]
fn bound_names_are_not_free_holders() {
    let src = r#"class Buffer { static from() {} } Buffer.from = () => 0; function parseInt() {} parseInt = 1 as any;"#;
    assert!(!written(src, "Buffer", "from"));
    assert!(!global_written(src, "parseInt"));
}

#[test]
fn define_property_and_assign_write_static_members() {
    assert!(written(
        r#"Object.defineProperty(Buffer, "from", { value: () => 0 });"#,
        "Buffer",
        "from"
    ));
    assert!(written(
        r#"Reflect.set(URL, "parse", () => 0);"#,
        "URL",
        "parse"
    ));
    let lit = r#"Object.assign(Buffer, { from: () => 0 });"#;
    assert!(written(lit, "Buffer", "from"));
    assert!(!written(lit, "Buffer", "alloc"));
    let any = r#"declare const o: any; Object.assign(Buffer, o);"#;
    assert!(!written(any, "Buffer", "alloc"));
    assert!(global_written(
        r#"Object.defineProperty(globalThis, "isNaN", { value: () => 0 });"#,
        "isNaN"
    ));
}

#[test]
fn escaped_holder_loses_only_with_an_unresolved_store() {
    // Handed on, no unresolved store: still direct.
    let esc = r#"function f(x: any) { return x; } f(Buffer);"#;
    assert!(!written(esc, "Buffer", "from"));
    // Handed on + unresolved store of that key: written.
    let named = r#"function f(x: any) { x.from = 1; } f(Buffer);"#;
    assert!(written(named, "Buffer", "from"));
    assert!(!written(named, "Buffer", "alloc"));
    // Handed on + a computed store whose key is unknown: no member.
    let any = r#"function f(x: any, k: string) { x[k] = 1; } f(Buffer, "a");"#;
    assert!(!written(any, "Buffer", "alloc"));
    // Unresolved store without any escape: direct.
    assert!(!written(
        r#"declare const o: any; o.from = 1; o[o.k] = 2;"#,
        "Buffer",
        "from"
    ));
    // The global object handed on escapes every holder and binding.
    let g = r#"(function (g: any) { g.parseInt = 1; })(globalThis);"#;
    assert!(global_written(g, "parseInt"));
    assert!(!global_written(g, "isNaN"));
    // Member read, call, typeof, instanceof are not an escape.
    let uses = r#"declare const o: any; o[o.k] = 1; Buffer.from(""); typeof Buffer; o instanceof Buffer; const B = Buffer;"#;
    assert!(!written(uses, "Buffer", "from"));
}

/// `super.m = v` stores onto `this` and `Reflect.set(t, k, v, r)` onto `r`.
#[test]
fn super_stores_and_explicit_receivers_name_their_constant_keys() {
    let src = r#"declare const key: string; const c = Math.random() > 1;
        const o: any = { m(v: any) { super.from = v; }, n(v: any) { super[c ? "of" : "alloc"] = v; },
            k(v: any) { super[key] = v; } };
        o.m.call(Buffer, 1);
        Reflect.set({}, "canParse", 1, URL);"#;
    for member in ["from", "of", "alloc"] {
        assert!(written(src, "Buffer", member), "{member}");
    }
    assert!(!written(src, "Buffer", "concat"));
    assert!(written(src, "URL", "canParse"));
    assert!(!written(src, "URL", "parse"));
}

/// What a module calls without reading it, by the lowering itself: a call that
/// stays a read of the live holder is not in the set.
#[test]
fn direct_calls_are_the_calls_lowering_binds() {
    let src = r#"
        import { Buffer as B } from "node:buffer";
        Buffer.from("a"); URL.canParse("x"); parseInt("7"); Float64Array.of(1);
        queueMicrotask(() => {}); crypto.randomUUID(); crypto.subtle.digest("SHA-256", x);
        B.concat([]); Buffer.compare(a, b); Buffer["isEncoding"]("a");
        globalThis.isNaN(1); globalThis.Buffer.alloc(1); Buffer.byteLength(...["a"]);
        performance.now(); Error.isError(1); escape("a"); const f = Buffer.isBuffer; f(1);
        new Map(); (1 as any) instanceof Array;
        function own(parseFloat: any) { return parseFloat("1"); }
    "#;
    let path = "/direct_calls_test.ts";
    let lower = |src: &str| {
        let mut cache = perry_diagnostics::SourceCache::new();
        let parsed = parse_typescript_with_cache(src, path, &mut cache).expect("parse");
        lower_module(&parsed.module, "direct_calls_test", path).expect("lower");
    };
    let lines = || -> Vec<String> {
        let calls = direct_calls_of(path);
        let line = |c: &DirectCall| format!("{}.{}", c.holder.as_deref().unwrap_or(""), c.member);
        calls.iter().map(line).collect()
    };
    lower(src);
    let direct = [
        ".parseInt",
        ".queueMicrotask",
        "Buffer.compare",
        "Buffer.concat",
        "Buffer.from",
        "Buffer.isEncoding",
        "Float64Array.of",
        "URL.canParse",
        "crypto.randomUUID",
        "crypto.subtle.digest",
    ];
    assert_eq!(lines(), direct);
    // Lowered again, a module starts over.
    lower("");
    assert!(lines().is_empty());
}

/// `new X()` constructs the value of the global exactly when the program
/// stores X on the global object by name.
#[test]
fn a_constructor_replaced_by_name_is_read_by_new() {
    let path = "/new_reads_global_test.ts";
    let reads = |store: &str, new: &str| -> bool {
        let src = format!("{store} {new}");
        let mut cache = perry_diagnostics::SourceCache::new();
        let parsed = parse_typescript_with_cache(&src, path, &mut cache).expect("parse");
        let mut set = PatchedBuiltins::new();
        scan_module(&parsed.module, &mut set);
        set_patched_builtins(std::sync::Arc::new(set));
        let lowered = lower_module(&parsed.module, "new_reads_global_test", path);
        clear_patched_builtins();
        format!("{:?}", lowered.expect("lower")).contains("NewDynamic")
    };
    let news = ["new Date(1);", "new globalThis.Date(1);"];
    let others = ["new Set([1]);", "new globalThis.URL(u);", "new Error(m);"];
    for store in [
        "globalThis.Date = f;",
        "Date = f;",
        "const g = globalThis; g.Date = f;",
        "Object.defineProperty(globalThis, \"Date\", { value: f });",
        "Object.assign(globalThis, { Date: f });",
        "delete globalThis.Date;",
        "[Date] = [f];",
        "({ Date } = o);",
        "({ a: Date } = o);",
        "for (Date of fs);",
    ] {
        for new in news {
            assert!(reads(store, new), "{store} {new}");
        }
        for new in others {
            assert!(!reads(store, new), "{store} {new}");
        }
    }
    // No store names the constructor on the global object.
    for store in [
        "",
        "globalThis[k] = f;",
        "const g = globalThis; g[k] = f;",
        "Object.assign(globalThis, shims);",
        "delete self[k];",
        "h(globalThis); o.Date = f;",
        "enum E { Date, Set }",
        "o.Date = f;",
        "function m(self) { self[k] = f; }",
        "h(globalThis); o[k] = f;",
    ] {
        for new in news.iter().chain(&others) {
            assert!(!reads(store, new), "{store} {new}");
        }
    }
    // A binding of the name is not the global.
    assert!(!reads("globalThis.Date = f; class Date {}", "new Date();"));
}

/// A store under the key `"*"` and the global object handed on count every
/// global as written. The `__perry_*` names of the generated modules are no
/// property of that object, so their calls keep their lowering.
#[test]
fn compiler_names_are_not_written_by_a_store_that_may_reach_any_member() {
    let star = r#"const o: any = {}; o["*"] = 1; o.f(globalThis);"#;
    let mut whole = PatchedBuiltins::new();
    whole.insert(pair(&static_key(GLOBAL_HOLDER), ANY_MEMBER));
    for set in [&scan(star), &whole] {
        assert!(global_written_in(set, "parseInt"));
        assert!(static_written_in(set, "Buffer", "from"));
        for name in ["__perry_declared_keys", "__perry_cjs_init"] {
            assert!(!global_written_in(set, name), "{name}");
        }
    }
    // Every other name a program may define through a function that is handed
    // the global object, also one that Perry gives a meaning of its own.
    let helper = "function install(g: any) { g.fetchWithAuth = f; } install(globalThis);";
    assert!(global_written(helper, "fetchWithAuth"));

    let calls = r#"
        const cache = __perry_declared_keys("/a.js");
        const exports = __perry_declared_keys_object("a");
        if (__perry_cjs_open()) __perry_cjs_install(cache, exports);
        __perry_is_builtin("fs"); __perry_require_path_module("/a.js");
    "#;
    let lower = |set: PatchedBuiltins| {
        let mut cache = SourceCache::new();
        let parsed = parse_typescript_with_cache(calls, "test.ts", &mut cache).expect("parse");
        set_patched_builtins(Arc::new(set));
        let module = lower_module(&parsed.module, "test", "test.ts").expect("lower");
        clear_patched_builtins();
        format!("{:?}", module.init)
    };
    let plain = lower(PatchedBuiltins::new());
    assert!(!plain.contains("js_global_get_or_throw"), "{plain}");
    assert_eq!(lower(scan(star)), plain);
    assert_eq!(lower(whole), plain);
}
