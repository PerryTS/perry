//! R-RET-OWN (`gen/ret_own.rs`): a call gets back the argument IT passes at
//! each position the function returns, and the function's other results
//! (ECMA-262 10.2.1.3, 10.2.11, 14.10.1).
//! `PERRY_FACTS_SABOTAGE=retown`: the other results are left out (wrong).
use super::*;

/// The classes the reads of `key` find, and TOP.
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

fn has(v: &[String], name: &str) -> bool {
    v.iter().any(|r| r == name)
}

const HEAD: &str = "class A { k: any = process.env.K; a = 1; }
class B { k: any = process.env.K; b = 2; }
class C { k = 'c'; c = 3; }
const kind = (x: any): any => x === undefined ? 'u' : x.k;
";

fn at(src: &str, key: &str) -> Vec<String> {
    let pf = facts(&format!("{HEAD}{src}"));
    receivers(&pf, key)
}

/// `f( new A() ).ra`, `f( new B() ).rb`: what each call's result holds.
fn two(def: &str) -> (Vec<String>, Vec<String>) {
    let src = format!(
        "{HEAD}{def}
console.log( ( f( new A() ) as any ).ra, ( f( new B() ) as any ).rb );"
    );
    let pf = facts(&src);
    (receivers(&pf, "ra"), receivers(&pf, "rb"))
}

/// `src` with one run per function: every call shares it.
fn one_run(src: &str) -> ProgramFacts {
    facts_with(
        src,
        FactsConfig {
            sabotage: Some("onerun".into()),
            ..Default::default()
        },
    )
}

/// As `two`, with one run per function.
fn two_shared(def: &str) -> (Vec<String>, Vec<String>) {
    let src = format!(
        "{HEAD}{def}
console.log( ( f( new A() ) as any ).ra, ( f( new B() ) as any ).rb );"
    );
    let pf = one_run(&src);
    (receivers(&pf, "ra"), receivers(&pf, "rb"))
}

fn own(def: &str, rest: &[&str]) {
    own_of(two(def), def, rest);
    own_of(two_shared(def), def, rest);
}

fn own_of((a, b): (Vec<String>, Vec<String>), def: &str, rest: &[&str]) {
    let with = |x: &str| {
        let mut v: Vec<String> = rest.iter().map(|s| s.to_string()).collect();
        v.push(x.into());
        v.sort();
        v
    };
    assert_eq!((a, b), (with("A"), with("B")), "{def}");
}

fn shared(def: &str) {
    let (a, b) = two(def);
    for v in [a, b] {
        assert!(has(&v, "A") && has(&v, "B"), "{def}: {v:?}");
    }
}

fn holds(def: &str) {
    let (a, b) = two(def);
    assert!(has(&a, "A") && has(&b, "B"), "{def}: {a:?} {b:?}");
}

#[test]
fn some_returns_yield_the_parameter() {
    own(
        "function f( x: any ): any { if ( kind( x ) === 'n' ) return x; return new C(); }",
        &["C"],
    );
    own(
        "function f( x: any, t: any = null ): any { const k = kind( x ); if ( k === 'n' ) { return x; } else if ( k === 'z' ) { return new C(); } return x; }",
        &["C"],
    );
}

#[test]
fn every_return_yields_the_parameter() {
    own("function f( x: any ): any { kind( x ); return x; }", &[]);
    own("const f = ( x: any ): any => x;", &[]);
}

#[test]
fn arms_of_a_conditional_a_logical_and_a_comma() {
    own(
        "const f = ( x: any ): any => kind( x ) === 'n' ? x : new C();",
        &["C"],
    );
    own(
        "const f = ( x: any ): any => kind( x ) === 'n' ? new C() : ( kind( x ), x );",
        &["C"],
    );
    own(
        "const c: any = process.argv.length > 9 ? new C() : null; const f = ( x: any ): any => c || x;",
        &["C"],
    );
    own(
        "const c: any = process.argv.length > 9 ? new C() : null; const f = ( x: any ): any => c ?? x;",
        &["C"],
    );
}

