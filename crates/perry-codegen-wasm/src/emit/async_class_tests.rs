//! Classes used inside an async body on the web target, which is emitted as JavaScript.

use super::run_web_source;

// An async body reads, writes and calls a class's statics (an async static included), uses
// the class as a value, and evaluates class expressions and a class declaration: one with
// captures, a static field and a static block. Expected output is Node's.
#[test]
fn async_body_uses_statics_class_values_and_class_expressions() {
    assert_eq!(
        run_web_source(
            r#"
class P {
  static f = 4;
  static s(x: number) { return "S" + x + this.f; }
  static async as(x: number) { await 0; return "AS" + x; }
  v = 7;
}
async function statics(): Promise<string> {
  await 0;
  const a = P.s(1);
  P.f = 5;
  const C: any = P;
  return [a, P.f, P.s(2), await P.as(3), typeof P, new C().v, C === P].join(" ");
}
async function expressions(): Promise<string> {
  await 0;
  let n = 2;
  const K = class { x() { return 3; } };
  const L = class Named { static z = 9; static w = 0; static { Named.w = this.z + 1; } y() { return n; } };
  n = 5;
  class Q { toString() { return "Q!"; } }
  return [new K().x(), L.z, L.w, new L().y(), String(new Q())].join(" ");
}
statics()
  .then((v) => console.log(v), (e) => console.log("threw " + e.message))
  .then(() => expressions())
  .then((v) => console.log(v), (e) => console.log("threw " + e.message));
"#
        ),
        "S14 5 S25 AS3 function 7 true\n3 9 10 5 Q!"
    );
}
