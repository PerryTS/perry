//! R-UI-ROW (owner 2026-12-18): a perry/ui call by its dispatch row. The
//! runtime reads handles, strings and numbers as bits, calls a callback with
//! the row's declared values (any number of times, during the call or after
//! it), keeps a `Held` value and hands it back; a handle result is
//! native-born. A name without a row keeps the sink.
use super::*;

fn solve(src: &str, sabotage: Option<&str>) -> ProgramFacts {
    let path = "main.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "main", &path).expect("lowers");
    let list: Vec<(String, &perry_hir::Module)> = vec![(path, &hir)];
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    cfg.sabotage = sabotage.map(str::to_owned);
    crate::compute(&list, &cfg)
}

/// Whether the first site `.key` after `marker` is proven.
fn proven(pf: &ProgramFacts, src: &str, key: &str, marker: &str) -> bool {
    let at = src.find(marker).expect("marker") as u32;
    let s = pf
        .sites
        .iter()
        .filter(|s| s.key == key && s.byte_offset >= at)
        .min_by_key(|s| s.byte_offset)
        .unwrap_or_else(|| panic!("site .{key} after {marker:?} in\n{}", pf.dump_text()));
    !matches!(s.verdict, Verdict::No(_))
}

/// Per named function: its first parameter's (⊤, a native-born value, the
/// template names of its object tokens, primitives).
struct Param {
    top: bool,
    native: bool,
    objs: Vec<String>,
    prim: u16,
}

fn params(src: &str, sabotage: Option<&str>) -> std::collections::BTreeMap<String, Param> {
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "main.ts").unwrap(),
    ));
    let hir = perry_hir::lower_module(ast, "main", "main.ts").unwrap();
    let hirs = vec![("main.ts", &*Box::leak(Box::new(hir)))];
    let mut g = crate::r#gen::Gen::new(hirs, false, true);
    g.m.max_work = 50_000_000;
    g.ui_row_sabotage = sabotage == Some("uirow");
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    let m = &g.m;
    m.funcs
        .iter()
        .filter(|f| !f.params.is_empty())
        .map(|f| {
            let n = &m.nodes[f.params[0] as usize];
            let toks = n.pts.to_sorted();
            let objs = toks
                .iter()
                .filter_map(|&t| match m.toks[t as usize] {
                    crate::model::TokKind::Obj(tm, _) => Some(m.tmpls[tm as usize].display.clone()),
                    _ => None,
                })
                .collect();
            let name = f.name.rsplit(':').next().unwrap().to_string();
            let p = Param {
                top: toks.contains(&crate::model::TOP),
                native: toks.iter().any(|&t| m.is_native_value(t)),
                objs,
                prim: n.prim,
            };
            (name, p)
        })
        .collect()
}

const NUM: u16 = crate::model::prim::NUM;

/// F1: the onFrame loop. The frame callback gets two Numbers; nothing the
/// program handed perry/ui escapes.
#[test]
fn f1_an_onframe_loop_gets_numbers_and_hands_nothing_over() {
    let src = r#"import { App, BloomView, onFrame } from "perry/ui";
class P { x = 1; }
const p = new P();
let n = 0;
function frame(t: number, d: number): void { n += p.x + t + d; if (n < 100) onFrame(frame); }
onFrame(frame);
App({ title: "t", width: 10, height: 10, body: BloomView(10, 10) });
/*M*/ console.log(p.x);
"#;
    let pf = solve(src, None);
    assert!(proven(&pf, src, "x", "/*M*/"), "{}", pf.dump_text());
    let ps = params(src, None);
    let t = &ps["frame"];
    assert!(
        !t.top && !t.native && t.objs.is_empty() && t.prim == NUM,
        "{:?}",
        (t.top, t.native, &t.objs, t.prim)
    );
    // Negative control `uirow`: called with no arguments, the parameter holds
    // no Number.
    let s = params(src, Some("uirow"));
    assert_eq!(s["frame"].prim & NUM, 0);
}

/// F2: stored by the program and also called directly: the parameter holds
/// what the direct call passes and the runtime's Numbers, nothing else.
#[test]
fn f2_a_callback_also_called_directly_holds_both_and_no_more() {
    let src = r#"import { onFrame } from "perry/ui";
class Q { y = 2; }
const q = new Q();
const keep: any = { f: null };
function frame(t: any, d: any): void { console.log(typeof t, d); }
keep.f = frame;
keep.f(q, "direct");
onFrame(frame);
"#;
    let ps = params(src, None);
    let t = &ps["frame"];
    assert!(!t.top && !t.native, "{:?}", t.objs);
    assert_eq!(t.prim, NUM);
    assert_eq!(t.objs.len(), 1, "{:?}", t.objs);
}

