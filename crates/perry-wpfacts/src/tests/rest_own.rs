//! Rule R-REST-OWN (ECMA-262 10.2.11 FunctionDeclarationInstantiation, 8.6.3
//! BindingRestElement): a call writes its remaining arguments into the fresh
//! array it makes and into nothing else. An array the body assigns to the
//! rest parameter later never receives them (three.js `ConvertType`:
//! `params = [ getValueFromType( type, ...params ) ]`).

use super::*;

/// The program objects the reads of `.key` see.
fn seen(src: &str, key: &str) -> Vec<String> {
    let pf = facts(src);
    let mut v: Vec<String> = pf
        .sites
        .iter()
        .filter(|s| s.key == key && !s.is_call)
        .flat_map(|s| objects_of(&s.receivers))
        .collect();
    v.sort();
    v.dedup();
    v
}

const CLASSES: &str = "class N { who = 1; } class V { who = 2; }\n";

#[track_caller]
fn sees(body: &str, want: &[&str]) {
    let got = seen(&format!("{CLASSES}{body}"), "who");
    let want: Vec<String> = want.iter().map(|w| format!("t.ts:{w}")).collect();
    assert_eq!(got, want, "{body}");
}

/// The array assigned to the parameter keeps its own elements, whoever
/// assigns it: the body, a branch, a closure of the body.
#[test]
fn an_assigned_array_gets_no_argument() {
    for f in [
        "function f(...p: any[]) { if (p.length === 0) p = lit; return p; }",
        "const f = (...p: any[]) => { if (p.length === 0) p = lit; return p; };",
        "function f(...p: any[]) { const g = () => { p = lit; }; if (p.length === 0) g(); return p; }",
        "function f(a: any, ...p: any[]) { p = lit; return p; }",
        "class C { static m(...p: any[]) { p = lit; return p; } } const f = C.m;",
        "class C { p: any; constructor(...p: any[]) { p = lit; this.p = p; } } const f = (...a: any[]) => new C(...a).p;",
    ] {
        sees(
            &format!(
                "const lit: any[] = [new V()]; {f}
                 console.log(f(new N(), new N()).length, f().length);
                 console.log(lit[0].who);"
            ),
            &["V"],
        );
    }
}

/// The same in a generator body. The read of `lit` is unknown here (the
/// array is yielded), so only what must hold is asserted: no argument is
/// among its elements, and the read is not proven dead.
#[test]
fn an_array_assigned_in_a_generator_gets_no_argument() {
    let pf = facts(&format!(
        "{CLASSES}const lit: any[] = [new V()];
         function* g(...p: any[]) {{ if (p.length === 0) p = lit; yield p; }}
         const f = (...a: any[]) => g(...a).next().value;
         console.log(f(new N(), new N()).length, f().length);
         console.log(lit[0].who);"
    ));
    let reads: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "who" && !s.is_call)
        .collect();
    assert_eq!(reads.len(), 1);
    assert!(reads[0].top || !objects_of(&reads[0].receivers).is_empty());
    assert!(
        !objects_of(&reads[0].receivers)
            .iter()
            .any(|i| i == "t.ts:N")
    );
}

/// Unknown callers and spread calls write into the made array only.
#[test]
fn an_assigned_array_gets_no_spread_element() {
    sees(
        "const lit: any[] = [new V()];
         function f(...p: any[]) { if (p.length === 0) p = lit; return p; }
         const more: any[] = [new N()];
         console.log(f(...more).length, f().length);
         console.log(lit[0].who);",
        &["V"],
    );
}

/// The local still reads both arrays, and the made array still takes the
/// stores that go through the local.
#[test]
fn the_local_still_holds_the_arguments() {
    sees(
        "function f(...p: any[]) { return p[0]; } console.log(f(new N()).who);",
        &["N"],
    );
    sees(
        "function f(...p: any[]) { if (p.length === 0) p = [new V()]; return p[0]; }
         console.log(f(new N()).who, f().who);",
        &["N", "V"],
    );
    sees(
        "function f(...p: any[]) { p[0] = new V(); return p; } console.log(f(new N())[0].who);",
        &["N", "V"],
    );
    sees(
        "let kept: any;
         function f(...p: any[]) { kept = p; p = []; return p; }
         f(new N()); console.log(kept[0].who);",
        &["N"],
    );
    sees(
        "function f(...p: any[]) { const g = () => p[0]; const x = g(); p = [new V()]; return [x, g()]; }
         for (const o of f(new N())) console.log(o.who);",
        &["N", "V"],
    );
}

/// `arguments` beside the parameter holds every argument, assigned or not.
#[test]
fn arguments_beside_an_assigned_rest_parameter() {
    sees(
        "function f(...p: any[]) { p = [new V()]; return arguments[0]; }
         console.log(f(new N()).who);",
        &["N"],
    );
}
