//! MATHB1: the intrinsic-callee verdict of a builtin namespace call
//! (`IntrinsicCallee`, derive/callee.rs `namespace_callee`). A call `N.m(…)`, the
//! HIR pair `NamespacePatched(N) ? N.m(…) : <intrinsic>` (lowered for every
//! direct namespace call under `namespace_pairs`), is one ordinary member
//! call, and the alias `const c = N.m; c(…)` one value call: the verdict
//! says the callee is exactly the original builtin `N.m`, untouched.
//! PRESENT for programs that never write `N.m`; ABSENT wherever a value
//! other than the original may reach the member: a store through any
//! reference, a writer builtin, a delete, an unknown key on N, a ⊤ store.
use super::*;

/// Lower `src` the way the compiler does (the patched-builtins scan first),
/// every direct namespace call as the pair, then solve.
fn solve(src: &str) -> ProgramFacts {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let mut set = perry_hir::PatchedBuiltins::new();
    perry_hir::scan_patched_builtins(&module, &mut set);
    set.namespace_pairs = true;
    perry_hir::set_patched_builtins(std::sync::Arc::new(set));
    let hir = perry_hir::lower_module(&module, "t", "t.ts");
    perry_hir::clear_patched_builtins();
    let hir = hir.expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    cfg.namespace_pairs = true;
    compute(&[("t.ts".to_string(), &hir)], &cfg)
}

/// The intrinsic-callee lines of the dump (`I <start> .<key> <verdict>`)
/// for `key` (`()` for a value call).
fn ic(src: &str, key: &str) -> Vec<String> {
    let pf = solve(src);
    let d = pf.dump_text();
    let v: Vec<String> = d
        .lines()
        .filter_map(|l| l.strip_prefix("I "))
        .filter_map(|l| {
            let (_, rest) = l.split_once(" .")?;
            let (k, verdict) = rest.split_once(' ')?;
            (k == key).then(|| verdict.to_string())
        })
        .collect();
    eprintln!("MB1 {key}: {v:?}");
    v
}

fn present(src: &str, key: &str, name: &str) {
    let v = ic(src, key);
    let want = format!("exact {name}");
    assert!(
        !v.is_empty() && v.iter().all(|x| *x == want),
        "{key}: {v:?}\n{src}"
    );
}

fn absent(src: &str, key: &str, name: &str) {
    let v = ic(src, key);
    let want = format!("exact {name}");
    assert!(v.iter().all(|x| *x != want), "{key}: {v:?}\n{src}");
}

const X: &str = "const x = Number(process.argv[2]);\nconst f = (y: number) => 42 + y;\n";

fn p(body: &str) -> String {
    format!("{X}{body}\nconsole.log(Math.sin(x), Math.cos(x), f(1));\n")
}

// ---- PRESENT ----

#[test]
fn mathb1_plain_call() {
    present(&p(""), "sin", "Math.sin");
}

#[test]
fn mathb1_alias_call() {
    present(
        &p("const c = Math.sin;\nconsole.log(c(x));"),
        "()",
        "Math.sin",
    );
}

#[test]
fn mathb1_namespace_passed_and_read() {
    let src = p("function g(m: any) { return m.PI }\nconsole.log(g(Math));");
    present(&src, "sin", "Math.sin");
}

#[test]
fn mathb1_global_in_field_unrelated_member() {
    let src = p("const ctx: any = {};\nctx.self = globalThis;\nctx.self.setTimeout(() => {}, 0);");
    present(&src, "sin", "Math.sin");
}

/// RED (MATHB2 3): the store `Math.cos = f` hands `f` to unknown code (E20,
/// builtins/methods.rs `tok_store` -> `sink_node` -> `escape_body`), which
/// holds the realm (`hold_realm`): every realm member then counts as
/// written (`realm_replaced`), `Math` read off the global is any value, and
/// the `Math.sin` site is refused. Fix (next phase): a store on a namespace
/// whose members no realm algorithm reads hands the value to nobody.
#[test]
fn mathb1_other_member_written() {
    let src = p("(Math as any).cos = f;");
    present(&src, "sin", "Math.sin");
    absent(&src, "cos", "Math.cos");
}

// ---- ABSENT (KEEP) ----

#[test]
fn mathb1_keep_direct_store() {
    absent(&p("(Math as any).sin = f;"), "sin", "Math.sin");
}

#[test]
fn mathb1_keep_store_through_alias() {
    absent(&p("const m: any = Math;\nm.sin = f;"), "sin", "Math.sin");
}

