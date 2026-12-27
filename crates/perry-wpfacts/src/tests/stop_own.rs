//! R-STOP-OWN: an own property ends OrdinaryGet (ECMA-262 10.1.8.1 steps
//! 1-3), and a definition (10.1.6.3 ValidateAndApplyPropertyDescriptor)
//! creates or changes a property and removes none. So a class prototype
//! made HARD by definitions alone still ends the lookup of every member it
//! was born with. OrdinaryDelete (10.1.10), an escape and every other HARD
//! mark let the lookup go on, whichever mark came first.
//! `PERRY_FACTS_SABOTAGE=stopown`: a delete keeps the stop (wrong).
use super::*;

/// A String the solver does not know (a number's text would name no member).
const UNKNOWN: &str = "String(process.env.KEY)";

/// `B.prototype.m` gives an `Own`, `A.prototype.m` above it an `Up`; `ops`
/// run on `P` = `B.prototype`, and a definition there may give a `Def`.
fn program(ops: &str) -> String {
    format!(
        r#"class Own {{ w = 1; }}
class Up {{ w = 2; }}
class Def {{ w = 3; }}
class Far {{ w = 4; }}
class A {{ m() {{ return new Up(); }} }}
class B extends A {{ m() {{ return new Own(); }} }}
class C {{ m() {{ return new Far(); }} far() {{ return new Far(); }} }}
const P: any = B.prototype;
{ops}
const r: any = (new B() as any).m();
console.log(r.w);
"#
    )
}

fn receivers(pf: &ProgramFacts, key: &str) -> Vec<String> {
    let mut v: Vec<String> = pf
        .sites
        .iter()
        .filter(|s| s.key == key && !s.is_call)
        .flat_map(|s| {
            let mut r = objects_of(&s.receivers);
            if s.top {
                r.push("TOP".into());
            }
            r
        })
        .map(|r| r.rsplit(':').next().unwrap_or(&r).to_string())
        .collect();
    v.sort();
    v.dedup();
    v
}

/// What `r.w` reads after `ops`.
fn gives(ops: &str) -> Vec<String> {
    let v = receivers(&facts(&program(ops)), "w");
    eprintln!("STOPOWN {v:?} <- {ops}");
    v
}

fn has(v: &[String], name: &str) -> bool {
    v.iter().any(|r| r == name)
}

fn goes_up(ops: &str) {
    let v = gives(ops);
    assert!(has(&v, "Up") || has(&v, "TOP"), "{v:?} <- {ops}");
}

const DATA: &str = "{ value() { return new Def(); }, configurable: true }";
const ACC: &str = "{ get() { return () => new Def(); }, configurable: true }";

#[test]
fn a_definition_under_a_named_key_ends_the_lookup() {
    assert_eq!(gives(""), ["Own"]);
    for desc in [DATA, ACC] {
        let v = gives(&format!("Object.defineProperty(P, 'm', {desc});"));
        assert!(has(&v, "Def"), "{v:?}");
        assert!(!has(&v, "Up") && !has(&v, "TOP"), "{v:?}");
    }
    // A definition of another key leaves `m` as it was.
    let v = gives(&format!("Object.defineProperty(P, 'z', {DATA});"));
    assert_eq!(v, ["Own"]);
}

#[test]
fn a_definition_under_an_unknown_key_ends_the_lookup() {
    let v = gives(&format!("Object.defineProperty(P, {UNKNOWN}, {DATA});"));
    assert!(has(&v, "Own") && has(&v, "Def"), "{v:?}");
    assert!(!has(&v, "Up") && !has(&v, "TOP"), "{v:?}");
    let v = gives(&format!("Object.defineProperty(P, {UNKNOWN}, {ACC});"));
    assert!(has(&v, "Own") && has(&v, "Def"), "{v:?}");
    assert!(!has(&v, "Up"), "{v:?}");
}

#[test]
fn a_delete_lets_the_lookup_go_on() {
    for del in [
        "delete P.m;".to_string(),
        format!("delete P[{UNKNOWN}];"),
        "Reflect.deleteProperty(P, 'm');".to_string(),
        format!("Reflect.deleteProperty(P, {UNKNOWN});"),
    ] {
        goes_up(&del);
        for key in ["'m'", "'z'", UNKNOWN] {
            for desc in [DATA, ACC] {
                let def = format!("Object.defineProperty(P, {key}, {desc});");
                goes_up(&format!("{def} {del}"));
                goes_up(&format!("{del} {def}"));
            }
        }
    }
}

