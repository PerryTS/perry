//! R-EXPORTS-KEY. The new-callee proof requires a single class and no
//! primitive, including the undefined of an absent own key or chain miss.

use super::*;

const BUN: &str =
    "var wrap = (cb, mod) => () => (mod || cb((mod = { exports: {} }).exports, mod), mod.exports);";
const STORE: &str = "exports.Foo = Foo;";
const READ: &str = "var {Foo} = load(); console.log(new Foo());";

fn program(store: &str, read: &str) -> String {
    format!(
        "{BUN}
        var load = wrap(function(exports, module) {{ class Foo {{}} {store} }});
        {read}"
    )
}

fn check(src: &str, count: usize) {
    let pf = facts(src);
    assert_eq!(pf.bindings[0].new_classes.len(), count, "{src}");
}

fn binding(src: &str, name: &str) -> crate::BindingFacts {
    let parsed = perry_parser::parse_typescript(src, "t.ts").unwrap();
    let hir = foreign_code(perry_hir::lower_module(&parsed, "t", "t.ts").unwrap());
    let mut id = None;
    perry_hir::tdz_check::for_each_stmt_deep(&hir.init, &mut |s| {
        if let perry_hir::Stmt::Let {
            id: i,
            name: n,
            init: Some(_),
            ..
        } = s
        {
            if n == name {
                id = Some(*i);
            }
        }
    });
    let pf = compute(
        &[("t.ts".into(), &hir)],
        &FactsConfig {
            max_work: Some(50_000_000),
            ..Default::default()
        },
    );
    pf.bindings[0]
        .locals
        .iter()
        .find(|(i, _)| Some(*i) == id)
        .expect(name)
        .1
        .clone()
}

#[test]
fn destructured_in_another_callback() {
    check(
        &program(
            STORE,
            &format!("var other = wrap(function(exports) {{ {READ} }}); other();"),
        ),
        1,
    );
}

#[test]
fn captured_hoisted_receiver_and_inline_rolldown() {
    check(
        &program(
            STORE,
            "var foo = load(); class X { m() { return new foo.Foo(); } } console.log(new X().m());",
        ),
        1,
    );
    check(
        &program(STORE, "var foo; foo = load(); console.log(new foo.Foo());"),
        1,
    );
    check(
        &program(STORE, "var F = load().Foo; console.log(new F());")
            .replace("|| cb((mod", "|| (cb((mod")
            .replace("mod), mod.exports", "mod), cb = null), mod.exports"),
        1,
    );
    check(&program("exports.other = exports.Foo = Foo;", READ), 1);
}

#[test]
fn no_unconditional_store() {
    for s in [
        "if (process.argv.length) exports.Foo = Foo;",
        "try { exports.Foo = Foo; } catch {}",
        "while (process.argv.length) { exports.Foo = Foo; break; }",
        "function put() { exports.Foo = Foo; } put();",
        "const k = process.argv[2]; exports[k] = Foo;",
        "return; exports.Foo = Foo;",
        "if (process.argv.length) return; exports.Foo = Foo;",
        "Object.defineProperty(exports, 'Foo', {get() { return Foo; }});",
        "module.exports = {}; exports.Foo = Foo;",
        "exports = {}; exports.Foo = Foo;",
        "arguments[0] = {}; exports.Foo = Foo;",
        "eval(process.argv[2]); exports.Foo = Foo;",
        "Object.freeze(exports); exports.Foo = Foo;",
        "Object.seal(exports); exports.Foo = Foo;",
        "Object.preventExtensions(exports); exports.Foo = Foo;",
        "Object.defineProperty(Object.prototype, 'Foo', {set(v){}}); exports.Foo = Foo;",
    ] {
        check(&program(s, READ), 0);
    }
    check(
        &program(
            "exports.__proto__ = Foo;",
            "const F = load().__proto__; console.log(new F());",
        ),
        0,
    );
}

#[test]
fn invalidation_and_receiver_identity() {
    for s in [
        "var other = wrap(e => { delete load().Foo; }); other();",
        "var other = wrap(e => { Reflect.deleteProperty(load(), 'Foo'); }); other();",
        "var other = wrap(e => { Object.defineProperty(load(), 'z', {value:1}); }); other();",
        "function g(){ return load(); }",
        "var alias = load;",
        "try { load(); } catch {}",
        "var other = wrap(e => {}); try { other(); } finally {}",
    ] {
        check(&program(STORE, &format!("{s} {READ}")), 0);
    }
    check(
        &program(
            STORE,
            "var foo = load(); foo = {}; var F = foo.Foo; console.log(new F());",
        ),
        0,
    );
    check(
        &program(STORE, READ).replace("Foo; });", "Foo; }, {exports:{}});"),
        0,
    );
    let src = program(
        STORE,
        "load(); const ordinary:any = {}; const missing = ordinary.Foo; console.log(missing);",
    );
    assert_ne!(
        binding(&src, "missing").prims & crate::model::prim::UNDEF,
        0
    );
}

#[test]
fn cycle_refuses_only_the_reentrant_read() {
    let src = include_str!("../../../../tests/parity/language/module/exports-key-cycle.ts");
    let pf = facts(src);
    let news = &pf.bindings[0].new_classes;
    assert_eq!(news.len(), 1);
    assert!(news[0].0 as usize > src.rfind("var b =").unwrap());
    let broken = facts_with(
        src,
        FactsConfig {
            sabotage: Some("exportskey-guard".into()),
            ..Default::default()
        },
    );
    assert_eq!(broken.bindings[0].new_classes.len(), 2);
}

#[test]
fn caught_throw_leaves_partial_exports() {
    let src = include_str!("../../../../tests/parity/language/module/exports-key-throw.ts");
    assert_ne!(binding(src, "f").prims & crate::model::prim::UNDEF, 0);
}

#[test]
fn merged_classes_keep_the_value_union() {
    let src = program(
        STORE,
        "var other = wrap(e => { class Bar {} e.Foo = Bar; }); other();
         const value = load().Foo; console.log(new value());",
    );
    let value = binding(&src, "value");
    assert_eq!(value.prims & crate::model::prim::UNDEF, 0);
    assert!(value.class_object.is_none());
    check(&src, 0);
}

#[test]
fn captured_receiver_in_a_callback() {
    for (write, expected) in [("", true), ("foo = {};", false)] {
        let read = format!(
            "var other = wrap(function(e) {{
            var foo = load();
            function read() {{ return foo.Foo; }}
            class Use {{ get() {{ {write} return new foo.Foo(); }} }}
            console.log(read(), new Use().get());
        }}); other();"
        );
        let src = program(STORE, &read);
        let offset = src.find("new foo.Foo").unwrap() as u32 + 1;
        let pf = facts(&src);
        // The construction of Use itself is independently provable.
        let proven = pf.bindings[0].new_classes.iter().any(|&(o, _)| o == offset);
        assert_eq!(proven, expected, "{src}");
    }
    check(
        &program(
            STORE,
            "var a=[undefined]; a[0]=load(); var F=a[0].Foo; console.log(new F());",
        ),
        0,
    );
}