/// F3: a handler replaced later: both are called with the pointer record,
/// and the record's declared keys hold Numbers (the runtime lays the record
/// out, so its reads stay unproven; what they read is exact).
#[test]
fn f3_a_replaced_handler_reads_the_declared_record() {
    let src = r#"import { BloomView, widgetSetOnMouseDown } from "perry/ui";
function useX(n: any): void { console.log(n); }
function useButton(n: any): void { console.log(n); }
const v = BloomView(10, 10);
let h = (e: any): void => { useX(e.x); };
widgetSetOnMouseDown(v, h);
h = (e: any): void => { useButton(e.button); throw new Error("boom"); };
widgetSetOnMouseDown(v, h);
"#;
    let ps = params(src, None);
    for f in ["useX", "useButton"] {
        let p = &ps[f];
        assert!(
            !p.top && !p.native && p.objs.is_empty(),
            "{f}: {:?}",
            p.objs
        );
        assert_eq!(p.prim, NUM, "{f}");
    }
}

/// F4: what an onFrame callback throws is reported as uncaught (the runtime
/// traps it): a `try` around the registering call never catches it.
#[test]
fn f4_an_onframe_throw_is_not_caught_by_the_registering_try() {
    let src = r#"import { onFrame } from "perry/ui";
class Boom { z = 1; }
function handler(e: any): void { console.log(e); }
try { onFrame(() => { throw new Boom(); }); } catch (e) { handler(e); }
"#;
    let ps = params(src, None);
    let h = &ps["handler"];
    assert!(
        !h.top && !h.objs.iter().any(|o| o.contains("Boom")),
        "{:?}",
        h.objs
    );
}

/// F5: re-entrant onFrame: a callback registered inside a frame gets
/// Numbers only.
#[test]
fn f5_reentrant_onframe_adds_no_value() {
    let src = r#"import { onFrame } from "perry/ui";
const keep: any = {};
function setLast(a: any): void { keep.last = a; }
function frame(t: number): void { onFrame(frame); onFrame((a: any) => setLast(a)); }
onFrame(frame);
"#;
    let ps = params(src, None);
    let s = &ps["setLast"];
    assert!(!s.top && !s.native && s.objs.is_empty() && s.prim == NUM);
}

/// F6: results by the row: a widget is native-born, a number is a Number,
/// and a widget handed back is read as bits.
#[test]
fn f6_results_follow_the_row() {
    let src = r#"import { BloomView, bloomViewGetNativeHandle, cancelFrame, onFrame } from "perry/ui";
class P { x = 1; }
const p = new P();
function w(v: any): void { console.log(typeof v); }
function h(n: any): void { console.log(n + 1); }
const v: any = BloomView(10, 10);
w(v);
h(bloomViewGetNativeHandle(v));
cancelFrame(onFrame(() => {}));
/*M*/ console.log(p.x);
"#;
    let pf = solve(src, None);
    assert!(proven(&pf, src, "x", "/*M*/"), "{}", pf.dump_text());
    let ps = params(src, None);
    assert!(ps["w"].native && !ps["w"].top);
    assert!(!ps["h"].top && ps["h"].prim == NUM && ps["h"].objs.is_empty());
}

/// F8: a perry/ui call codegen lowers without a row (ForEach) keeps the
/// sink: its callback may be called with anything.
#[test]
fn f8_no_row_keeps_the_sink() {
    let src = r#"import { ForEach, State } from "perry/ui";
function cb(e: any): any { console.log(e); return null; }
ForEach(State(3), cb);
"#;
    let ps = params(src, None);
    assert!(ps["cb"].top);
}

/// F9: App's config literal (HIR gives it a layout class): codegen reads the
/// keys it knows by their kinds and never hands the literal over, so a
/// program object under a key App does not read stays the program's.
#[test]
fn f9_app_config_literal_hands_nothing_over() {
    let src = r#"import { App, BloomView } from "perry/ui";
class P { x = 1; }
const p = new P();
App({ title: "t", width: 10, height: 10, body: BloomView(10, 10), extra: p });
/*M*/ console.log(p.x);
"#;
    let pf = solve(src, None);
    assert!(proven(&pf, src, "x", "/*M*/"), "{}", pf.dump_text());
}

