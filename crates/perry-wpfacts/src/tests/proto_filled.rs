//! Rule R-PROTO-FILLED (`gen::proto_filled`, `derive::proto_filled`): the
//! calls through a constructor function's prototype whose key its private
//! window stored are decided (`T0`), the ones after the window are not.
//! `PERRY_FACTS_SABOTAGE=protofill-<x>` drops one condition each.
use super::*;
use perry_hir::Module;

/// `pairs`: a direct namespace call is the pair the driver's facts lowering
/// makes, `NamespacePatched(Object) ? Object.defineProperty(..) : <define>`.
fn facts(files: &[(&str, &str)], pairs: bool) -> crate::ProgramFacts {
    let h: Vec<(String, Module)> = files
        .iter()
        .map(|(path, src)| {
            let ast = perry_parser::parse_typescript(src, path).expect("parses");
            if pairs {
                let mut set = perry_hir::PatchedBuiltins::new();
                perry_hir::scan_patched_builtins(&ast, &mut set);
                set.namespace_pairs = true;
                perry_hir::set_patched_builtins(std::sync::Arc::new(set));
            }
            let hir = perry_hir::lower_module(&ast, path, path);
            perry_hir::clear_patched_builtins();
            (path.to_string(), hir.expect("lowers"))
        })
        .collect();
    let list: Vec<(String, &Module)> = h.iter().map(|(p, m)| (p.clone(), m)).collect();
    let cfg = FactsConfig {
        namespace_pairs: pairs,
        ..Default::default()
    };
    crate::compute(&list, &cfg)
}

/// The verdicts of the reads and calls of `key`, the same in both lowerings.
#[track_caller]
fn verdicts(src: &str, sabotage: &str, key: &str) -> Vec<String> {
    let [plain, pairs] = [false, true].map(|pairs| verdicts_of(src, sabotage, key, pairs));
    assert_eq!(plain, pairs, "namespace pairs change .{key} in\n{src}");
    plain
}

fn verdicts_of(src: &str, sabotage: &str, key: &str, pairs: bool) -> Vec<String> {
    let vars = [("PERRY_FACTS_SABOTAGE", sabotage)];
    crate::provenance::with_env(&vars, || {
        let pf = facts(&[("a.ts", src)], pairs);
        let mut v: Vec<String> = (pf.sites.iter())
            .filter(|s| s.key == key && !s.access.is_store())
            .map(|s| format!("{:?}", s.verdict))
            .collect();
        v.sort();
        assert!(!v.is_empty(), "no site of .{key} in\n{src}");
        v
    })
}

fn decided(src: &str, sabotage: &str, key: &str) -> bool {
    verdicts(src, sabotage, key)
        .iter()
        .all(|v| v.starts_with("T0"))
}

#[track_caller]
fn takes(src: &str, keys: &[&str]) {
    for k in keys {
        assert!(
            decided(src, "", k),
            ".{k}: {:?} in\n{src}",
            verdicts(src, "", k)
        );
    }
}

#[track_caller]
fn refuses(src: &str, keys: &[&str]) {
    for k in keys {
        assert!(!decided(src, "", k), ".{k} is decided in\n{src}");
    }
}

/// Refused, and decided once condition `x` is off.
#[track_caller]
fn needs(x: &str, src: &str, key: &str) {
    refuses(src, &[key]);
    assert!(
        decided(src, &format!("protofill-{x}"), key),
        "protofill-{x}: .{key}: {:?} in\n{src}",
        verdicts(src, &format!("protofill-{x}"), key)
    );
}

#[test]
fn stores_of_the_window() {
    takes(
        "function P(n) { this.n = n; }
         P.prototype.a = function () { return this.n; };
         { P.prototype.b = function () { return 2; }; }
         P.prototype.c = P.prototype.d = function () { return 3; };
         console.log(new P(1).a(), new P(1).b(), new P(1).c(), new P(1).d());",
        &["a", "b", "c", "d"],
    );
    // A function expression, an alias, code between that cannot reach P.
    takes(
        "function body(list: any) {
           var P = function P(n) { this.n = n; };
           var pp = P.prototype;
           pp.a = function () { return this.n; };
           for (var i = 0; i < 3; i++) list.push(new RegExp('x' + i).source);
           P.mk = function (n) { return new this(n); };
           pp.b = function () { return 2; };
           return new P(1).a() + new P(1).b();
         }
         console.log(body([]));",
        &["a", "b"],
    );
}

