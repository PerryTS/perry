//! CHB2: a class private field read is brand-guarded (`PrivateGuard`): a
//! receiver without the element throws first, so the read never sees the key
//! absent (no `undefined` for absence), and it consults no prototype. The
//! guard's value is its receiver's. Before, the read of a private Map field
//! held `undefined` beside the Map: calls on it were "primitive receiver"
//! or never NativeMember, and the entries a `get` returns did not flow.
use super::*;

fn verdicts(pf: &ProgramFacts, key: &str, call: bool) -> Vec<Verdict> {
    let mut s: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == key && s.is_call == call)
        .collect();
    s.sort_by_key(|s| (s.module, s.byte_offset));
    s.iter().map(|s| s.verdict.clone()).collect()
}

fn all(v: &[Verdict], want: fn(&Verdict) -> bool) -> bool {
    !v.is_empty() && v.iter().all(want)
}

const TABLE: &str = r#"
export class E {
  #t: Map<string, any> = new Map<string, any>();
  n: number = 0;
  put(k: string, v: number): void {
    if (this.#t.size > 9) this.#t.clear();
    this.#t.set(k, { v, d: 1 });
  }
  at(k: string): number {
    const e = this.#t.get(k);
    this.n = this.n + 1;
    return e === undefined ? 0 : e.v + e.d;
  }
}
"#;
const MAIN: &str =
    "import { E } from './a'; const e = new E(); e.put('a', 1); console.log(e.at('a'), e.n);";

#[test]
fn a_private_map_field_initializer_reaches_its_reads() {
    let pf = modules(&[("a", TABLE), ("m", MAIN)]);
    let dump = || pf.dump_text();
    // Base: "primitive receiver" (the read held only `undefined`).
    for key in ["set", "get", "clear"] {
        let v = verdicts(&pf, key, true);
        assert!(
            all(&v, |v| *v == Verdict::NativeMember),
            "{key}: {v:?}\n{}",
            dump()
        );
    }
    let v = verdicts(&pf, "size", false);
    assert!(all(&v, |v| *v == Verdict::NativeMember), "size: {v:?}");
    // What `get` returns is the literal `set` stored (base: dead site).
    for key in ["v", "d"] {
        let v = verdicts(&pf, key, false);
        assert!(
            all(&v, |v| matches!(v, Verdict::T0Mono)),
            "{key}: {v:?}\n{}",
            dump()
        );
    }
    // The private field keeps its entry in the layout where it is
    // declared (#8969, `perry_hir::private_names::construction_entries`): the
    // public field defined after it is at slot 1, as the runtime builds it.
    let n = verdicts(&pf, "n", false);
    assert!(all(&n, |v| matches!(v, Verdict::T0Mono)), "n: {n:?}");
    let e = pf
        .templates
        .iter()
        .find(|t| t.display.ends_with(":E"))
        .expect("E");
    assert!(e.prefix_stable && e.fixed_layout, "{}", pf.dump_text());
    let n = e.fields.iter().find(|f| f.key == "n").expect("n");
    assert_eq!(n.slot, Some(1), "{}", pf.dump_text());
}

#[test]
fn a_private_field_value_reaches_a_public_copy() {
    // Base: `pub` held only `num|undef`, while it holds the object.
    let pf = facts(
        r#"
        class C { #o: any = { a: 1 }; pub: any = 0; m(): void { this.pub = this.#o; } }
        const c = new C(); c.m(); console.log(c.pub.a);
        "#,
    );
    let p = field(tmpl(&pf, "C"), "pub");
    assert!(
        p.kind.desc().contains("obj{"),
        "{}\n{}",
        p.kind.desc(),
        pf.dump_text()
    );
    let a = verdicts(&pf, "a", false);
    assert!(
        all(
            &a,
            |v| !matches!(v, Verdict::No(r) if r.starts_with("primitive"))
        ),
        "{a:?}"
    );
}

#[test]
fn a_private_map_handed_to_unknown_code_keeps_its_calls() {
    let src = r#"const ext: any = (globalThis as any)[process.argv[2]];
        class E {
          #t: Map<string, any> = new Map<string, any>();
          leak(): void { ext(this.#t); }
          at(k: string): any { return this.#t.get(k); }
        }
        const e = new E(); e.leak(); console.log(e.at("a"));
    "#;
    let pf = facts(src);
    let v = verdicts(&pf, "get", true);
    assert!(
        all(&v, |v| matches!(v, Verdict::No(_))),
        "{v:?}\n{}",
        pf.dump_text()
    );
    // Control: without the leak the same call is the Map's own member.
    let pf = facts(&src.replace("ext(this.#t);", ""));
    let v = verdicts(&pf, "get", true);
    assert!(
        all(&v, |v| *v == Verdict::NativeMember),
        "{v:?}\n{}",
        pf.dump_text()
    );
}

fn modules(mods: &[(&str, &str)]) -> ProgramFacts {
    let hirs: Vec<(String, perry_hir::Module)> = mods
        .iter()
        .map(|(name, src)| {
            let path = format!("{name}.ts");
            let module = perry_parser::parse_typescript(src, &path).expect("parses");
            let mut hir = perry_hir::lower_module(&module, name, &path).expect("lowers");
            super::resolve_siblings(&mut hir);
            (path, hir)
        })
        .collect();
    let list: Vec<(String, &perry_hir::Module)> =
        hirs.iter().map(|(p, h)| (p.clone(), h)).collect();
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::compute(&list, &cfg)
}

/// A computed key takes a slot at its declaration: the fields before it keep
/// theirs, every field after it has none, in its own class and in a subclass
/// another module declares.
#[test]
fn a_field_after_a_computed_key_has_no_slot() {
    let base = r#"
export class P { a: number = 1; [Symbol.toStringTag]: string = "P"; b: number = 2;
  sum(): number { return this.a + this.b; } }
"#;
    let main = r#"
import { P } from './a';
class C extends P { c: number = 3; own(): number { return this.c; } }
class N { a: number = 1; b: number = 2; sum(): number { return this.a + this.b; } }
const p = new P(), c = new C(), n = new N();
console.log(p.sum(), c.sum(), c.own(), n.sum());
"#;
    let pf = modules(&[("a", base), ("m", main)]);
    let slot = |class: &str, key: &str| {
        let t = pf
            .templates
            .iter()
            .find(|t| t.display.ends_with(&format!(":{class}")))
            .expect(class);
        t.fields.iter().find(|f| f.key == key).expect(key).slot
    };
    let dump = pf.dump_text();
    assert_eq!(slot("P", "b"), None, "{dump}");
    assert_eq!(slot("C", "b"), None, "{dump}");
    assert_eq!(slot("C", "c"), None, "{dump}");
    assert_eq!(slot("N", "b"), Some(1), "{dump}");
    assert_eq!(slot("P", "a"), Some(0), "{dump}");
}

/// Parameter `x` of the function `f` of `src`: may it hold the unknown value?
fn x_of_f_is_open(src: &str, sabotage: Option<&str>) -> (bool, String) {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let f = hir.functions.iter().find(|f| f.name == "f").expect("f");
    let cfg = FactsConfig {
        sabotage: sabotage.map(str::to_string),
        ..FactsConfig::default()
    };
    let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
    let x = &pf.bindings[0]
        .locals
        .iter()
        .find(|(id, _)| *id == f.params[0].id)
        .expect("x")
        .1;
    (x.top, pf.dump_text())
}

/// Rule R-PRIV-CELL (ECMA-262 7.3.30 PrivateGet): a method unknown code calls
/// has an unknown receiver, and calls through a private field whatever the
/// class's code stored there, on whatever path.
#[test]
fn a_private_field_called_on_an_unknown_receiver_calls_every_stored_function() {
    let program = |class: &str, make: &str| {
        format!(
            "const g: any = globalThis; const k: any = process.argv[2];
             function f(x: any) {{ return x.x; }} console.log(f({{ x: 1 }}));
             {class}
             g[k] = {make}; g[k][process.argv[3]](g[k]);"
        )
    };
    for (class, make) in [
        (
            "class C { #p: any; constructor(p: any) { this.#p = p; } run(v: any) { return this.#p(v); } }",
            "new C(f)",
        ),
        (
            "class C { #p: any = f; run(v: any) { return this.#p(v); } }",
            "new C()",
        ),
        (
            "class C { static #p: any = f; static run(v: any) { return this.#p(v); } }",
            "C",
        ),
        (
            "class C { static #p: any; static { this.#p = f; } static run(v: any) { return this.#p(v); } }",
            "C",
        ),
        (
            "class C { #p: any; #set(p: any) { this.#p = p; } constructor(p: any) { this.#set(p); } run(v: any) { return this.#p(v); } }",
            "new C(f)",
        ),
    ] {
        let src = program(class, make);
        let (open, dump) = x_of_f_is_open(&src, None);
        assert!(open, "{class}\n{dump}");
    }
    // Negative control: the call of the unknown value alone. The field
    // initializer stores, so the store rule has no part in this program.
    let src = program(
        "class C { #p: any = f; run(v: any) { return this.#p(v); } }",
        "new C()",
    );
    assert!(!x_of_f_is_open(&src, Some("privcall")).0);
}

/// Control: a private field of an object no unknown code holds keeps its
/// proof, beside an instance of the class that unknown code does hold.
#[test]
fn a_private_field_of_a_known_receiver_keeps_its_proof() {
    let (open, dump) = x_of_f_is_open(
        "function f(x: any) { return x.x; }
         class C { #p: any; constructor(p: any) { this.#p = p; } run(v: any) { return this.#p(v); } }
         console.log(new C(f).run({ x: 1 }), f({ x: 2 }));",
        None,
    );
    assert!(!open, "{dump}");
}

/// Rule R-PRIV-CELL (7.3.32 PrivateSet): a store through an unknown receiver
/// reaches the objects unknown code holds, and no other. `read` is a closure
/// unknown code cannot call, so its receiver stays the known object.
#[test]
fn a_private_store_through_an_unknown_receiver_reaches_the_objects_unknown_code_holds() {
    let mask = |held: bool, sabotage: Option<&str>| {
        let src = format!(
            "let read: any;
             class C {{ #p: any = 1; static put(o: any, p: any) {{ o.#p = p; }}
                        static {{ read = (o: any) => o.#p; }} }}
             class Out {{ v: any; constructor(v: any) {{ this.v = v; }} }}
             const g: any = globalThis; const k: any = process.argv[2];
             const c = new C(); g[k]({}C.put);
             console.log(new Out(read(c)).v);",
            if held { "c, " } else { "" }
        );
        let cfg = FactsConfig {
            sabotage: sabotage.map(str::to_string),
            ..FactsConfig::default()
        };
        let ast = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
        let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
        let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
        (field(tmpl(&pf, "Out"), "v").kind.top, pf.dump_text())
    };
    let (top, dump) = mask(true, None);
    assert!(top, "{dump}");
    let (top, _) = mask(true, Some("privescape"));
    assert!(!top);
    let (top, dump) = mask(false, None);
    assert!(!top, "{dump}");
}
