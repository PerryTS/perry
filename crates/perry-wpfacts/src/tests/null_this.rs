//! A builtin called with `this` undefined or null through a receiver operand
//! (`f.call(undefined)`, `f.apply(null)`, a bound copy) does what the
//! member's own first step says, as the bare call `f()` does:
//! `Object.prototype.toString` gives a String (ECMA-262 20.1.3.6 steps 1-2),
//! `Function.prototype[@@hasInstance]` a Boolean (20.2.3.6), a member that
//! starts with ToObject(this) throws.
use super::*;

/// Whether the read `q.y` may find a value: `q` is a class instance joined
/// with what `expr` gives, so its key read names the kinds that reach it.
fn tag_of(setup: &str, expr: &str) -> ProgramFacts {
    facts(&format!(
        r#"
        const ts: any = Object.prototype.toString;
        const hi: any = (Function.prototype as any)[Symbol.hasInstance];
        const at: any = Array.prototype.slice;
        class S {{ y = 1; }}
        const pick: any = {{ "[object Null]": new S(), "[object Undefined]": new S() }};
        {setup}
        function f(k: any) {{ return pick[k]; }}
        const r: any = f({expr});
        if (r !== undefined) console.log(r.y);
    "#
    ))
}

/// Every form of the call reaches the code behind it with a value.
#[test]
fn object_to_string_of_undefined_and_null_gives_a_string() {
    for expr in [
        "Object.prototype.toString.call(null)",
        "Object.prototype.toString.call(undefined)",
        "ts.call(null)",
        "ts.call()",
        "ts.apply(undefined, [])",
        "ts.bind(null)()",
        "Reflect.apply(ts, undefined, [])",
    ] {
        let pf = tag_of("", expr);
        let y = site(&pf, "y");
        assert!(
            y.top || y.receivers.iter().any(|r| r.ends_with(":S")),
            "{expr}\n{}",
            pf.dump_text()
        );
    }
}