#[test]
fn mathb1_keep_store_through_computed_global() {
    absent(
        &p("(globalThis as any)['Ma' + 'th'].sin = f;"),
        "sin",
        "Math.sin",
    );
}

#[test]
fn mathb1_keep_unknown_key_writer() {
    let src = p("function w(o: any, k: string) { o[k] = f }\nw(Math, process.argv[2]);");
    absent(&src, "sin", "Math.sin");
    absent(&src, "cos", "Math.cos");
}

#[test]
fn mathb1_keep_object_assign() {
    absent(&p("Object.assign(Math, { sin: f });"), "sin", "Math.sin");
}

#[test]
fn mathb1_keep_define_property() {
    absent(
        &p("Object.defineProperty(Math, 'sin', { value: f });"),
        "sin",
        "Math.sin",
    );
}

#[test]
fn mathb1_keep_reflect_set() {
    absent(&p("Reflect.set(Math, 'sin', f);"), "sin", "Math.sin");
}

#[test]
fn mathb1_keep_delete() {
    absent(&p("delete (Math as any).sin;"), "sin", "Math.sin");
}

#[test]
fn mathb1_keep_conditional_write() {
    absent(
        &p("if (process.argv[2]) (Math as any).sin = f;"),
        "sin",
        "Math.sin",
    );
}

#[test]
fn mathb1_keep_unknown_receiver_unknown_key() {
    let src = p("const o: any = (globalThis as any)[process.argv[2]];\no[process.argv[3]] = f;");
    absent(&src, "sin", "Math.sin");
}

#[test]
fn mathb1_keep_proxy_store() {
    absent(
        &p("const q: any = new Proxy(Math, {});\nq.sin = f;"),
        "sin",
        "Math.sin",
    );
}

#[test]
fn mathb1_keep_alias_after_write() {
    let src = p("const m: any = Math;\nm.sin = f;\nconst c = Math.sin;\nconsole.log(c(x));");
    absent(&src, "()", "Math.sin");
}

// ---- fixtures of the stopped line (s/me1/fx, s/me6/v) ----

#[test]
fn mathb1_fx_d1() {
    absent(
        r#"function w(o: any, k: string) { o[k] = (x: number) => 42; }
w(Math, process.argv[2]); const f = Math.sin; console.log(f(1));
"#,
        "()",
        "Math.sin",
    );
}

#[test]
fn mathb1_fx_d2() {
    absent(
        r#"const g: any = globalThis; g["Ma" + "th"].sin = (x: number) => 42; const f = Math.sin; console.log(f(1));
"#,
        "()",
        "Math.sin",
    );
}

#[test]
fn mathb1_fx_d3() {
    absent(
        r#"const M: any = Math; M.sin = (x: number) => 42; const f = Math.sin; console.log(f(1));
"#,
        "()",
        "Math.sin",
    );
}

#[test]
fn mathb1_fx_d4() {
    absent(
        r#"function w(o: any, k: string) { o[k] = (x: number) => 42; }
const f = Math.sin; w(Math, process.argv[2]); console.log(f(1), Math.sin(1));
"#,
        "sin",
        "Math.sin",
    );
}

#[test]
fn mathb1_fx_d4_alias() {
    absent(
        r#"function w(o: any, k: string) { o[k] = (x: number) => 42; }
const f = Math.sin; w(Math, process.argv[2]); console.log(f(1), Math.sin(1));
"#,
        "()",
        "Math.sin",
    );
}

#[test]
fn mathb1_fx_d5() {
    absent(
        r#"function w(o:any,k:string){o[k]=(x:number)=>42}
w(Math,process.argv[2]); console.log(Math.sin(1))
"#,
        "sin",
        "Math.sin",
    );
}

#[test]
fn mathb1_fx_g6() {
    present(
        r#"function keep( o: any ) { return o }
keep( globalThis );
class Q { a: number; b: number; constructor() { this.a = 1; this.b = 2; Object.defineProperty( this, "id", { value: 7 } ) } }
const qs: Q[] = []; for ( let i = 0; i < 100; i++ ) qs.push( new Q() ); const o = { z: 3 };
let t = 0; for ( let r = 0; r < 20000; r++ ) for ( let i = 0; i < 100; i++ ) { const q = qs[ i ]; t += q.a * q.b + o.z }
console.log( t, (qs[ 0 ] as any).id );
"#,
        "defineProperty",
        "Object.defineProperty",
    );
}

