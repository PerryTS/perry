//! `find`, `findIndex`, `findLast` and `findLastIndex` read every index below
//! `length` with no HasProperty test, so their callback gets `undefined` for a
//! hole of an Array and for any index an array-like lacks.
use super::*;
use crate::model::prim;

const FIND: [&str; 4] = ["find", "findIndex", "findLast", "findLastIndex"];

/// Whether the callback of `call` (its parameter is stored into `h.v`) may
/// get `undefined`.
fn gets_undefined(call: &str) -> bool {
    let pf = facts(&format!(
        "class H {{ v: any = 0; }}\nconst h = new H();\nconst P: any = Array.prototype;\n\
         const like: any = {{ length: 3, 0: 1, 2: 3 }};\n{call}\nconsole.log(h.v);\n"
    ));
    let k = field(tmpl(&pf, "H"), "v").kind.clone();
    assert!(!k.top && k.prims & prim::NUM != 0, "{call}: {k:?}");
    k.prims & prim::UNDEF != 0
}

const CB: &str = "(x: any) => { h.v = x; return false; }";

#[test]
fn a_dense_array_has_no_absent_element() {
    for m in FIND {
        assert!(!gets_undefined(&format!("[1, 2].{m}({CB});")), "{m}");
    }
}

#[test]
fn a_grown_length_leaves_holes_find_reads() {
    for m in FIND {
        let src = format!("const a: any[] = [1]; a.length = 3; a.{m}({CB});");
        assert!(gets_undefined(&src), "{m}");
    }
}

#[test]
fn an_array_like_may_lack_an_index() {
    for m in FIND {
        assert!(gets_undefined(&format!("P.{m}.call(like, {CB});")), "{m}");
    }
    let src = format!("P.forEach.call(like, {CB});");
    assert!(!gets_undefined(&src), "forEach skips it");
}

#[test]
fn a_callback_that_shrinks_the_array_reads_past_its_end() {
    for shrink in ["a.pop()", "a.shift()", "a.splice(1, 2)"] {
        for m in ["find", "findIndex", "findLast", "findLastIndex"] {
            let cb = format!("(x: any) => {{ h.v = x; {shrink}; return false; }}");
            let src = format!("const a: any[] = [1, 2, 3]; a.{m}({cb});");
            assert!(gets_undefined(&src), "{m} {shrink}");
        }
    }
}

#[test]
fn an_appending_callback_reads_no_absent_element() {
    let cb = "(x: any) => { h.v = x; a.push(4); return false; }";
    assert!(!gets_undefined(&format!(
        "const a: any[] = [1, 2, 3]; a.find({cb});"
    )));
}