#[test]
fn a_returned_call_passes_the_parameter_on() {
    own(
        "const g = ( x: any, t: any ): any => { if ( kind( x ) === t ) return x; return new C(); }; const f = ( x: any ): any => g( x, 'n' );",
        &["C"],
    );
    // The callee yields another position than the parameter's.
    own(
        "const g = ( t: any, x: any ): any => x; const f = ( x: any ): any => g( new C(), x );",
        &[],
    );
    // The callee does not yield it.
    let (a, b) = two(
        "const g = ( t: any, x: any ): any => t; const f = ( x: any ): any => g( new C(), x );",
    );
    assert_eq!((a, b), (vec!["C".to_string()], vec!["C".to_string()]));
}

#[test]
fn a_recursion_group_is_a_least_fixed_point() {
    own("var g = function ( o: any, t: any = null ) { const k = kind( o ); if ( k === 'n' ) { return o; } else if ( k === 'z' ) { return f( new C(), t ); } else if ( k === 'y' ) { return o.isFn ? o : new C(); } return o; };
var f = ( v: any, t: any = null ): any => ( g( v, t ) );", &["C"]);
}

#[test]
fn a_callee_set_adds_each_callee() {
    holds(
        "const g1 = ( x: any ): any => x; const g2 = ( x: any ): any => new C(); const f = process.argv.length > 9 ? g1 : g2;",
    );
    let (a, _) = two(
        "const g1 = ( x: any ): any => x; const g2 = ( x: any ): any => new C(); const f = process.argv.length > 9 ? g1 : g2;",
    );
    assert_eq!(a, ["A", "C"]);
}

#[test]
fn a_reassigned_or_aliased_parameter_is_shared() {
    shared(
        "let s: any = null; function f( x: any ): any { if ( s === null ) s = x; x = s; return x; }",
    );
    shared(
        "let s: any = null; function f( x: any ): any { if ( s === null ) s = x; ( () => { x = s; } )(); return x; }",
    );
    shared(
        "let s: any = null; function f( x: any, y: any = ( s === null ? ( s = x ) : ( x = s ) ) ): any { return x; }",
    );
    holds("function f( x: any ): any { arguments[ 0 ] = new C(); return x; }");
    holds("function f( x: any = new C() ): any { return x; }");
    holds("function f( ...x: any[] ): any { return x[ 0 ]; }");
    holds(
        "function f( { k }: any ): any { return k === 'n' ? new A() : new B(); } "
            .replace(
                "new A() : new B()",
                "( process.argv.length > 9 ? new A() : new B() ) : new C()",
            )
            .as_str(),
    );
}

#[test]
fn a_generator_or_async_result_is_no_argument() {
    let v = at(
        "async function f( x: any ): Promise<any> { return x; } f( new A() ).then( ( r: any ) => console.log( r.ra ) );",
        "ra",
    );
    assert!(has(&v, "A") || has(&v, "TOP"), "{v:?}");
    let v = at(
        "function* f( x: any ): any { return x; } console.log( f( new A() ).next().value.ra );",
        "ra",
    );
    assert!(has(&v, "A") || has(&v, "TOP"), "{v:?}");
}

#[test]
fn calls_whose_list_does_not_fix_the_position() {
    let g = "function f( x: any ): any { if ( kind( x ) === 'n' ) return x; return new C(); }";
    for call in [
        "f( ...[ new A() ] )",
        "f.apply( null, [ new A() ] )",
        "f.call( null, new A() )",
        "( f as any ).bind( null, new A() )()",
        "[ new A() ].map( f )[ 0 ]",
        "Reflect.apply( f, null, [ new A() ] )",
        "new ( f as any )( new A() )",
    ] {
        let v = at(
            &format!("{g} const r: any = {call}; console.log( r.ra );"),
            "ra",
        );
        assert!(has(&v, "A") && has(&v, "C"), "{call}: {v:?}");
    }
    let v = at(
        "function f( y: any, x: any ): any { return kind( y ) === 'n' ? x : new C(); } const l: any[] = [ new A(), new B() ]; const r: any = f( ...( l as [ any, any ] ) ); console.log( r.ra );",
        "ra",
    );
    assert!(has(&v, "B"), "{v:?}");
}

#[test]
fn a_missing_argument_is_undefined() {
    let v = at(
        "function f( y: any, x?: any ): any { if ( kind( y ) === 'n' ) return x; return new C(); } const r: any = f( new A() ); console.log( r === undefined ? new B().rb : r.ra );",
        "rb",
    );
    assert!(has(&v, "B"), "{v:?}");
}

#[test]
fn a_result_stored_and_read_later() {
    let v = at(
        "const f = ( x: any ): any => kind( x ) === 'n' ? x : new C(); const g = ( x: any ): any => f( x ); class H { v: any; constructor( x: any ) { this.v = g( x ); } } const h = new H( new A() ), i = new H( new B() ); console.log( h.v.ra, i.v.ra );",
        "ra",
    );
    assert!(has(&v, "A") && has(&v, "B"), "{v:?}");
}

#[test]
fn the_control_leaves_the_rest_out() {
    let src = format!(
        "{HEAD}function f( x: any ): any {{ if ( kind( x ) === 'n' ) return x; return new C(); }} console.log( f( new A() ).ra );"
    );
    let pf = facts_with(
        &src,
        FactsConfig {
            sabotage: Some("retown".into()),
            ..Default::default()
        },
    );
    assert!(!has(&receivers(&pf, "ra"), "C"), "{}", pf.dump_text());
    assert!(has(&receivers(&facts(&src), "ra"), "C"));
}

/// The reads `f( new N() ).ra` and `f( new M() ).rb` of a function that
/// returns its parameter narrowed.
fn narrowed(def: &str, shared: bool) -> (Vec<String>, Vec<String>) {
    let src = narrowed_src(def);
    let pf = match shared {
        true => one_run(&src),
        false => facts(&src),
    };
    (receivers(&pf, "ra"), receivers(&pf, "rb"))
}

fn narrowed_src(def: &str) -> String {
    format!(
        "{HEAD}class N {{ isNode = true; n = 1; }} class M {{ isNode = true; m = 1; }}
{def}
console.log( f( new A() ), f( 3 ), f( null ) );
console.log( ( f( new N() ) as any ).ra, ( f( new M() ) as any ).rb );"
    )
}

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn a_narrowed_read_is_the_calls_own_argument_narrowed() {
    for def in [
        "function f( v: any ): any { if ( v && v.isNode === true ) return v; return new C(); }",
        "function f( v: any ): any { if ( v !== null ) return v; return new C(); }",
        "function f( v: any ): any { if ( typeof v === 'object' ) return v; return new C(); }",
        "function f( v: any ): any { if ( v !== null && v !== undefined ) { if ( typeof v === 'object' ) return v; } return new C(); }",
    ] {
        for shared in [false, true] {
            let (a, b) = narrowed(def, shared);
            assert_eq!(
                (a, b),
                (names(&["C", "N"]), names(&["C", "M"])),
                "shared={shared} {def}"
            );
        }
    }
}

#[test]
fn a_test_decided_by_the_argument_leaves_the_other_arm_out() {
    // A run of its own: an object is truthy, `new C()` is not reached.
    for def in [
        "function f( v: any ): any { return v ? v : new C(); }",
        "function f( v: any ): any { return v !== null ? ( kind( v ), v ) : new C(); }",
    ] {
        let alone = (names(&["N"]), names(&["M"]));
        assert_eq!(narrowed(def, false), alone, "{def}");
        let both = (names(&["C", "N"]), names(&["C", "M"]));
        assert_eq!(narrowed(def, true), both, "{def}");
    }
}

#[test]
fn a_narrowed_read_leaves_out_what_the_test_does() {
    // `f( new A() )`: `A` has no `isNode`, the call holds `C` alone.
    let v = at(
        "class N { isNode = true; n = 1; } function f( v: any ): any { if ( v.isNode === true ) return v; return new C(); }
console.log( f( new N() ), ( f( new A() ) as any ).ra );",
        "ra",
    );
    assert_eq!(v, ["C"]);
}

#[test]
fn a_narrowed_read_passed_on() {
    for def in [
        "function g( v: any ): any { if ( v && v.isNode === true ) return v; return new C(); } function f( v: any ): any { return g( v ); }",
        "function g( v: any ): any { return v; } function f( v: any ): any { if ( v && v.isNode === true ) return g( v ); return new C(); }",
        "function g( v: any ): any { if ( v !== null ) return v; return new C(); } function f( v: any ): any { if ( v && v.isNode === true ) return g( v ); return new C(); }",
        "function g( v: any ): any { if ( v && v.isNode === true ) return v; return new C(); } const id = ( x: any ): any => x; function f( v: any ): any { return id( g( v ) ); }",
        "function g( v: any ): any { if ( v !== null ) return v; return new C(); } const h = ( x: any ): any => x && x.isNode === true ? x : new C(); function f( v: any ): any { return h( g( v ) ); }",
    ] {
        for shared in [false, true] {
            let (a, b) = narrowed(def, shared);
            assert_eq!(
                (a, b),
                (names(&["C", "N"]), names(&["C", "M"])),
                "shared={shared} {def}"
            );
        }
    }
}

#[test]
fn an_unknown_argument_of_a_narrowed_return() {
    let v = at("class N { isNode = true; n = 1; } function f( v: any ): any { if ( v.isNode === true ) return v; return new C(); }
console.log( f( new N() ), ( f( JSON.parse( process.argv[ 2 ] ) ) as any ).ra );", "ra");
    assert!(has(&v, "C") && v.len() > 1, "{v:?}");
}

#[test]
fn a_returned_call_of_a_call_passes_the_parameter_on() {
    for def in [
        "const inner = ( x: any ): any => kind( x ) === 'n' ? x : new C(); const id = ( x: any ): any => x; function f( p: any ): any { return id( inner( p ) ); }",
        "const inner = ( x: any ): any => kind( x ) === 'n' ? x : new C(); const id = ( x: any ): any => x; function f( p: any ): any { return id( id( id( inner( p ) ) ) ); }",
        "const inner = ( x: any ): any => x; const id = ( x: any ): any => x; function f( p: any ): any { return id( kind( p ) === 'n' ? inner( p ) : new C() ); }",
        "const inner = ( x: any ): any => x; const id = ( y: any, x: any ): any => x; function f( p: any ): any { return kind( p ) === 'n' ? id( p, inner( p ) ) : new C(); }",
        "const inner = ( x: any ): any => x; const id = ( x: any ): any => kind( x ) === 'n' ? x : new C(); function f( p: any ): any { return id( ( kind( p ), inner( p ) ) ); }",
    ] {
        own(def, &["C"]);
    }
    // The outer callee yields no position: the parameter does not come back.
    let (a, b) = two(
        "const inner = ( x: any ): any => x; const g = ( x: any ): any => new C(); function f( p: any ): any { return g( inner( p ) ); }",
    );
    assert_eq!((a, b), (names(&["C"]), names(&["C"])));
}

#[test]
fn a_recursion_through_a_call_of_a_call() {
    own("var make = function ( v: any, t: any ) { if ( kind( v ) === 'z' ) return v; return new C(); };
var wrap = function ( o: any, t: any = null ) { const k = kind( o ); if ( k === 'n' ) { return o; } else if ( k === 'z' ) { return node( make( o, t ) ); } return o; };
var node = ( v: any, t: any = null ): any => wrap( v, t );
const f = ( x: any ): any => node( x );", &["C"]);
}

#[test]
fn the_control_leaves_the_narrowed_argument_out() {
    let src = narrowed_src(
        "function f( v: any ): any { if ( v && v.isNode === true ) return v; return new C(); }",
    );
    let pf = facts_with(
        &src,
        FactsConfig {
            sabotage: Some("retmeet".into()),
            ..Default::default()
        },
    );
    assert!(!has(&receivers(&pf, "ra"), "N"), "{}", pf.dump_text());
    assert!(has(&receivers(&facts(&src), "ra"), "N"));
}

/// A run binds no rule whose only output is a node nothing reads: the whole
/// value of a returned call has one writer per argument handed back.
#[test]
fn a_run_leaves_out_the_whole_value_nothing_reads() {
    use crate::model::{Cons, guard};
    use crate::summary::{SLOT, Summary, compress};
    let [arg, part, whole, ret] = [SLOT, SLOT | 1, SLOT | 2, SLOT | 3];
    let hand = |dst| Cons::Guard {
        test: guard::NOT_UNDEF,
        from: arg,
        dst,
    };
    let meet = Cons::Meet {
        arg,
        part,
        dst: whole,
    };
    let mut s = Summary {
        nslots: 4,
        orig: vec![10, 11, 12, 13],
        params: vec![arg],
        own: vec![part],
        ret,
        edges: vec![(arg, whole)],
        cons: vec![(part, hand(whole)), (part, meet), (part, hand(ret))],
        ..Default::default()
    };
    compress(&mut s, &Default::default());
    assert_eq!(s.orig, vec![10, 11, 13]);
    assert!(s.edges.is_empty(), "{:?}", s.edges);
    assert!(
        matches!(s.cons[..], [(h, Cons::Guard { from, dst, .. })] if h == part && from == arg && dst == s.ret),
        "{:?}",
        s.cons
    );
}