#[test]
fn mathb1_fx_g6n() {
    present(
        r#"function keep( o: any ) { return o }
class Q { a: number; b: number; constructor() { this.a = 1; this.b = 2; Object.defineProperty( this, "id", { value: 7 } ) } }
const qs: Q[] = []; for ( let i = 0; i < 100; i++ ) qs.push( new Q() ); const o = { z: 3 };
let t = 0; for ( let r = 0; r < 20000; r++ ) for ( let i = 0; i < 100; i++ ) { const q = qs[ i ]; t += q.a * q.b + o.z }
console.log( t, (qs[ 0 ] as any).id );
"#,
        "defineProperty",
        "Object.defineProperty",
    );
}

#[test]
fn mathb1_fx_g7() {
    absent(
        r#"function keep( o: any ) { return o }
keep( globalThis );
const box: any = { r: null }; function pick(): any { return box.r }
class Q { a: number; b: number; constructor() { this.a = 1; this.b = 2; Object.defineProperty( this, "id", { value: 7 } ) } }
const qs: Q[] = []; for ( let i = 0; i < 100; i++ ) qs.push( new Q() );
box.r = Object; const k = process.argv.length > 99 ? "x" : "defineProperty";
const orig = Object.defineProperty; const o = pick(); o[ k ] = function ( t: any, kk: any, d: any ) { t.seen = kk; return t };
const q2: any = new Q(); o[ k ] = orig;
let t = 0; for ( let r = 0; r < 2000; r++ ) for ( let i = 0; i < 100; i++ ) { const q = qs[ i ]; t += q.a * q.b }
console.log( t, (qs[ 0 ] as any).id, q2.id, q2.seen, Object.keys( q2 ).join( "," ), "id" in q2 );
"#,
        "defineProperty",
        "Object.defineProperty",
    );
}

#[test]
fn mathb1_fx_g7c() {
    absent(
        r#"function keep( o: any ) { return o }
keep( globalThis );
const box: any = { r: null }; function pick(): any { return box.r }
class Q { a: number; b: number; constructor() { this.a = 1; this.b = 2; Object.defineProperty( this, "id", { value: 7 } ) } }
const qs: Q[] = []; for ( let i = 0; i < 100; i++ ) qs.push( new Q() );
box.r = Object; const k = process.argv.length > 99 ? "x" : "defineProperty";
const orig = Object.defineProperty; const o = box.r; o[ k ] = function ( t: any, kk: any, d: any ) { t.seen = kk; return t };
const q2: any = new Q(); o[ k ] = orig;
let t = 0; for ( let r = 0; r < 2000; r++ ) for ( let i = 0; i < 100; i++ ) { const q = qs[ i ]; t += q.a * q.b }
console.log( t, (qs[ 0 ] as any).id, q2.id, q2.seen, Object.keys( q2 ).join( "," ), "id" in q2 );
"#,
        "defineProperty",
        "Object.defineProperty",
    );
}

#[test]
fn mathb1_fx_g8() {
    absent(
        r#"function keep( o: any ) { return o }
keep( globalThis );
const box: any = { r: null }; function pick(): any { return box.r }
class Q { a: number; b: number; constructor() { this.a = 1; this.b = 2; Object.defineProperty( this, "id", { value: 7 } ) } }
const qs: Q[] = []; for ( let i = 0; i < 100; i++ ) qs.push( new Q() );
box.r = Object; const orig = Object.defineProperty;
function hack() { box.r.defineProperty = function ( t: any, kk: any, d: any ) { t.seen = kk; return t } }
if ( process.argv[ 2 ] ) hack();
const q2: any = new Q(); box.r.defineProperty = orig;
let t = 0; for ( let r = 0; r < 2000; r++ ) for ( let i = 0; i < 100; i++ ) { const q = qs[ i ]; t += q.a * q.b }
console.log( t, (qs[ 0 ] as any).id, q2.id, q2.seen, Object.keys( q2 ).join( "," ), "id" in q2 );
"#,
        "defineProperty",
        "Object.defineProperty",
    );
}

#[test]
fn mathb1_fx_g10() {
    absent(
        r#"function keep( o: any ) { return o }
keep( globalThis );
const box: any = { r: null }; function pick(): any { return box.r }
class Q { a: number; b: number; constructor() { this.a = 1; this.b = 2; Object.defineProperty( this, "id", { value: 7 } ) } }
const qs: Q[] = []; for ( let i = 0; i < 100; i++ ) qs.push( new Q() );
box.r = Object; const orig = Object.defineProperty;
const k2 = String( process.argv[ 2 ] ) === "sin" ? "defineProperty" : String( process.argv[ 2 ] ) + "q";
box.r[ k2 ] = function ( t: any, kk: any, d: any ) { t.seen = kk; return t };
const q2: any = new Q(); box.r[ k2 ] = orig;
let t = 0; for ( let r = 0; r < 2000; r++ ) for ( let i = 0; i < 100; i++ ) { const q = qs[ i ]; t += q.a * q.b }
console.log( t, (qs[ 0 ] as any).id, q2.id, q2.seen, Object.keys( q2 ).join( "," ), "id" in q2 );
"#,
        "defineProperty",
        "Object.defineProperty",
    );
}

