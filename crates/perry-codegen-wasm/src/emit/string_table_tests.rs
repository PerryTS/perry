//! Strings the emitter uses without the program spelling them. Each is interned where the
//! emitter uses it; entry 0 of the string table is `""`.

use super::{run_web_source, run_web_source_with_dom};

// `join()` separates with a comma in a program without a `","` literal.
#[test]
fn join_without_an_argument_separates_with_a_comma() {
    assert_eq!(
        run_web_source(
            r#"
function j(s: any) { return s.join(); }
console.log(j([1, 2, 3]));
console.log(j(Object.keys({ x: 1, y: 2 })));
function n(r: Response): any { return r.join(); }
console.log(n(["p", "q"] as any));
"#
        ),
        "1,2,3\nx,y\np,q"
    );
}

// A typed array's `join()` separates with a comma too: the separator is interned where the
// join is emitted, not read as string id 0.
#[test]
fn typed_array_join_without_an_argument_separates_with_a_comma() {
    assert_eq!(
        run_web_source(
            r#"
function j(s: any) { return s.join(); }
console.log(j(new Int32Array([1, 2, 3])));
"#
        ),
        "1,2,3"
    );
}

// `new` of a built-in without a lowering of its own makes an instance of that name, not
// of the class whose name is the string table's first entry.
#[test]
fn new_of_an_unlowered_built_in_keeps_its_class_name() {
    assert_eq!(
        run_web_source(
            r#"
class Authorization { secret() { return "s3"; } }
const h: any = new Headers();
const b: any = new Blob([]);
console.log(new Authorization().secret(), typeof h.secret, h instanceof Authorization);
console.log(Object.getPrototypeOf(h) === Object.getPrototypeOf(b));
"#
        ),
        "s3 undefined false\nfalse"
    );
}

// A method call on a value with a built-in's static type that has no lowering of its own
// reaches the method it names, with its arguments. Nothing else here spells `entries`.
#[test]
fn a_native_instance_call_dispatches_on_its_method_name() {
    assert_eq!(
        run_web_source(
            r#"
class Base { clone(): any { return "base clone"; } }
class Fake extends Base {
  Authorization() { return "wrong method"; }
  formData(): any { return "fake formData"; }
}
function call(r: Response): any[] { return [r.clone(), r.formData()]; }
for (const v of call(new Fake() as any)) console.log(v);
function listedOn(h: Headers): any { return h.entries(); }
try { console.log(listedOn(Object as any)); } catch (e) { console.log("threw " + (e instanceof TypeError)); }
"#
        ),
        "base clone\nfake formData\nthrew true"
    );
}

// A perry/audio call reaches its bridge function.
#[test]
fn a_perry_audio_call_reaches_its_bridge_function() {
    const AUDIO: &str = r#"
const stub = {appendChild() {}, style: {}};
globalThis.document = {createElement: () => ({...stub}), getElementById: () => null, head: stub, body: stub};
globalThis.window ??= globalThis;
window.AudioContext = class {
  currentTime = 0;
  createGain() { return { gain: { value: 1, cancelScheduledValues() {}, setValueAtTime() {}, linearRampToValueAtTime() {} }, connect() {} }; }
};
"#;
    assert_eq!(
        run_web_source_with_dom(
            r#"
import { createBus } from "perry/audio";
const bus = createBus("music");
console.log(typeof bus, (bus as any) > 0);
"#,
            AUDIO,
            "console.log(PERRY_AUDIO_BUSES.map((b) => b.name).join(\"|\"));"
        ),
        "number true\nmaster|music"
    );
}

// A string method called through a built-in's static type names a bridge function the
// runtime has.
#[test]
fn a_native_instance_string_call_names_an_existing_bridge_function() {
    assert_eq!(
        run_web_source(
            r#"
function all(r: Response): any[] {
  return [r.charAt(1), r.indexOf("c"), r.toLowerCase(), r.toUpperCase(), r.startsWith("aB"),
    r.endsWith("Bc"), r.padStart(5, "-"), r.padEnd(5, "+")];
}
for (const v of all("aBc" as any)) console.log(v);
"#
        ),
        "B\n2\nabc\nABC\ntrue\ntrue\n--aBc\naBc++"
    );
}

// The position of an `indexOf`, `includes`, `startsWith` or `endsWith` reaches it, and a
// pad's `undefined` fill is the default. Expected output is Node's.
#[test]
fn a_native_instance_string_call_hands_on_its_optional_arguments() {
    assert_eq!(
        run_web_source(
            r#"
function all(r: Response): any[] {
  return [r.indexOf("a", 1), r.indexOf("a"), r.indexOf("a", undefined), r.includes("a", 3), r.includes("a", 2),
    r.startsWith("b", 1), r.startsWith("b"), r.endsWith("b", 2), r.endsWith("b"),
    r.padStart(5, undefined), r.padEnd(5, undefined) + "|", r.padStart(6, null)];
}
for (const v of all("aba" as any)) console.log(v);
function known(s: string, fill: any): string { return s.padStart(5, fill) + s.padEnd(5, fill) + "|"; }
console.log(known("aba", undefined), known("aba", 12));
"#
        ),
        "2\n0\n0\nfalse\ntrue\ntrue\nfalse\ntrue\nfalse\n  aba\naba  |\nnulaba\n  abaaba  | 12abaaba12|"
    );
}
