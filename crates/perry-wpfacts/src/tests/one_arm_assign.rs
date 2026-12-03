//! Rule DA-G (`gen::narrow::da_half`): after `if (!d) { d = X; }` a read of
//! `d` holds `X`'s values or what `d` held where the test was false, which
//! a presence guard leaves without `null`/`undefined` (ECMA-262 14.6.2:
//! the test is evaluated once and selects the arm; 7.1.2 ToBoolean of
//! `undefined` and `null` is false). three.js GLTFLoader
//! `getDependency`: `let d = cache.get(key); if (!d) { d = ...; } return d;`.
use super::*;

/// The receivers the `.p` reads see, sorted.
fn recv(src: &str) -> Vec<String> {
    let pf = facts(src);
    let mut r: Vec<String> = pf
        .sites
        .iter()
        .filter(|s| s.key == "p" && !s.is_call)
        .flat_map(|s| s.receivers.iter().cloned())
        .collect();
    r.sort();
    r.dedup();
    r
}

fn prog(body: &str) -> String {
    format!(
        "class A {{ p = 1; }}
         const o: any = {{}};
         const k = 'a:' + process.argv.length;
         function maybe(): any {{ return process.argv.length > 2 ? new A() : undefined; }}
         function dep(): any {{ {body} }}
         const x: any = dep();
         console.log(x.p);"
    )
}

const A_ONLY: &[&str] = &["t.ts:A"];

fn keeps_undefined(v: &[String]) -> bool {
    v.iter().any(|r| r.contains("undefined"))
}

#[test]
fn write_in_the_arm_a_falsy_test_selects_leaves_no_undefined() {
    let v = recv(&prog(
        "let d = o[k]; if (!d) { d = new A(); o[k] = d; } return d;",
    ));
    assert_eq!(v, A_ONLY, "{v:?}");
}

#[test]
fn write_in_the_else_arm_of_a_truthy_test_leaves_no_undefined() {
    let v = recv(&prog(
        "let d = o[k]; if (d) { console.log(1); } else { d = new A(); } return d;",
    ));
    assert_eq!(v, A_ONLY, "{v:?}");
}

#[test]
fn write_after_an_undefined_test_leaves_no_undefined() {
    let v = recv(&prog(
        "let d = o[k]; if (d === undefined) { d = new A(); } return d;",
    ));
    assert_eq!(v, A_ONLY, "{v:?}");
}

/// Control: the arm may complete without writing `d`.
#[test]
fn control_a_write_on_one_path_of_the_arm_keeps_undefined() {
    let v = recv(&prog(
        "let d = o[k]; if (!d) { if (process.argv.length > 3) { d = new A(); } } return d;",
    ));
    assert!(keeps_undefined(&v), "{v:?}");
}

/// Control: a test that says nothing of `d`.
#[test]
fn control_a_test_of_another_value_keeps_undefined() {
    let v = recv(&prog(
        "let d = o[k]; if (process.argv.length > 3) { d = new A(); } return d;",
    ));
    assert!(keeps_undefined(&v), "{v:?}");
}

/// Control: the written value itself may be `undefined`.
#[test]
fn control_a_written_undefined_stays() {
    let v = recv(&prog("let d = o[k]; if (!d) { d = maybe(); } return d;"));
    assert!(keeps_undefined(&v), "{v:?}");
}

/// Control: a test that writes `d` is no narrowing of its earlier value.
#[test]
fn control_a_test_that_writes_the_local_keeps_undefined() {
    let v = recv(&prog(
        "let d: any = new A(); if (!(d = o[k])) { console.log(1); } else { d = new A(); } return d;",
    ));
    assert!(keeps_undefined(&v), "{v:?}");
}
