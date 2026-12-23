use super::*;

fn parse(source: &str) -> ast::Module {
    perry_parser::parse_typescript(source, "forward.ts").unwrap()
}

/// The shared names of `body`'s function, `=` after those kept as a value.
fn shared(body: &str) -> Vec<String> {
    let module = parse(&format!("function main() {{ {body} }}"));
    let found = GLOBALS.set(&Globals::new(), || {
        let module = resolved(&module);
        let ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::Fn(main))) = &module.body[0] else {
            panic!("a function");
        };
        targets(&main.function.body.as_ref().unwrap().stmts)
    });
    assert_eq!(rewrite(&module).is_some(), !found.is_empty(), "{body}");
    let name = |t: Target| format!("{}{}", t.id.0, if t.cached { "=" } else { "" });
    found.into_iter().map(name).collect()
}

#[test]
fn a_member_that_can_run_first_shares_the_binding() {
    for body in [
        "class K { m = () => s } const k = new K(); const s = 1;",
        "class K { m() { return s } } new K().m(); const s = 1;",
        "class K { static { s } } const s = 1;",
        "class K { static v = s } const s = 1;",
        "class K { static k = new K(); m() { return s } } const s = 1;",
        "class K { static k = make(); m() { return s } } const s = 1; function make() { return new K() }",
        "class K { static { this.f(); } static f() { return s } } const s = 1;",
        "const K = class { m() { return s } }; const k = new K(); const s = 1;",
        "class K { m() { return s } } class L extends K {} new L(); const s = 1;",
        "class K { m() { return s } } const make = () => new K(); make(); const s = 1;",
        "class K { m() { return s } } [1].map(() => new K()); const s = 1;",
        "const k = make(); const s = 1; function make() { return new (class { m() { return s } }) }",
        "class K { m() { return s } } exports.K = K; load(); const s = 1;",
        "class K { m() { return s } } const s = new K();",
        "run(class { m() { return s } }); const s = 1;",
        "class K { static get i() { return new K() } m = () => s } const k = K.i; const s = 1;",
        "class K { static get i() { return s } } const { i } = K; const s = 1;",
        "class K { static set i(v) { s } } K.i = 2; const s = 1;",
        "class K { static get i() { return s } static v = K.i } const s = 1;",
        "class K { get [key()]() { return s } } let L; L = K; new L(); const s = 1;",
    ] {
        assert_eq!(shared(body), ["s="], "{body}");
    }
    assert_eq!(
        shared("class K { m() { s = 2 } } new K(); let s = 1;"),
        ["s"]
    );
    assert_eq!(
        shared("class K { m() { return s } } new K(); let s = 1; s++;"),
        ["s"]
    );
}

#[test]
fn a_class_that_is_only_defined_first_is_untouched() {
    for body in [
        "class K { m() { return s } } const s = 1; new K().m();",
        "class K { m() { return s } } exports.K = K; const s = () => 1;",
        "class K { m() { return s } } const s = 1; module.exports = { K };",
        "class K { get v() { return s } } exports.K = K; const s = 1;",
        "class K { get v() { return s } } const v = other.v; const s = 1;",
        "class K { static cache = new Map(); m() { return s } } const s = 1;",
        "class K extends mixin(Base) { m() { return s } } const s = 1;",
        "class K { static f = () => s } const s = 1; K.f();",
        "const s = 1; class K { m() { return s } } new K();",
        "class K { m(s) { return s } } new K(); const s = 1;",
        "class K { m() { return this.s } } new K(); const s = 1;",
        "class K { m() { return 1 } } new K(); const s = 1;",
        "class K { m() { return s } } new K(); var s = 1;",
        "const o = { m() { return s } }; o.m(); const s = 1;",
        "function make() { return new (class { m() { return s } }) } const s = 1; make();",
        "class K { m() { return s } } other(); const s = 1; new K();",
    ] {
        assert!(shared(body).is_empty(), "{body}");
    }
}

/// The rewritten module as source text.
fn text(source: &str) -> String {
    use swc_common::{sync::Lrc, SourceMap};
    let module = rewrite(&parse(source)).expect("rewritten");
    let mut out = Vec::new();
    let map: Lrc<SourceMap> = Default::default();
    let mut emitter = swc_ecma_codegen::Emitter {
        cfg: swc_ecma_codegen::Config::default().with_minify(true),
        cm: map.clone(),
        comments: None,
        wr: swc_ecma_codegen::text_writer::JsWriter::new(map, "", &mut out, None),
    };
    emitter.emit_module(&module).unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn a_binding_assigned_nowhere_is_kept_beside_its_closure() {
    let out = text(
        "function f() { 'use strict'; class K { m(a = s) { return { s, x: s(a) } } } \
         new K(); const s = 1, t = 2; }",
    );
    let object = "const __perry_forward_0={v0:void 0 as any,g0:()=>s};";
    let read = "(__perry_forward_0.v0??__perry_forward_0.g0())";
    let use_strict = out.find("use strict").unwrap();
    assert!(use_strict < out.find(object).expect(&out), "{out}");
    assert!(
        out.contains(&format!("m(a={read}){{return{{s:{read},x:{read}(a)}}")),
        "{out}"
    );
    assert!(
        out.contains("const s=1,t=2;__perry_forward_0.v0=s"),
        "{out}"
    );
}

#[test]
fn an_assigned_binding_goes_through_accessors() {
    let out = text(
        "function f() { class K { m() { s = () => 1; s++; s += 2; [s] = [3]; \
         ({ s, a: s = 4 } = o); for (s of []); s(); let t = s; } } new K(); let s = 0; }",
    );
    let v = "__perry_forward_0.v0";
    for part in [
        "get v0(){return s;}".to_string(),
        "set v0(__perry_value){s=__perry_value;}".to_string(),
        format!("{v}={{s:()=>1}}.s"),
        format!("{v}++"),
        format!("{v}+=2"),
        format!("[{v}]=[3]"),
        format!("{{s:{v},a:{v}=4}}=o"),
        format!("for({v} of[])"),
        format!("(0,{v})()"),
        format!("let t={v}"),
    ] {
        assert!(out.contains(&part), "{part} in {out}");
    }
    assert!(!out.contains(&format!("{v}=s")), "{out}");
}
