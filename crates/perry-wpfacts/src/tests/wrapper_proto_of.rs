//! WRAP-PROTO: the [[Prototype]] of `Object(value)` (20.1.1.1) is
//! `Object.prototype` for no value, `undefined` or `null` (an ordinary
//! object) and, by ToObject (7.1.18), the prototype of the value's kind
//! otherwise (`String.prototype`, `Number.prototype`, ...). A clone made on
//! it (`Object.create(Object.getPrototypeOf(o))`, pino's redact) reads that
//! realm chain: a key no link holds is no callee (the call throws a
//! TypeError, 7.3.14) and its argument reaches no code (pino
//! `this.emit(...)`). `PERRY_FACTS_WRAPPROTO=0`: off.
use super::*;

const WRAPPERS: &[&str] = &[
    "Object()",
    "Object(null)",
    "new Object()",
    "Object(\"a\")",
    "Object(1)",
];

fn clone_src(w: &str) -> String {
    format!(
        r#"class H {{ v: number; constructor(v: number) {{ this.v = v; }} }}
function clone(v: any) {{ return Object.create(Object.getPrototypeOf(v)); }}
const c = clone({w});
try {{ console.log(c.emit(new H(1))); }} catch (e) {{ console.log("threw"); }}
console.log(typeof c.hasOwnProperty);
"#
    )
}

#[test]
fn a_key_no_wrapper_prototype_holds_is_no_callee() {
    let bad: Vec<String> = WRAPPERS
        .iter()
        .filter_map(|w| {
            let pf = facts(&clone_src(w));
            tmpl(&pf, "H")
                .escape
                .as_ref()
                .map(|e| format!("{w}: {e:?}"))
        })
        .collect();
    assert!(bad.is_empty(), "{bad:#?}");
}

/// A write of the key onto a primitive's prototype is the written member:
/// it runs and hands its argument to unknown code.
#[test]
fn a_key_written_onto_a_primitive_prototype_is_the_written_member() {
    let pf = facts(
        r#"import "unseen-host";
declare const ext: any;
class H { v: number; constructor(v: number) { this.v = v; } }
(String.prototype as any).emit = function (x: any) { ext(x); return 1; };
function clone(v: any) { return Object.create(Object.getPrototypeOf(v)); }
const c = clone(Object("a"));
console.log(c.emit(new H(1)));
"#,
    );
    assert!(tmpl(&pf, "H").escape.is_some(), "{}", pf.dump_text());
}