#[test]
fn a_new_chain_or_a_freeze_after_a_definition_loses_no_value() {
    let def = format!("Object.defineProperty(P, 'm', {DATA});");
    for op in [
        "Object.setPrototypeOf(P, C.prototype);",
        "Object.freeze(P);",
        "Object.seal(P);",
        "Object.preventExtensions(P);",
    ] {
        let v = gives(&format!("{def} {op}"));
        assert!(
            (has(&v, "Own") && has(&v, "Def")) || has(&v, "TOP"),
            "{v:?}"
        );
        let v = gives(&format!("{op} {def}"));
        assert!(
            (has(&v, "Own") && has(&v, "Def")) || has(&v, "TOP"),
            "{v:?}"
        );
    }
    // A key the prototype was not born with is read on the new chain.
    let pf = facts(&program(&format!(
        "{def} Object.setPrototypeOf(P, C.prototype); console.log((new B() as any).far().w);"
    )));
    let v = receivers(&pf, "w");
    assert!(has(&v, "Far") || has(&v, "TOP"), "{v:?}");
}

#[test]
fn an_escape_before_or_after_a_definition_lets_the_lookup_go_on() {
    let def = format!("Object.defineProperty(P, 'm', {DATA});");
    let esc = "(globalThis as any)[String(process.env.KEY)](P);";
    goes_up(esc);
    goes_up(&format!("{def} {esc}"));
    goes_up(&format!("{esc} {def}"));
}

#[test]
fn a_symbol_member_is_a_member() {
    let src = |ops: &str| {
        format!(
            r#"class Own {{ w = 1; }}
class Up {{ w = 2; }}
class A {{ [Symbol.toPrimitive](): any {{ return new Up(); }} }}
class B extends A {{ [Symbol.toPrimitive](): any {{ return new Own(); }} }}
const P: any = B.prototype;
{ops}
console.log((new B() as any)[Symbol.toPrimitive]().w);
"#
        )
    };
    let read = |ops: &str| receivers(&facts(&src(ops)), "w");
    let v = read(
        "Object.defineProperty(P, String(process.env.KEY), { value: 1, configurable: true });",
    );
    assert!(has(&v, "Own") && !has(&v, "Up"), "{v:?}");
    let v = read(
        "Object.defineProperty(P, Symbol.toPrimitive, { value: P[Symbol.toPrimitive], configurable: true }); delete P[Symbol.toPrimitive];",
    );
    assert!(has(&v, "Up") || has(&v, "TOP"), "{v:?}");
}

/// The member `constructor` of a class prototype ends `x.constructor`;
/// `Object`'s is not read above it.
#[test]
fn the_constructor_of_a_class_ends_the_lookup() {
    for decl in ["class G {}", "function G(this: any) {}"] {
        let src = |ops: &str| {
            format!(
                r#"class Own {{ w = 1; }}
class Up {{ w = 2; }}
{decl}
(G as any).tag = new Own();
const P: any = G.prototype;
{ops}
const c: any = (new (G as any)() as any).constructor;
console.log(c.tag.w, c === Object ? new Up().w : 0);
"#
            )
        };
        let tag = |ops: &str| {
            let v = receivers(&facts(&src(ops)), "tag");
            eprintln!("STOPOWN tag {v:?} <- {decl} {ops}");
            v
        };
        let v = tag("Object.defineProperty(P, String(process.env.KEY), { value: 1 });");
        assert!(has(&v, "G"), "{decl}: {v:?}");
        // The function's own `constructor` is a field, which ends no lookup.
        assert!(
            !has(&v, "Object") || decl.starts_with("function"),
            "{decl}: {v:?}"
        );
        let v = tag("Object.defineProperty(P, 'z', { value: 1 }); delete P.constructor;");
        assert!(has(&v, "Object") || has(&v, "TOP"), "{decl}: {v:?}");
    }
}

