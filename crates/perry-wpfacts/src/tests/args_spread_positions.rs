//! Rules ARGS-POS and SPREAD-POS. An `arguments` object holds argument `i`
//! at index `i` (ECMA-262 10.4.4.6 / 10.4.4.7: CreateDataProperty(obj,
//! ToString(index), args[index])) when the call has no spread argument; an
//! unmapped one (strict code) or a mapped one with no formal parameter is
//! index-exact like a rest array. A call whose one spread is its last
//! argument, after `fixed` plain ones, gives parameter `fixed + k` the `k`th
//! value the iteration yields (13.3.8.1 ArgumentListEvaluation): for an
//! Array, an `arguments` object or a typed array whose iteration is the
//! intrinsic one (23.1.5.1 %ArrayIteratorPrototype%.next: Get(O, k)), its
//! element `k`. Any other value (a Set, a Map, a String, a generator, an
//! unknown value) keeps the join of every value into every parameter.
//! (three.js WebGLState: `function compressedTexSubImage2D() {
//! gl.compressedTexSubImage2D(...arguments) }` handed the format, a member
//! of the WebGL context's chain, to the `data` parameter.)

use super::*;

fn whole(path: &str, src: &str) -> ProgramFacts {
    let path = path.to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    crate::compute(&[(path.clone(), &hir)], &FactsConfig::default())
}

const HEAD: &str = "class Cfmt { k = 1; m() { return 2; } }
     class Pval { p = 1; }
";

/// The receivers of the `key` read in module source `body`.
fn recv(path: &str, body: &str, key: &str) -> Vec<String> {
    let pf = whole(path, &format!("{HEAD}\n{body}"));
    let s = site(&pf, key);
    assert!(!s.top, "{key}: {:?}\n{}", s.receivers, pf.dump_text());
    s.receivers.clone()
}

fn has(r: &[String], class: &str) -> bool {
    r.iter().any(|n| n.contains(class))
}

/// The GIANT1 fixture: `w` forwards its `arguments`; `b` is the second
/// argument only.
#[test]
fn spread_of_arguments_binds_by_position() {
    let r = recv(
        "t.ts",
        "export function g(a: any, b: any) { return b.byteLength; }
         export function w() { return g(...arguments); }
         console.log(w(new Cfmt(), new Uint8Array(4)));",
        "byteLength",
    );
    assert!(!has(&r, "Cfmt"), "{r:?}");
    assert!(!r.is_empty(), "{r:?}");
}

/// A plain index read of an exact `arguments` object reads its argument.
#[test]
fn arguments_index_reads_its_argument() {
    let r = recv(
        "t.ts",
        "export function w(): any { return arguments[1]; }
         console.log(w(new Cfmt(), new Pval()).q1);",
        "q1",
    );
    assert!(has(&r, "Pval") && !has(&r, "Cfmt"), "{r:?}");
}

/// A store at a fixed index lands in that index; a computed-key store
/// reaches every index.
#[test]
fn arguments_stores_reach_their_index() {
    let r = recv(
        "t.ts",
        "export function w(): any { arguments[1] = new Cfmt(); return arguments[1]; }
         console.log(w(1, new Pval()).q2);",
        "q2",
    );
    assert!(has(&r, "Pval") && has(&r, "Cfmt"), "{r:?}");
    let r = recv(
        "t.ts",
        "export function w(i: number): any { arguments[i] = new Cfmt(); return arguments[1]; }
         console.log(w(0, new Pval()).q3);",
        "q3",
    );
    // REQLIT: the call passes the literal 0, so the store is arguments[0]
    // and arguments[1] is still the second argument only.
    assert!(has(&r, "Pval") && !has(&r, "Cfmt"), "{r:?}");
    let r = recv(
        "t.ts",
        "export function w(i: number): any { arguments[i] = new Cfmt(); return arguments[1]; }
         console.log(w(1, new Pval()).q5);",
        "q5",
    );
    assert!(has(&r, "Cfmt"), "{r:?}");
}

/// Control: a sloppy function with formals has a mapped `arguments`; an
/// assignment to `b` is read back through `arguments[1]` (10.4.4.7).
#[test]
fn mapped_arguments_see_parameter_stores() {
    let r = recv(
        "t.cts",
        "function g3(a: any, b: any) { return b.q4; }
         function m(a: any, b: any) { b = new Cfmt(); return g3(...arguments); }
         console.log(m(1, new Pval()));",
        "q4",
    );
    assert!(has(&r, "Cfmt"), "{r:?}");
}

/// Control: a Set's iteration is no index read: every value reaches every
/// parameter after the spread.
#[test]
fn spread_of_a_set_keeps_the_join() {
    let r = recv(
        "t.ts",
        "export function g(a: any, b: any) { return b.q5; }
         console.log(g(...new Set<any>([new Cfmt(), new Pval()])));",
        "q5",
    );
    assert!(has(&r, "Cfmt") && has(&r, "Pval"), "{r:?}");
}

/// An index-exact Array (a rest array, born with argument `k` at index
/// `k`): its element `k` is parameter `fixed + k`; the plain argument
/// before the spread is parameter 0 alone.
#[test]
fn spread_of_an_array_binds_by_position() {
    let r = recv(
        "t.ts",
        "export function g(a: any, b: any, c: any) { return b.q6; }
         export function w(...xs: any[]) { return g(new Cfmt(), ...xs); }
         console.log(w(new Pval(), new Cfmt()));",
        "q6",
    );
    assert!(has(&r, "Pval") && !has(&r, "Cfmt"), "{r:?}");
}

/// Control: a program write of `Array.prototype[Symbol.iterator]` makes
/// the iteration the program's: no positional read; the site is generic
/// (the generator's values are unknown) or sees the generator's values;
/// a positional read would give `b` the literal's `Pval` alone.
#[test]
fn a_written_array_iterator_keeps_the_join() {
    let src = format!(
        "{HEAD}\n(Array.prototype as any)[Symbol.iterator] = function* () {{ yield new Cfmt(); yield new Cfmt(); }};
         export function g(a: any, b: any) {{ return b.q7; }}
         console.log(g(...[new Cfmt(), new Pval()]));"
    );
    let pf = whole("t.ts", &src);
    let s = site(&pf, "q7");
    assert!(s.top || has(&s.receivers, "Cfmt"), "{:?}", s.receivers);
}
