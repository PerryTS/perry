//! `obj[key](args)` on the web target.

use super::run_web_source;

// A method read by a computed key, a string or a symbol, is called with the object as its
// receiver: an object literal's, a class's, a generator's and an array's
// `[Symbol.iterator]`, and a function stored in an array. Expected output is Node's.
#[test]
fn computed_key_method_call_takes_its_receiver() {
    assert_eq!(
        run_web_source(
            r#"
const tag = Symbol("tag");
const o: any = { v: 3, m(this: any, d: number) { return this.v + d; }, [tag]() { return this === o; } };
const key = "m";
class C { v = 4; [Symbol.iterator]() { return this.v; } }
function* gen() { yield 1; }
const it: any = gen();
const arr: any = [5, 6];
const fns: any[] = [function (this: any) { return this === fns; }];
console.log(o[key](1), o[tag](), (new C() as any)[Symbol.iterator](), it[Symbol.iterator]() === it, arr[Symbol.iterator]().next().value, fns[0]());
"#
        ),
        "4 true 4 true 5 true"
    );
}
