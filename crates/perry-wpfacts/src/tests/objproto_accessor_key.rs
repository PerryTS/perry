//! E23 by key: an accessor on `Object.prototype` runs for the [[Get]]s and
//! [[Set]]s of its own key that no object before `Object.prototype` answers
//! (ECMA-262 10.1.8.1 OrdinaryGet, 10.1.9.2 OrdinarySetWithOwnDescriptor),
//! and for no other lookup. `constructor` is the one key the runtime lets a
//! program define there (DEC 250).
use super::*;

/// What the accessors write: a string in its place would leave the call
/// proven, for it calls `V`'s method or throws.
const CELL: &str = "declare function unknown(): any;
class V { n = 1; witness(): number { return this.n; } }\n";
const GETTER: &str = r#"Object.defineProperty(Object.prototype, "constructor", {
    get(this: any) { this.a = unknown(); return 1; }, configurable: true });"#;
const SETTER: &str = r#"Object.defineProperty(Object.prototype, "constructor", {
    set(this: any, v: any) { this.a = unknown(); }, configurable: true });"#;

fn proven(src: &str) -> bool {
    proven_with(src, None)
}

fn proven_with(src: &str, sabotage: Option<&str>) -> bool {
    let pf = facts_with(
        src,
        FactsConfig {
            sabotage: sabotage.map(str::to_string),
            ..FactsConfig::default()
        },
    );
    let v: Vec<_> = pf.sites.iter().filter(|s| s.key == "witness").collect();
    assert_eq!(v.len(), 1, "{v:?}");
    !matches!(v[0].verdict, crate::Verdict::No(_))
}

/// A program that never looks `constructor` up past an object that owns it
/// keeps its facts, wherever the accessor is installed.
#[test]
fn an_unread_key_costs_nothing() {
    let use_ = "const o: any = { a: new V() }; console.log(o.a.witness());";
    for define in ["", GETTER, SETTER] {
        assert!(proven(&format!("{CELL}{define}{use_}")), "{define}");
        assert!(proven(&format!("{CELL}{use_}{define}")), "{define} after");
    }
}

/// A read or a store of the key that may reach `Object.prototype` runs the
/// accessor with the receiver as `this`, before or after the install in
/// source order (a loop, a function called twice).
#[test]
fn a_lookup_of_the_key_runs_the_accessor() {
    let o = "const o: any = { a: new V() };";
    let end = "console.log(o.a.witness());";
    for (define, lookup) in [
        (GETTER, "console.log(o.constructor);"),
        (
            GETTER,
            "function r(q: any, k: string) { return q[k]; } console.log(r(o, process.argv[2]));",
        ),
        (GETTER, "o.constructor();"),
        (SETTER, "o.constructor = 5;"),
        (
            SETTER,
            "function w(q: any, k: string) { q[k] = 5; } w(o, process.argv[2]);",
        ),
    ] {
        for body in [
            format!("{CELL}{define}{o}{lookup}{end}"),
            format!("{CELL}{o}{lookup}{define}{end}"),
        ] {
            assert!(!proven(&body), "{define}{lookup}");
        }
    }
}

