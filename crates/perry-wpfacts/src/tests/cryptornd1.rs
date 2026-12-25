//! CRYPTORND1 (RTOBJ28): node's `crypto.randomBytes` called as the module's
//! function value (next.js `trace/shared.js`: `(0, _nodecrypto.randomBytes)(8)
//! .toString('hex')`). Its effects are declared where perry-stdlib runs it
//! (crypto/random.rs): the size is validated without conversion (a
//! non-number's error message runs `describe_received`); one argument returns
//! a fresh Buffer; with a second the call returns undefined and calls a
//! function there later with `(null, buffer)`. Main: the result was ⊤
//! ("result: argument of builtin Module(\"node:crypto\").randomBytes") and
//! the arguments escaped.

use super::*;
use crate::model::prim;

/// The program as perry compiles it: `node:crypto` is the realm's module
/// (no `foreign_code` marking).
fn program(src: &str) -> ProgramFacts {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    compute(&[("t.ts".to_string(), &hir)], &cfg)
}

fn stop_blocks(src: &str) -> Vec<String> {
    crate::topstop::capture_on();
    let _ = program(src);
    crate::topstop::take_captured()
}

/// The one unknown value the member makes is its callback's `this`, node's
/// `RandomBytesJob` (#17706). The capture holds the first block only, so the
/// tests also check the values the program keeps.
fn assert_only_the_receiver_is_unknown(stops: &[String]) {
    assert!(
        stops
            .iter()
            .all(|s| s.contains("node:crypto.randomBytes: a value of unknown code")),
        "{stops:#?}"
    );
}

/// `rb` is the module's function value the program calls (next.js calls
/// `(0, _nodecrypto.randomBytes)(8)` on a CommonJS module object); `c` is
/// the module, whose direct `c.randomBytes(n)` the HIR names itself.
const R: &str = "class R { v: any; constructor(v: any) { this.v = v; } }\n\
                 const c: any = require(\"node:crypto\");\n\
                 function pick(o: any) { return o.randomBytes; }\n\
                 const rb: any = pick(c);\n";

/// The next.js line: the result is known.
#[test]
fn random_bytes_value_call_creates_no_top() {
    let src = format!(
        "{R}const id = rb(8).toString(\"hex\");\n\
         const r = new R(id);\nconsole.log(r.v);\n"
    );
    assert_only_the_receiver_is_unknown(&stop_blocks(&src));
    let pf = program(&src);
    let v = &field(tmpl(&pf, "R"), "v").kind;
    assert!(!v.top, "{}", v.desc());
}

/// One argument: the result is the fresh Buffer only (no `undefined`).
#[test]
fn random_bytes_sync_result_is_a_buffer() {
    let src = format!("{R}const r = new R(rb(8));\nconsole.log(r.v);\n");
    let pf = program(&src);
    let v = &field(tmpl(&pf, "R"), "v").kind;
    assert!(
        !v.top && v.prims == 0 && (!v.objs.is_empty() || v.builtin_objs > 0),
        "{}",
        v.desc()
    );
}

/// The callback form returns undefined and calls the callback with
/// `(null, buffer)`: the callback's stores are seen, its arguments known.
#[test]
fn random_bytes_callback_gets_null_and_a_buffer() {
    let src = format!(
        "{R}const e = new R(0);\nconst b = new R(0);\n\
         const r = new R(rb(8, (err: any, buf: any) => {{ e.v = err; b.v = buf; }}));\n\
         console.log(r.v, e.v, b.v);\n"
    );
    assert_only_the_receiver_is_unknown(&stop_blocks(&src));
    let pf = program(&src);
    let t = tmpl(&pf, "R");
    let v = &field(t, "v").kind;
    assert!(!v.top, "{}", v.desc());
    assert!(v.prims & prim::NULL != 0, "callback err: {}", v.desc());
    assert!(v.prims & prim::UNDEF != 0, "async result: {}", v.desc());
    assert!(
        !v.objs.is_empty() || v.builtin_objs > 0,
        "callback buffer: {}",
        v.desc()
    );
}

/// A program object given as the size is described (ShallowInspect: its
/// `constructor` is read), not handed on: it does not escape.
#[test]
fn random_bytes_object_size_does_not_escape() {
    let src = format!(
        "class S {{ k: number = 1; }}\nconst s = new S();\n{R}\
         try {{ rb(s); }} catch (e) {{ console.log(e); }}\nconsole.log(s.k);\n"
    );
    let pf = program(&src);
    let t = tmpl(&pf, "S");
    assert!(t.escape.is_none(), "{}", pf.dump_text());
}

/// The direct call the HIR names (`Expr::CryptoRandomBytes`): the member's
/// one-argument call, a Buffer (main: a primitive container, every primitive).
#[test]
fn random_bytes_direct_call_is_a_buffer() {
    let src = format!("{R}const r = new R(c.randomBytes(8));\nconsole.log(r.v);\n");
    let pf = program(&src);
    let v = &field(tmpl(&pf, "R"), "v").kind;
    assert!(
        !v.top && v.prims == 0 && (!v.objs.is_empty() || v.builtin_objs > 0),
        "{}",
        v.desc()
    );
}

/// The callback's `this` is an object the program does not know (#17706): no
/// test of it folds.
#[test]
fn random_bytes_callback_receiver_is_unknown() {
    let src = format!(
        "{R}const r = new R(0);\n\
         rb(8, function (this: any) {{ r.v = this; }});\nconsole.log(r.v);\n"
    );
    let pf = program(&src);
    let v = &field(tmpl(&pf, "R"), "v").kind;
    assert!(v.top, "{}", v.desc());
}