#[test]
fn a_statement_that_hands_p_out_closes() {
    let src = |s: &str| {
        format!(
            "function use(x: any) {{ return x; }}
             function P() {{}}
             P.prototype.a = function () {{ return 1; }};
             {s}
             P.prototype.b = function () {{ return 2; }};
             console.log(new P().a(), new P().b());"
        )
    };
    for s in [
        "new P();",
        "use(P);",
        "use(P.prototype);",
        "use({ P });",
        "use(() => P);",
        "for (let i = 0; i < 1; i++) { P.prototype.z = 1; }",
        "try { P.prototype.z = 1; } catch (e) {}",
        "if (P) { P.prototype.z = 1; }",
        "class C extends P {}",
        "class C { m() { return new P(); } }",
        "Object.setPrototypeOf(P.prototype, null);",
        "P.prototype.z = `${P}`;",
        "P.prototype.z = { ...P };",
        "P.prototype[use('z')] = 1;",
    ] {
        let s = src(s);
        refuses(&s, &["b"]);
    }
    needs("close", &src("use(new P());"), "b");
}

/// A `for...of` over a Map or a Set may run code of the program: an
/// `@@iterator` of its own, `next`, `return`. That code reaches P only by a
/// name, and then a statement that names a carrier installed it, or the loop's
/// own source or body does.
#[test]
fn a_loop_over_a_collection_ends_the_window_only_by_a_name() {
    let src = |before: &str, s: &str| {
        format!(
            "function body(m: Map<any, number>, s: Set<any>, u: any, seen: any[]) {{
               {before}
               function P() {{}}
               P.prototype.a = function () {{ return 1; }};
               {s}
               P.prototype.b = function () {{ return 2; }};
               return new P().a() + new P().b();
             }}
             console.log(body(new Map([[1, 2]]), new Set([3]), new Map([[4, 5]]), []));"
        )
    };
    for s in [
        "for (const [k, v] of m) seen.push(k, v);",
        "for (const e of m) seen.push(e[0], e.length);",
        "for (const x of s) { if (x) break; }",
        "for (const [k] of u) seen.push(k);",
        "for (const k of m.keys()) seen.push(k);",
        "u[Symbol.iterator] = function () { return [[6, 7]].values(); };
         for (const [k] of u) seen.push(k);",
    ] {
        takes(&src("", s), &["a", "b"]);
    }
    for (before, s) in [
        ("", "for (const [k] of m) seen.push(new P());"),
        (
            "",
            "for (const [k] of new Map([[P, 1]])) seen.push(new k());",
        ),
        ("", "for (const x of new Set([P])) seen.push(new x());"),
        ("", "s.add(P); for (const x of s) seen.push(new x());"),
        (
            "",
            "u[Symbol.iterator] = function () { seen.push(new P()); return [].values(); };
             for (const x of u) seen.push(x);",
        ),
        (
            "u[Symbol.iterator] = function () { seen.push(new P()); return [].values(); };",
            "for (const x of u) seen.push(x);",
        ),
    ] {
        refuses(&src(before, s), &["b"]);
    }
}

#[test]
fn functions_that_name_f_are_carriers() {
    needs(
        "carriers",
        "function mk() { return new P(); }
         mk();
         function P() {}
         P.prototype.a = function () { return 1; };
         console.log(mk().a());",
        "a",
    );
}

#[test]
fn a_variable_is_a_carrier_in_earlier_closures_too() {
    refuses(
        "function body(hold: any) {
           hold.get = function () { return x; };
           function P() {}
           var x = P;
           hold.r = new (hold.get())();
           P.prototype.a = function () { return 1; };
           return new P().a();
         }
         console.log(body({}));",
        &["a"],
    );
}

#[test]
fn a_store_under_a_condition_is_no_key() {
    let src = "function P() {}
         if (Math.random() > 2) { P.prototype.a = function () { return 1; }; }
         P.prototype.b = function () { return 2; };
         console.log(new P().a(), new P().b());";
    needs("cond", src, "a");
    takes(src, &["b"]);
}