/// A function the analysis does not know proves no more than a known one
/// that writes its receiver: where the known one takes a fact, so does it.
#[test]
fn an_unknown_function_proves_no_more_than_a_known_one() {
    let ext = "import { ext } from \"foreign\";\n";
    let get = r#"Object.defineProperty(Object.prototype, "constructor", {
        get: ext, configurable: true });"#;
    let set = r#"Object.defineProperty(Object.prototype, "constructor", {
        set: ext, configurable: true });"#;
    let o = "const o: any = { a: new V() };";
    let end = "console.log(o.a.witness());";
    for (known, unknown, lookup) in [
        (GETTER, get, "console.log(o.constructor);"),
        (GETTER, get, "o.constructor();"),
        (GETTER, get, "const { constructor: q } = o; console.log(q);"),
        (GETTER, get, "console.log(Reflect.get(o, \"constructor\"));"),
        (
            GETTER,
            get,
            "function r(q: any, k: string) { return q[k]; } console.log(r(o, process.argv[2]));",
        ),
        (SETTER, set, "o.constructor = 5;"),
        (SETTER, set, "Reflect.set(o, \"constructor\", 5);"),
        (
            SETTER,
            set,
            "function w(q: any, k: string) { q[k] = 5; } w(o, process.argv[2]);",
        ),
    ] {
        for (kb, ub) in [
            (
                format!("{CELL}{known}{o}{lookup}{end}"),
                format!("{ext}{CELL}{unknown}{o}{lookup}{end}"),
            ),
            (
                format!("{CELL}{o}{lookup}{known}{end}"),
                format!("{ext}{CELL}{o}{lookup}{unknown}{end}"),
            ),
        ] {
            assert!(proven(&kb) || !proven(&ub), "{lookup}\n{ub}");
        }
    }
}

/// The lookups that reached `Object.prototype` before the install, under a
/// key another accessor already answers (their walk was made then), are
/// replayed. Control `accreplay`: without the replay the effect is lost.
#[test]
fn an_install_replays_the_walks_made_before_it() {
    // The define waits for a value the solve moves through a long chain.
    let mut late = String::from("const h0: any = { v: Object.prototype };\n");
    for i in 0..30 {
        late += &format!("const h{}: any = {{ v: h{i}.v }};\n", i + 1);
    }
    let src = format!(
        r#"{CELL}const l: any = {{ get constructor() {{ return 1; }} }};
        const o: any = {{ a: new V() }};
        console.log(l.constructor, o.constructor);
        {late}
        h30.v.__defineGetter__("constructor", function (this: any) {{ this.a = unknown(); return 1; }});
        console.log(o.constructor, o.a.witness());"#
    );
    assert!(!proven(&src));
    // The suite run in one fixed order (`PERRY_FACTS_TEST_ORDER`) may
    // install the accessor before the lookups: then nothing is replayed.
    if crate::model::WlOrder::test_override().is_none() {
        assert!(proven_with(&src, Some("accreplay")), "control");
    }
}

/// An own key answers before `Object.prototype`: the accessor does not run
/// and the table's other keys stay facts.
#[test]
fn a_table_that_owns_the_key_is_not_reached() {
    let src = format!(
        r#"{CELL}{GETTER}
        const o: any = {{ constructor: 3, a: new V() }};
        console.log(o.constructor, o.a.witness());"#
    );
    assert!(proven(&src));
}

/// A read made before the install finds the realm's `constructor`: the
/// accessor is no single target of the site.
#[test]
fn a_read_of_the_key_has_no_accessor_verdict() {
    let pf = facts(&format!(
        r#"function r(q: any) {{ return q.constructor; }}
        const o: any = {{ b: 1 }};
        console.log(r(o));
        {GETTER}
        console.log(r(o));"#
    ));
    for s in pf.sites.iter().filter(|s| s.key == "constructor") {
        assert!(
            matches!(s.verdict, crate::Verdict::No(_)),
            "{:?}",
            s.verdict
        );
    }
}

/// `this.constructor = v` is a [[Set]] the inherited setter takes: the key
/// has no slot, whatever is born after it.
#[test]
fn a_constructor_store_of_the_key_has_no_slot() {
    let pf = facts(&format!(
        r#"{SETTER}
        class C {{ constructor() {{ (this as any).x = 1; (this as any).constructor = 2; (this as any).y = 3; }} }}
        const c: any = new C();
        class D {{ x = 1; }}
        const d = new D();
        console.log(c.x, c.y, d.x);"#
    ));
    let c = tmpl(&pf, "C");
    assert!(!c.fixed_layout);
    assert!(
        c.fields
            .iter()
            .filter(|f| f.key == "constructor" || f.key == "y")
            .all(|f| f.slot.is_none()),
        "{:?}",
        c.fields
    );
    assert!(tmpl(&pf, "D").fixed_layout);
}