/// F10: a stack (`ArgKind::Widgets`): an array literal's elements and a
/// spacing are read as bits, so a program object among them stays the
/// program's, in either call shape; a children array that is no literal is
/// walked by element [[Get]], so its index getter runs.
#[test]
fn f10_stack_children_are_read_as_handles() {
    let src = r#"import { VStack, HStack, Text } from "perry/ui";
class P { x = 1; }
const p = new P();
VStack(0, [Text("a"), p as any]);
HStack([p as any, Text("b")]);
/*M*/ console.log(p.x);
"#;
    let pf = solve(src, None);
    assert!(proven(&pf, src, "x", "/*M*/"), "{}", pf.dump_text());

    // The getter runs: `last` may be a Q at the read. Negative control
    // `uistack` (no walk): the read sees a P only.
    let src = r#"import { VStack, Text } from "perry/ui";
class P { x = 1; y = 2; }
class Q { y = 7; z = 8; x = 5; }
let last: any = new P();
const kids: any[] = [];
Object.defineProperty(kids, 0, { get() { last = new Q(); return Text("a"); }, enumerable: true, configurable: true });
VStack(8, kids);
/*M*/ console.log(last.x);
"#;
    let recv_q = |pf: &ProgramFacts| {
        let d = pf.dump_text();
        d.lines()
            .find(|l| l.starts_with("S ") && l.contains(" .x "))
            .unwrap_or_else(|| panic!("no .x site in\n{d}"))
            .contains("main.ts:Q")
    };
    assert!(recv_q(&solve(src, None)));
    assert!(!recv_q(&solve(src, Some("uistack"))));
}

/// F11: a style literal is not modeled: a program object in it is sunk.
#[test]
fn f11_stack_style_keeps_the_sink() {
    let src = r#"import { VStack, Text } from "perry/ui";
class P { x = 1; }
const p = new P();
VStack(0, [Text("a")], { opacity: p as any });
/*M*/ console.log(p.x);
"#;
    let pf = solve(src, None);
    assert!(!proven(&pf, src, "x", "/*M*/"), "{}", pf.dump_text());
}

/// F12: a table call is read by the slot each argument fills. The 2-argument
/// `appSetTimer(intervalMs, cb)` fills the row's (app, intervalMs, cb) from the
/// second slot on, so `cb` is the callback the runtime calls. Negative control
/// `uishape` (by position: `cb` read as a number): the call is not seen.
#[test]
fn f12_table_call_by_its_slots() {
    let src = r#"import { appSetTimer, Text } from "perry/ui";
class P { x = 1; y = 2; }
class Q { y = 7; z = 8; x = 5; }
let last: any = new P();
appSetTimer(5, () => { last = new Q(); });
Text("a", { opacity: 1 });
/*M*/ console.log(last.x);
"#;
    let recv_q = |pf: &ProgramFacts| {
        let d = pf.dump_text();
        d.lines()
            .find(|l| l.starts_with("S ") && l.contains(" .x "))
            .unwrap_or_else(|| panic!("no .x site in\n{d}"))
            .contains("main.ts:Q")
    };
    assert!(recv_q(&solve(src, None)));
    assert!(!recv_q(&solve(src, Some("uishape"))));
}

/// F13: a config that is no literal at the call (bound to a const local) is
/// read by [[Get]], so a getter on it may run: the facts keep the sink. The
/// getter is a literal accessor, so that read is its only caller (without
/// the call `last` holds only a P). Negative control `uishape` (a config
/// that is no literal is not read): the getter is not called.
#[test]
fn f13_bound_config_is_read_by_get() {
    let src = r#"import { Image } from "perry/ui";
class P { x = 1; y = 2; }
class Q { y = 7; z = 8; x = 5; }
let last: any = new P();
const o = { get url(): string { last = new Q(); return "u"; }, alt: "a" };
Image(o);
/*M*/ console.log(last.x);
"#;
    let recv_q = |pf: &ProgramFacts| {
        let d = pf.dump_text();
        d.lines()
            .find(|l| l.starts_with("S ") && l.contains(" .x "))
            .unwrap_or_else(|| panic!("no .x site in\n{d}"))
            .contains("main.ts:Q")
    };
    assert!(recv_q(&solve(src, None)));
    assert!(!recv_q(&solve(&src.replace("Image(o);\n", ""), None)));
    assert!(!recv_q(&solve(src, Some("uishape"))));
}
