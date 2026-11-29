//! URL setters (WHATWG URL 6.1: href, protocol, username, password, host,
//! hostname, port, pathname, search, hash) are declared in the realm:
//! `coerce(arg(0), ToPrimitive); returns(prim(undefined))` (USVString
//! conversion, then only the URL's own record and its URLSearchParams list
//! change). A program store through one that a generic [[Set]] reaches
//! (`this.url.hash = v` inside a program accessor, perry-web browser.ts
//! `Location`: the store finds the realm accessor on `URL.prototype`)
//! runs that declaration: no ⊤ is made there, and a read of the URL after
//! it is a string, the stored value's text among them. A member a URL's
//! prototype does not own (`t.onUpdate(t)`, three.js `texture.onUpdate`) is
//! `Object.prototype`'s or absent: its argument goes nowhere.
use super::*;
use crate::model::prim;

const SRC: &str = "class B {\n\
       url: any;\n\
       h: any = 0;\n\
       s: any = 0;\n\
       x: any = 0;\n\
       constructor(u: string) { this.url = new URL(u); }\n\
       set hash(v: string) {\n\
         this.url.hash = v;\n\
         this.url.search = v;\n\
         this.url.href = \"http://b/\" + v;\n\
         this.h = this.url.hash;\n\
         this.s = this.url.href;\n\
         this.x = this.url.x;\n\
       }\n\
     }\n\
     const b = new B(\"http://a/\");\n\
     b.hash = \"x\";\n\
     class D { }\n\
     b.hash = new D() as any;\n\
     console.log(b.h, b.s, b.x);\n";

#[test]
fn url_setter_store_makes_no_top() {
    let ast = perry_parser::parse_typescript(SRC, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    let blocks = crate::topstop::take_captured();
    // The first ⊤ the solve makes stops it (`PERRY_FACTS_STOP_ON_TOP`): the
    // program makes none.
    assert!(blocks.is_empty(), "{}", blocks.join("\n"));
}

#[test]
fn url_read_after_a_setter_is_a_string() {
    let pf = facts(SRC);
    for k in ["h", "s"] {
        let f = field(tmpl(&pf, "B"), k).kind.clone();
        assert!(!f.top, "{k}: {f:?}");
        assert_ne!(f.prims & prim::STR, 0, "{k}: {f:?}");
    }
    // The setter keeps nothing of its argument: no key of the URL holds
    // the stored object (an undeclared setter stores ⊤ under any key).
    let x = field(tmpl(&pf, "B"), "x").kind.clone();
    assert!(!x.top && x.objs.is_empty(), "x: {x:?}");
}

#[test]
fn url_absent_member_call_hands_nothing() {
    let src = "declare function external(x?: unknown): any;\n\
       class Svc { marker = 3; leak() { external(this); } }\n\
       function g(a: any) { return a.marker; }\n\
       const o: any = new Svc();\n\
       function up(t: any, x: any) { if (t.onUpdate) t.onUpdate(x); }\n\
       up(new URL(\"http://a/\"), o);\n\
       up(new URLSearchParams(\"a=1\"), o);\n\
       console.log(g(o));\n";
    let pf = facts(src);
    let v = &site(&pf, "marker").verdict;
    assert!(!matches!(v, Verdict::No(_)), "{v:?}");
}