// ---- MATHB1B: the pair keeps the facts of the code around it ----

/// A constructor that defines a key on `this` through the pair: the
/// intrinsic arm is the birth define (ctor_phase Rule BD-A), the generic
/// call binds nothing while `Object.defineProperty` is the original, so the
/// instance is no HARD object and its reads and stores stay proven.
/// RED (MATHB1B): ctor_phase registers the define (birth_defines = [id])
/// but the intrinsic arm still takes the non-birth E5 path
/// (gen_rest/builtin_objects.rs:118 `birth_define_owner`): next phase.
#[test]
fn mathb1b_ctor_define_through_the_pair() {
    let src = "let n = Number(process.argv[2]);\nclass A { x: number; constructor() { Object.defineProperty(this, 'id', { value: n++ }); this.x = Math.sin(n); } }\nconst a = new A();\nconsole.log(a.x, (a as any).id);\n";
    let pf = solve(src);
    let d = pf.dump_text();
    let bad: Vec<&str> = d
        .lines()
        .filter(|l| l.starts_with("S ") && l.contains("verdict=no"))
        .collect();
    eprintln!("MB1B {bad:?}");
    assert!(bad.is_empty(), "{bad:?}");
    assert!(
        ic(src, "defineProperty")
            .iter()
            .all(|v| v == "exact Object.defineProperty")
    );
}

// ---- MATHB2: the generic call's arguments ----

/// The generic call of the pair takes the nodes the intrinsic arm evaluated
/// its arguments to, by position: in `Math.max(h(f()), f())` the second
/// argument is the outer `f()` (f runs twice, h once), not the `f()` inside
/// `h(…)` that is structurally equal to it.
#[test]
fn mathb2_pair_args_by_position() {
    let src = "let n = Number(process.argv[2]);\nconst f = () => ++n;\nconst h = (y: number) => y * 2;\nconsole.log(Math.max(h(f()), f()));\n";
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "t.ts").expect("parses"),
    ));
    let mut set = perry_hir::PatchedBuiltins::new();
    perry_hir::scan_patched_builtins(ast, &mut set);
    set.namespace_pairs = true;
    perry_hir::set_patched_builtins(std::sync::Arc::new(set));
    let hir = perry_hir::lower_module(ast, "t", "t.ts");
    perry_hir::clear_patched_builtins();
    let hir = Box::leak(Box::new(hir.expect("lowers")));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.m.ns_pairs = true;
    g.m.max_work = 50_000_000;
    g.register_all();
    g.link_exports();
    g.walk_all();
    let pair: Vec<crate::model::CallId> =
        g.m.ns_pair_calls
            .iter()
            .filter(|&(_, &(_, k))| g.m.atoms[k as usize] == "max")
            .map(|(&c, _)| c)
            .collect();
    assert!(!pair.is_empty());
    let fr: Vec<crate::model::NodeId> =
        g.m.calls
            .iter()
            .filter(|c| c.args.is_empty())
            .map(|c| c.ret)
            .collect();
    let hc: Vec<&crate::model::CallSite> =
        g.m.calls
            .iter()
            .filter(|c| c.args.len() == 1 && fr.contains(&c.args[0]))
            .collect();
    assert_eq!(fr.len(), 2, "f runs twice");
    assert_eq!(hc.len(), 1, "h runs once");
    for c in pair {
        let gc = &g.m.calls[c as usize];
        eprintln!(
            "MB2 generic {c} args {:?} f rets {fr:?} h args {:?}",
            gc.args, hc[0].args
        );
        assert_eq!(gc.args.len(), 2);
        assert_eq!(gc.args[0], hc[0].ret, "first argument: h's result");
        assert!(
            fr.contains(&gc.args[1]) && gc.args[1] != hc[0].args[0],
            "second argument: the outer f()"
        );
    }
}

