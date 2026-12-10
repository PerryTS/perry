//! `obj[key](args)` on the web target.

use super::{run_web_source, run_web_source_then};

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

// `o[key](args)` reads the method (and coerces `key`) before evaluating the arguments,
// and calls the captured method with `o` as its receiver. Expected output is Node's.
#[test]
fn computed_key_method_is_read_before_its_arguments() {
    assert_eq!(
        run_web_source(
            r#"
const log: string[] = [];
const o: any = {
  v: 10,
  m(this: any, a: number) { log.push("call"); return this.v + a; },
};
const key = { toString() { log.push("key"); return "m"; } };
function swap() {
  log.push("arg");
  o.m = () => 999;
  return 1;
}
console.log(o[key as any](swap()), log.join(","));
const o2: any = { m: () => 1 };
function swap2() { o2.m = () => 2; return 0; }
const k = "m";
console.log(o2[k](swap2()));
"#
        ),
        "11 key,arg,call\n1"
    );
}

// A computed method call leaves nothing behind: the method it read before its arguments
// is not a handle (the handle store is never swept), and a call whose argument throws
// does not keep its receiver and method alive once a later call reuses its frame.
#[test]
fn computed_key_method_calls_leave_no_method_reference_behind() {
    assert_eq!(
        run_web_source_then(
            r#"
const o: any = { v: 1, m(this: any, a: number) { return this.v + a; } };
const k = "m";
let s = 0;
for (let i = 0; i < 300; i++) s += o[k](i);
function boom(): number { throw 1; }
let caught = 0;
for (let i = 0; i < 300; i++) { try { o[k](boom()); } catch (e) { caught++; } }
console.log(s, caught);
"#,
            "console.log([...handleStore.values()].filter((v) => v && typeof v === 'object' && 'r' in v && 'm' in v).length, __pendingMethodRefs.size <= 1);"
        ),
        "45150 300\n0 true"
    );
}
