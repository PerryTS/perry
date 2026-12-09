//! An array's join over elements whose conversion methods are Perry closures, which the
//! host's own join cannot call.

use super::run_web_source;

// Expected output is Node 26.12.1's.
#[test]
fn join_runs_an_element_s_closure_conversion_methods() {
    assert_eq!(
        run_web_source(
            r#"
const o = { toString() { return "obj"; } };
const v = { valueOf() { return 7; } };
const t = (f: () => any) => { try { return String(f()); } catch (e: any) { return "threw " + e.message; } };
const cyc: any[] = [o];
cyc.push(cyc);
console.log([t(() => [o].join()), t(() => [o, 1, "a", null].join("-")), t(() => [[o, 2], o].join(";")), t(() => [v].join()), t(() => cyc.join()), t(() => [new Date(0)].join() === String(new Date(0)))].join(" | "));
"#
        ),
        "obj | obj-1-a- | obj,2;obj | [object Object] | obj, | true"
    );
}