/// MATHB2 4: knob off, the pairs main emits (a `globalThis[k] = v` store
/// guards every direct namespace call by the shadow bit) keep main's walk of
/// both arms: no pair call is registered, and the dump (printed `MB2DUMP`)
/// equals main's for the same source (compared against the base tree).
#[test]
fn mathb2_main_pair_walk_unchanged() {
    let src = "const k = String(process.argv[2]);\n(globalThis as any)[k] = 3;\nclass P { v: number; constructor(x: number) { this.v = Math.sin(x); } }\nconst p = new P(Number(process.argv[2]));\nconsole.log(Math.max(p.v, Math.abs(p.v)), Object.keys(p).join(\",\"));\n";
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let mut set = perry_hir::PatchedBuiltins::new();
    perry_hir::scan_patched_builtins(&module, &mut set);
    perry_hir::set_patched_builtins(std::sync::Arc::new(set));
    let guarded = perry_hir::patched_builtins::namespace_call_guarded_by_scan();
    let hir = perry_hir::lower_module(&module, "t", "t.ts");
    perry_hir::clear_patched_builtins();
    assert!(guarded, "the store guards the namespace calls");
    let hir = hir.expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
    for l in pf.dump_text().lines() {
        eprintln!("MB2DUMP {l}");
    }
}

// ---- MATHB2 5: the verdict, refused and proven ----

#[test]
fn mathb2_keep_computed_unknown_key() {
    absent(
        &p("const k = String(process.argv[2]);\n(Math as any)[k] = f;"),
        "sin",
        "Math.sin",
    );
}

#[test]
fn mathb2_keep_global_math_replaced() {
    absent(
        &p("(globalThis as any).Math = { sin: f, cos: f };"),
        "sin",
        "Math.sin",
    );
}

/// Flow-insensitive: a write placed after the call in program order is
/// still a write of the member the call may read (a later run, a loop).
#[test]
fn mathb2_keep_write_after_the_call() {
    let src = format!("{X}console.log(Math.sin(x), f(1));\n(Math as any).sin = f;\n");
    absent(&src, "sin", "Math.sin");
}

/// A local object with a member named like the namespace's is no write of
/// the namespace.
#[test]
fn mathb2_unrelated_object_written() {
    let src = p(
        "const Math2: any = { sin: 0 };\nMath2.sin = f;\nconsole.log(Math2.sin(String(Math.random())));",
    );
    present(&src, "sin", "Math.sin");
}

// ---- Atomics ----

/// The namespace as the verdict names it.
const ATOMICS: &str = "Module(\"Atomics\")";

const ELEMENT_OPS: [(&str, &str); 9] = [
    ("load", "u, 0"),
    ("store", "u, 0, 1"),
    ("add", "u, 0, 1"),
    ("sub", "u, 0, 1"),
    ("and", "u, 0, 1"),
    ("or", "u, 0, 1"),
    ("xor", "u, 0, 1"),
    ("exchange", "u, 0, 1"),
    ("compareExchange", "u, 0, 1, 2"),
];

fn atomics(body: &str) -> String {
    let mut src = format!(
        "const u = new Int32Array(new SharedArrayBuffer(16));\n\
         const f = (...a: any[]) => 42;\n{body}\n"
    );
    for (op, args) in ELEMENT_OPS {
        src.push_str(&format!("console.log(Atomics.{op}({args}));\n"));
    }
    src
}

/// `Atomics` is an ordinary object the realm declares in full: a call of an
/// element operation is the original builtin while nothing writes it.
#[test]
fn atomics_element_calls_are_the_original_members() {
    for (op, _) in ELEMENT_OPS {
        present(&atomics(""), op, &format!("{ATOMICS}.{op}"));
    }
}

#[test]
fn atomics_keep_written_members() {
    for write in [
        "(Atomics as any).load = f;",
        "const m: any = Atomics;\nm.load = f;",
        "(Atomics as any)[process.argv[2]] = f;",
        "Object.defineProperty(Atomics, \"load\", { value: f });",
        "Object.assign(Atomics, { load: f });",
        "delete (Atomics as any).load;",
        "(globalThis as any).Atomics = { load: f };",
        "(globalThis as any)[process.argv[2]] = { load: f };",
        "(globalThis as any)[\"Ato\" + \"mics\"].load = f;",
    ] {
        absent(&atomics(write), "load", &format!("{ATOMICS}.load"));
    }
}

/// Negative control: `PERRY_FACTS_ATOMICS_NS=0` leaves the namespace
/// undescribed, so no call of it is proven the original.
#[test]
fn atomics_off_switch_proves_no_member() {
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "tests::mathb1::atomics_element_calls_are_the_original_members",
            "--nocapture",
        ])
        .env("PERRY_FACTS_ATOMICS_NS", "0")
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&child.stdout);
    assert!(out.contains("running 1 test"), "{out}");
    assert!(!child.status.success(), "the switch must turn the test red");
}