/// The circle the rule cuts: a definition on `this.constructor.prototype`
/// must not make `Object.prototype` its own target.
#[test]
fn a_definition_on_the_own_constructor_prototype_stays_there() {
    let src = r#"class Own { w = 1; }
class A { get a() { return new Own(); } }
class B extends A {
  fill(from: any) {
    const ds: any = Object.getOwnPropertyDescriptors(from.constructor.prototype);
    for (const k in ds) Object.defineProperty((this as any).constructor.prototype, k, ds[k]);
  }
}
const b: any = new B();
b.fill(new A());
const plain: any = { q: new Own() };
console.log(plain.q.w, b.a.w);
"#;
    let pf = facts(src);
    let v = receivers(&pf, "w");
    assert_eq!(v, ["Own"], "{}", pf.dump_text());
}

#[test]
fn the_control_keeps_the_stop_over_a_delete() {
    let pf = facts_with(
        &program("delete P.m;"),
        FactsConfig {
            sabotage: Some("stopown".into()),
            ..Default::default()
        },
    );
    assert!(!has(&receivers(&pf, "w"), "Up"), "{}", pf.dump_text());
}

/// A lookup that ended at `B.prototype` before the solver met the
/// definition: `late` hands the definition its target through calls.
fn after_the_read(key: &str, desc: &str, uses: &str) -> String {
    format!(
        r#"class Def {{ w = 3; }}
class Put {{ q = 4; }}
class A {{ m(): any {{ return 0; }} get g(): any {{ return 0; }} set s(v: any) {{}} }}
class B extends A {{ m(): any {{ return 1; }} get g(): any {{ return 1; }} set s(v: any) {{}} }}
class C extends B {{
  sm(): any {{ return super.m; }} sg(): any {{ return super.g; }} sc(): any {{ return (super.m as any)(); }}
}}
const b: any = new B();
const c: any = new C();
{uses}
function l1(p: any, f: any): any {{ return f(p); }}
function l2(p: any, f: any): any {{ return l1(p, f); }}
function l3(p: any, f: any): any {{ return l2(p, f); }}
const holder = l3({{ at: l3(B, (x: any) => x) }}, (h: any) => h.at.prototype);
l3(holder, (P: any) => Object.defineProperty(P, {key}, {desc}));
{uses}
"#
    )
}

const GET: &str = "{ get() { return new Def(); }, configurable: true }";
const GET_FN: &str = "{ get() { return () => new Def(); }, configurable: true }";
const SET: &str = "{ set(v: any) { console.log(v.q); }, configurable: true }";

/// (descriptor, named keys, use, the read that shows the accessor ran).
const USES: &[(&str, &str, &str, &str, &str)] = &[
    (
        GET,
        "'constructor'",
        "console.log(b.constructor.w);",
        "w",
        "Def",
    ),
    (GET, "'m'", "console.log(b.m.w);", "w", "Def"),
    (GET, "'g'", "console.log(b.g.w);", "w", "Def"),
    (GET_FN, "'m'", "console.log(b.m().w);", "w", "Def"),
    (GET, "'m'", "console.log(c.sm().w);", "w", "Def"),
    (GET, "'g'", "console.log(c.sg().w);", "w", "Def"),
    (GET_FN, "'m'", "console.log(c.sc().w);", "w", "Def"),
    (SET, "'m'", "b.m = new Put();", "q", "Put"),
    (SET, "'s'", "b.s = new Put();", "q", "Put"),
    (
        SET,
        "'constructor'",
        "b.constructor = new Put();",
        "q",
        "Put",
    ),
    (
        GET,
        "'m'",
        "console.log(b.__lookupGetter__('m').call(b).w);",
        "w",
        "Def",
    ),
];

#[test]
fn a_stopped_lookup_meets_an_accessor_defined_later() {
    for &(desc, name, uses, site, want) in USES {
        for key in [name, UNKNOWN] {
            let pf = facts(&after_the_read(key, desc, uses));
            let v = receivers(&pf, site);
            assert!(has(&v, want) || has(&v, "TOP"), "{key} {uses}: {v:?}");
        }
    }
}

#[test]
fn the_control_misses_an_accessor_defined_later() {
    let lost = USES.iter().filter(|&&(desc, _, uses, site, want)| {
        let pf = facts_with(
            &after_the_read(UNKNOWN, desc, uses),
            FactsConfig {
                sabotage: Some("stopvisit".into()),
                ..Default::default()
            },
        );
        let v = receivers(&pf, site);
        !has(&v, want) && !has(&v, "TOP")
    });
    assert!(lost.count() > 0);
}
