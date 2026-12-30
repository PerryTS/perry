//! ITERPROTO-ABSENT: on a receiver whose chain may pass a builtin iterator
//! prototype (redact's clone `Object.create(Object.getPrototypeOf(v))` of a
//! string, array, Map, Set or matchAll iterator), a key no link of the
//! realm-declared chain owns (`%StringIteratorPrototype%` ->
//! `%IteratorPrototype%`, ECMA-262 27.1.4, 22.1.5.1) and no store wrote there
//! continues on `Object.prototype` (10.1.8.1 OrdinaryGet). A key neither holds
//! is no callee: the call throws a TypeError (7.3.14) and `x` reaches no code
//! (pino `this.emit(...)`). A write of the key onto a link is the written
//! member. `PERRY_FACTS_ITERPROTO=0`: off.
use super::*;

/// The iterators whose prototype a clone takes.
const KINDS: &[&str] = &[
    r#""ab"[Symbol.iterator]()"#,
    "[1][Symbol.iterator]()",
    "new Map().keys()",
    "new Set().values()",
    r#""ab".matchAll(/a/g)"#,
];

/// One clone of iterator `it`, its key called as a method (pino
/// `this.emit(...)`: the call looks the key up on the receiver's chain).
fn clone_src(it: &str) -> String {
    format!(
        r#"class H {{ v: number; constructor(v: number) {{ this.v = v; }} }}
function clone(v: any) {{ return Object.create(Object.getPrototypeOf(v)); }}
const c = clone({it});
try {{ console.log(c.emit(new H(1))); }} catch (e) {{ console.log("threw"); }}
"#
    )
}

/// Clones of a program object and of iterator `it` in one array: the key
/// is read off the chain as a value, then called.
fn clone_read_src(it: &str) -> String {
    format!(
        r#"class H {{ v: number; constructor(v: number) {{ this.v = v; }} }}
class L {{ emit(x: any) {{ return x.v; }} }}
function clone(v: any) {{ return Object.create(Object.getPrototypeOf(v)); }}
const vals: any[] = [new L(), {it}];
for (const v of vals) {{
  const c = clone(v);
  try {{ console.log(c.emit(new H(1))); }} catch (e) {{ console.log("threw"); }}
}}
"#
    )
}

fn iter_facts(src: &str) -> ProgramFacts {
    let cfg = FactsConfig {
        explain: std::env::var_os("ITERPROTO_EXPLAIN").is_some(),
        ..Default::default()
    };
    facts_with(src, cfg)
}

#[test]
fn a_key_no_iterator_prototype_owns_is_no_callee() {
    let bad: Vec<String> = KINDS
        .iter()
        .flat_map(|it| {
            [
                ("call", it, clone_src(it)),
                ("read", it, clone_read_src(it)),
            ]
        })
        .filter_map(|(how, it, src)| {
            let pf = iter_facts(&src);
            tmpl(&pf, "H")
                .escape
                .as_ref()
                .map(|e| format!("{it} ({how}): {e:?}"))
        })
        .collect();
    assert!(bad.is_empty(), "{bad:#?}");
}

/// The written member runs: it hands its argument to unknown code. The
/// write goes onto `HOLDER`: `%IteratorPrototype%`, or the clone's own
/// link `%StringIteratorPrototype%`.
const WRITTEN: &str = r#"import "unseen-host";
declare const ext: any;
class H { v: number; constructor(v: number) { this.v = v; } }
const ip: any = HOLDER;
ip.emit = function (x: any) { ext(x); return 1; };
function clone(v: any) { return Object.create(Object.getPrototypeOf(v)); }
const c = clone(""[Symbol.iterator]());
console.log(c.emit(new H(1)));
"#;

#[test]
fn a_key_written_onto_iterator_prototype_is_the_written_member() {
    for holder in [
        r#"Object.getPrototypeOf(Object.getPrototypeOf(""[Symbol.iterator]()))"#,
        r#"Object.getPrototypeOf(""[Symbol.iterator]())"#,
    ] {
        let pf = iter_facts(&WRITTEN.replace("HOLDER", holder));
        assert!(
            tmpl(&pf, "H").escape.is_some(),
            "{holder}: {}",
            pf.dump_text()
        );
    }
}
