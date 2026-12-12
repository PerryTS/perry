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

// Join reads `length`, converts the separator, then reads each index once as it is
// reached: a getter runs once, an own `Symbol.iterator` plays no part, a separator's or
// an earlier element's conversion that writes a later element is seen, and a nested
// array subclass's own `toString` converts it. Expected output is Node 26.12.1's.
#[test]
fn join_reads_each_index_once_live_and_honours_a_nested_override() {
    assert_eq!(
        run_web_source(
            r#"
let reads = 0;
const g: any[] = [1, 2];
Object.defineProperty(g, 0, { get() { reads++; return 1; } });
const once = g.join() + ":" + reads;
const it: any[] = [{}];
(it as any)[Symbol.iterator] = 1;
let iterOut: string;
try { iterOut = it.join(); } catch (e: any) { iterOut = "threw " + e.name; }
class Sep { arr: any[]; constructor(arr: any[]) { this.arr = arr; } toString() { this.arr[1] = "new"; return "|"; } }
const live: any[] = [{}, "old"];
const liveOut = live.join(new Sep(live) as any);
class Child extends Array<number> { toString() { return "custom"; } }
const child = new Child();
child.push(1, 2);
const nested = [child, 3].join(";");
const conv = { toString() { live2[1] = "changed"; return "a"; } };
const live2: any[] = [conv, "b"];
const live2Out = live2.join("-");
console.log([once, iterOut, liveOut, nested, live2Out].join(" | "));
"#
        ),
        "1,2:1 | [object Object] | [object Object]|new | custom;3 | a-changed"
    );
}
