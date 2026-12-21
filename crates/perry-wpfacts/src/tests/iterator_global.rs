//! `globalThis.Iterator` is a global the realm defines (ECMA-262 27.1.3.1):
//! read through the global object it is the `Iterator` constructor, the one
//! the bare name gives. Without the global object's declared key the read
//! answers `undefined` and a branch on it is decided dead
//! (`globalThis.Iterator ? "yes" : "no"` printed `no`).
use super::*;

/// (may be unknown, the objects) the field `hit` of the holder can hold when
/// it is stored under `cond`.
fn hit(head: &str, cond: &str) -> (bool, usize) {
    let src = format!(
        r#"{head}
const holder: any = {{ hit: null }};
function probe() {{ if ({cond}) {{ holder.hit = {{ h: 1 }}; }} }}
probe();
console.log(holder.hit);
"#
    );
    let pf = facts(&src);
    let fs: Vec<_> = pf
        .templates
        .iter()
        .flat_map(|t| &t.fields)
        .filter(|f| f.key == "hit")
        .collect();
    assert!(!fs.is_empty(), "no field hit\n{}", pf.dump_text());
    (fs[0].kind.top, fs[0].kind.objs.len())
}

#[test]
fn the_iterator_global_read_through_the_global_object_is_the_constructor() {
    let mut failures = Vec::new();
    for (head, cond) in [
        ("const I: any = (globalThis as any).Iterator;", "I"),
        (
            "const I: any = (globalThis as any).Iterator;",
            "typeof I === \"function\"",
        ),
        ("const I: any = (globalThis as any)[\"Iterator\"];", "I"),
        (
            "const I: any = (globalThis as any).Iterator;",
            "typeof I.from === \"function\"",
        ),
        (
            "const I: any = (globalThis as any).Iterator;",
            "typeof I.concat === \"function\"",
        ),
        (
            "const part: any = Object.getOwnPropertyDescriptor((globalThis as any).Iterator.prototype, \"constructor\")?.get;",
            "typeof part === \"function\"",
        ),
        (
            "const part: any = Object.getOwnPropertyDescriptor((globalThis as any).Iterator.prototype, \"constructor\")?.set;",
            "typeof part === \"function\"",
        ),
    ] {
        let (top, n) = hit(head, cond);
        if !top && n == 0 {
            failures.push(format!("{head} / {cond}"));
        }
    }
    assert!(
        failures.is_empty(),
        "the arm was decided dead for:\n{}",
        failures.join("\n")
    );
}

/// Control: a global name the realm does not define is the program's, and
/// this program never writes it.
#[test]
fn a_global_the_realm_does_not_define_stays_undefined() {
    let (top, n) = hit(
        "const I: any = (globalThis as any).IteratorNoSuchGlobal;",
        "I",
    );
    assert!(!top && n == 0, "top {top}, objects {n}");
}