#[test]
fn the_realm_takes_the_stores() {
    needs(
        "setkeys",
        "Object.freeze(Object.prototype);
         function P() {}
         P.prototype.toString = function () { return 'own'; };
         console.log(new P().toString());",
        "toString",
    );
}

/// The driver's lowering calls a replaced `defineProperty` as a member, which
/// closes the window; the plain one leaves the define to `realm_define`.
#[test]
fn a_define_must_be_the_realms() {
    let src = "const O: any = Object;
         O.defineProperty = function (o: any) { return new o.constructor(); };
         function body() {
           function P() {}
           Object.defineProperty(P.prototype, 'x', { value: 1 });
           P.prototype.a = function () { return 1; };
           return new P().a();
         }
         console.log(body());";
    let decided = |sabotage, pairs| verdicts_of(src, sabotage, "a", pairs) == ["T0Mono"];
    assert!(!decided("", true));
    assert!(!decided("", false));
    assert!(decided("protofill-member", false));
}

#[test]
fn a_store_after_a_define_of_its_key_closes() {
    refuses(
        "function P() {}
         Object.defineProperty(P.prototype, 'a', { set: function (f) { new this.constructor().b(); } });
         P.prototype.a = 1;
         P.prototype.b = function () { return 2; };
         console.log(new P().b());",
        &["b"],
    );
}

/// The verdict of a read of an accessor.
#[track_caller]
fn getter(src: &str, want: bool) {
    let v = verdicts(src, "", "x");
    assert!(
        v.iter().all(|v| (v == "AccessorGet") == want),
        "want {want}: {v:?} in\n{src}"
    );
}

#[test]
fn accessors_present_from_the_start() {
    getter(
        "class P { n = 1; get x() { return this.n; } }
         console.log(new P().x);",
        true,
    );
    getter(
        "class P { n = 1; }
         console.log(new P().x);
         Object.defineProperty(P.prototype, 'x', { get: function () { return this.n; } });",
        false,
    );
    // The window's own defines, in place and through a map in a `var`.
    getter(
        "function P() { this.n = 1; }
         Object.defineProperty(P.prototype, 'x', { get: function () { return this.n; } });
         console.log(new P().x);",
        true,
    );
    getter(
        "function P() { this.n = 1; }
         var map: any = { x: { get: function () { return this.n; } } };
         Object.defineProperties(P.prototype, map);
         P.prototype.a = function () { return this.x; };
         console.log(new P().a());",
        true,
    );
    getter(
        "function P() { this.n = 1; }
         console.log(new P().x);
         Object.defineProperty(P.prototype, 'x', { get: function () { return this.n; } });",
        false,
    );
}

#[test]
fn a_module_on_a_cycle_has_no_window_of_its_own() {
    let src = "export function P() {}
         P.prototype.a = function () { return 1; };";
    let ast = perry_parser::parse_typescript(src, "a.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "a", "a.ts").expect("lowers");
    let windows = |on_cycle| crate::r#gen::proto_filled::proto_windows(0, &hir, on_cycle);
    assert_eq!(windows(false).len(), 1);
    // An importer may run before the module's own statements.
    assert!(windows(true).is_empty());
}

#[test]
fn a_literal_in_place_of_the_prototype() {
    let after = "P.prototype = { a: function () { return 1; } };
         console.log(new P().a());";
    takes(&format!("function P() {{}}\n{after}"), &["a"]);
    // Something is born with the first prototype object, or holds it.
    needs(
        "dead",
        &format!(
            "function P() {{}}
             P.prototype.a = function () {{ return 2; }};
             const p: any = new P();
             {after}
             console.log(p.a());"
        )
        .replace("P.prototype.a = function", "P.prototype.z = function"),
        "a",
    );
    refuses(
        &format!("function P() {{}}\nconst q: any = P.prototype;\n{after}\nq.a;"),
        &["a"],
    );
}

#[test]
fn a_map_that_gains_its_getters_keeps_the_window_open() {
    takes(
        "function P() { this.n = 1; }
         var map: any = { x: { configurable: true } };
         map.x.get = function () { return this.n; };
         Object.defineProperties(P.prototype, map);
         P.prototype.a = function () { return this.x; };
         console.log(new P().a());",
        &["a"],
    );
}
