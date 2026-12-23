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
        .filter(|(ns, _)| ns != reach::HANDED_ON && ns != stores::STORED)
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
                    reach::HANDED_ON,
                    stores::STORED,
                ]
                .contains(&ns.as_str())
            })
            .count(),
        5,
        "{s:?}"
    );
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
        "const { [k]: C } = x; C.isArray = 5;",
        "const m = new Map([[\"c\", x[k]]]); m.get(\"c\").isArray = 5;",
        "let o: any = {}; o = x[k]; o.isArray = 5;",
        "const o = {}; function f(o: any) { o.isArray = 5; }",
        "class A { m() { this.isArray = 5; } }",
        "class A extends B { constructor() { super(); this.isArray = 5; } }",
        "class A { constructor() { (function () { this.isArray = 5; })(); } }",
        "class A { m() { super.isArray = 5; } }",
        "Object.defineProperty(x[k], \"isArray\", d);",
        "Object.defineProperties(x[k], { isArray: d });",
        "Object.assign(x[k], {}, { isArray() {} });",
        "const C = @dec class {}; C.isArray = 5;",
        "Reflect.set(x[k], \"isArray\", 5);",
        "Reflect.set({}, \"isArray\", 5, x[k]);",
        "Reflect.deleteProperty(x[k], \"isArray\");",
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
    ];
    let same = [
        "x.a = 5; x.b++; delete x.c;",
        "x.a[0] = 5; for (let i = 0; i < 3; i++) { x[i] = x[k]; x[i + 1] = 1; }",
        "let i = 0; i += 2; x[i - 1] = 5; x[Symbol.iterator] = f;",
        "const s = Symbol(\"a\"); x[s] = 5; const a = \"a\"; x[a] = 5;",
        "const o: any = class {}; o.isArray = 5;",
        "const o: any = {}; o.isArray = 5; o[q] = 5;",
        "const o = Object.assign({}, x, y); Object.defineProperty({}, q, d);",
        "class A { isArray; from = 1; constructor() { this.isArray = 5; this[q] = 1; } }",
        "class A { static from = 1; static { this.isArray = 5; } }",
        "function F() {} F.isArray = f; F.from = f;",
        "if (typeof Object.assign !== \"function\") put(1);",
        "x.set(\"isArray\", 5); put(x[k]); put(x[k](1));",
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
    assert!(!node_ns::member_patched(&s, "path", &["join"]));
    assert!(!node_ns::member_patched(&s, "fs", &["existsSync"]));
    assert!(!node_ns::member_patched(&s, "process", &["cwd"]));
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
        assert!(!s.contains(&pair(GLOBAL_ANY_KEY, ANY_MEMBER)), "{src}: {s:?}");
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
    assert!(!scan("const k = Symbol('a'); (globalThis as any)[k] = 1;")
        .contains(&pair(GLOBAL_SYMBOL_FOR_KEY, ANY_MEMBER)));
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
        assert!(s.contains(&pair(GLOBAL_ANY_KEY, ANY_MEMBER)), "{src}: {s:?}");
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
