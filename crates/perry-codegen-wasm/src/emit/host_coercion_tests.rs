//! A conversion to a primitive that the host runs on the web target.

use super::run_web_source;

// `String()`, a template and `+` run a `toString`, `valueOf` or `Symbol.toPrimitive` that is
// a Perry closure, with the object as `this`, in a synchronous and in an async body.
// Expected output is Node's.
#[test]
fn string_template_and_add_run_closure_conversion_methods() {
    assert_eq!(
        run_web_source(
            r#"
const o: any = { n: "TS", toString() { return this.n; } };
const v: any = { valueOf: () => 42, toString: () => "str" };
const p: any = {};
p[Symbol.toPrimitive] = (hint: string) => hint;
const d = new Date(0);
const show = (xs: any[]) => xs.map((x) => typeof x + ":" + x).join(" ");
console.log(show([String(o), `${o}`, "" + o, o.toString(), String(v), `${v}`, "" + v, v + 1, String(p), `${p}`, p + "", String({ a: 1 }), typeof (d + ""), String(Symbol("s"))]));
async function a(): Promise<string> {
  await 0;
  return show([String(o), `${o}`, "" + o, o.toString(), String(v), `${v}`, "" + v, v + 1, String(p), `${p}`, p + "", String({ a: 1 }), 1 + 2, "a" + 1]);
}
a().then((s) => console.log(s), (e) => console.log("threw " + e.message));
"#
        ),
        "string:TS string:TS string:TS string:TS string:str string:str string:42 number:43 string:string string:string string:default string:[object Object] string:string string:Symbol(s)\nstring:TS string:TS string:TS string:TS string:str string:str string:42 number:43 string:string string:string string:default string:[object Object] number:3 string:a1"
    );
}
