//! Method-call dispatch, ES evaluation order, exception propagation, and
//! zero-argument `toString()` on the web target.

use super::{run_web_source, run_web_ui_source_then};

// User methods whose names match internal `__memDispatch` or `__perryUiDispatch`
// bridge opcodes run the user's method instead of being hijacked by the bridge.
#[test]
fn user_methods_do_not_collide_with_bridge_opcode_names() {
    assert_eq!(
        run_web_source(
            r#"
const obj: any = {
  base: 100,
  js_add(n: number) { return this.base + n; },
  is_truthy() { return "obj-truthy"; },
  string_len() { return "obj-len"; },
  method_get() { return "obj-get"; },
  method_invoke() { return "obj-invoke"; },
  perry_ui_text_create() { return "obj-ui"; },
};
class BridgeNamed {
  base = 10;
  js_add(n: number): number { return this.base + n; }
  is_truthy(): string { return "cls-truthy"; }
  string_len(): number { return this.base * 2; }
}
const inst: any = new BridgeNamed();
const key = "js_add";
console.log([
  obj.js_add(1),
  obj.is_truthy(),
  obj.string_len(),
  obj.method_get(),
  obj.method_invoke(),
  obj.perry_ui_text_create(),
  obj[key](5),
  inst.js_add(2),
  inst.is_truthy(),
  inst.string_len(),
].join(","));
"#
        ),
        "101,obj-truthy,obj-len,obj-get,obj-invoke,obj-ui,105,12,cls-truthy,20"
    );
}

// Method lookup happens after receiver evaluation and before argument evaluation:
// getters run before args, nullish receivers throw before args, an argument mutating
// the property does not change the already-looked-up callee, and a non-callable
// looked-up property throws TypeError only after args are evaluated.
#[test]
fn method_call_evaluates_lookup_before_arguments() {
    assert_eq!(
        run_web_source(
            r#"
const log: string[] = [];
function record(tag: string, val: any) { log.push(tag); return val; }

const withGetter: any = {
  tag: "recv",
  get run() {
    log.push("get");
    return function (this: any, a: number, b: number) {
      log.push("call:" + this.tag + ":" + a + ":" + b);
      return a + b;
    };
  },
};
const sum = withGetter.run(record("a1", 2), record("a2", 3));

let nilArgRan = false;
let nilErr = "";
const nil: any = null;
try {
  nil.missing((nilArgRan = true, 1));
} catch (e: any) {
  nilErr = e.name;
}

let undefArgRan = false;
let undefErr = "";
const undef: any = undefined;
try {
  undef.missing((undefArgRan = true, 1));
} catch (e: any) {
  undefErr = e.name;
}

let throwGetterArgRan = false;
let throwGetterErr = "";
const badGetter: any = {
  get boom() { throw new Error("getter-boom"); },
};
try {
  badGetter.boom((throwGetterArgRan = true, 1));
} catch (e: any) {
  throwGetterErr = e.message;
}

class Runner {
  go(x: string): string { return "proto:" + x; }
}
const r: any = new Runner();
const firstGo = r.go((r.go = 5, "ok"));
let secondGoErr = "";
try {
  r.go();
} catch (e: any) {
  secondGoErr = e.name;
}

const nonCallLog: string[] = [];
const nonCallable: any = {
  get notFn() { nonCallLog.push("get"); return 42; },
};
let nonCallErr = "";
try {
  nonCallable.notFn((nonCallLog.push("arg"), 1));
} catch (e: any) {
  nonCallErr = e.name;
}

const spreadLog: string[] = [];
const spreadObj: any = {
  get f() {
    spreadLog.push("sget");
    return (x: number, y: number) => x + y;
  },
};
const spreadRes = spreadObj.f(...(spreadLog.push("sarg"), [4, 5]));
let nilSpreadArgRan = false;
let nilSpreadErr = "";
try {
  nil.f(...(nilSpreadArgRan = true, [1]));
} catch (e: any) {
  nilSpreadErr = e.name;
}

console.log(log.join(",") + "=" + sum);
console.log([nilErr, nilArgRan, undefErr, undefArgRan, throwGetterErr, throwGetterArgRan].join(","));
console.log([firstGo, secondGoErr, nonCallLog.join(",") + ":" + nonCallErr].join("|"));
console.log([spreadLog.join(",") + "=" + spreadRes, nilSpreadErr, nilSpreadArgRan].join("|"));

class Parent { m(): number { return 1; } }
class Child extends Parent { get m(): () => number { return () => 2; } }
const child: any = new Child();
const getterOverride = child.m();
(Parent.prototype as any).m = () => 99;
const patchedProto = (new Parent() as any).m();
console.log(getterOverride + "," + patchedProto);
"#
        ),
        "get,a1,a2,call:recv:2:3=5\nTypeError,false,TypeError,false,getter-boom,false\nproto:ok|TypeError|get,arg:TypeError\nsget,sarg=9|TypeError|false\n2,99"
    );
}

// Zero-argument `x.toString()` looks up and invokes `x.toString` directly instead of
// coercing with `String(x)` (which probes `Symbol.toPrimitive`).
#[test]
fn zero_arg_to_string_calls_method_without_probing_to_primitive() {
    assert_eq!(
        run_web_source(
            r#"
const HostFn: any = (globalThis as any).Function;
const makeStrictProxy: any = new HostFn(
  "seen",
  `return new Proxy({}, {
    get(_target, prop) {
      seen.push(String(prop));
      if (prop === "toString") return () => "from-proxy";
      throw new Error("unexpected access: " + String(prop));
    },
  });`,
);
const seen: string[] = [];
const strictProxy: any = makeStrictProxy(seen);
const proxyOut = strictProxy.toString();

const both: any = {
  label: "custom",
  toString() { return "toString:" + this.label; },
  [Symbol.toPrimitive]: new HostFn('throw new Error("toPrimitive-called");'),
};
const customOut = both.toString();
let coerceErr = "";
try {
  String(both);
} catch (e: any) {
  coerceErr = e.message;
}

class Base { toString(): string { return "base-cls"; } }
class Sub extends Base {}
class Plain {}
const nullProto: any = Object.create(null);
const nil: any = null;
const undef: any = undefined;
function catchName(fn: () => any): string {
  try { fn(); return "no-throw"; } catch (e: any) { return e.name; }
}

console.log([
  proxyOut,
  seen.join("+"),
  customOut,
  coerceErr,
  (42).toString(),
  (-7).toString(),
  true.toString(),
  "hi".toString(),
  Symbol("s").toString(),
  new Base().toString(),
  new Sub().toString(),
  new Plain().toString(),
  catchName(() => nil.toString()),
  catchName(() => undef.toString()),
  catchName(() => nullProto.toString()),
].join("|"));
async function asyncProxyToString(): Promise<string> {
  return strictProxy.toString();
}
asyncProxyToString().then((v) => console.log("async:" + v + ":" + seen.join("+")));
"#
        ),
        "from-proxy|toString|toString:custom|toPrimitive-called|42|-7|true|hi|Symbol(s)|base-cls|base-cls|[object Object]|TypeError|TypeError|TypeError\nasync:from-proxy:toString+toString"
    );
}

// Exceptions thrown during `method_get` or `method_invoke` integrate with nested WASM
// `try`/`catch`/`finally` without escaping or corrupting pending exceptions, while
// async bodies still reject when a compiled method throws inside an enclosing sync `try`.
#[test]
fn method_dispatch_exceptions_respect_nested_try_catch_and_finally() {
    assert_eq!(
        run_web_source(
            r#"
class Nested {
  fail(msg: string): string { throw new Error(msg); }
  failUndef(): string { throw undefined; }
  recover(): string {
    try {
      return this.fail("inner");
    } catch (e: any) {
      return "caught:" + e.message;
    }
  }
  rethrow(): string {
    try {
      return this.fail("first");
    } catch (_e: any) {
      throw new Error("second");
    }
  }
  ping(): string { return "pong"; }
}

const inst = new Nested();
const closureObj: any = {
  boom() { throw new Error("closure-boom"); },
};

const out: string[] = [];
try {
  out.push(inst.recover());
} catch (e: any) {
  out.push("unexpected:" + e.message);
}
try {
  inst.rethrow();
} catch (e: any) {
  out.push("rethrow:" + e.message);
}
try {
  inst.failUndef();
} catch (e: any) {
  out.push("undef:" + String(e));
}
try {
  closureObj.boom();
} catch (e: any) {
  out.push("closure:" + e.message);
}
try {
  (1).toString(999);
} catch (e: any) {
  out.push("host:" + e.name);
}
let finallyRan = "";
try {
  try {
    inst.fail("outer-fin");
  } finally {
    finallyRan = inst.ping();
  }
} catch (e: any) {
  out.push("fin:" + finallyRan + ":" + e.message);
}

async function asyncFail(): Promise<string> {
  return inst.fail("async-err");
}
try {
  asyncFail()
    .then((v) => console.log("async-ok:" + v))
    .catch((e: any) => console.log("async-rejected:" + e.message));
} catch (_e: any) {
  console.log("sync-caught-async");
}
console.log(out.join("|"));
"#
        ),
        "caught:inner|rethrow:second|undef:undefined|closure:closure-boom|host:RangeError|fin:pong:outer-fin\nasync-rejected:async-err"
    );
}

// Registered UI widget/state handles still dispatch through `__uiMethodMap`, while
// ordinary numbers that are not UI handles throw `TypeError`.
#[test]
fn ui_handles_keep_ui_method_fallback_and_plain_numbers_throw() {
    assert_eq!(
        run_web_ui_source_then(
            r#"
import { Button } from "perry/ui";
function rename(widget: any, title: string) {
  widget.setTitle(title);
}
const btn: any = Button("Initial", () => {});
rename(btn, "Updated");
let plainErr = "";
try {
  const n: any = 999999;
  n.setTitle("Nope");
} catch (e: any) {
  plainErr = e.name;
}
console.log("plain:" + plainErr);
"#,
            r#"
const buttons = [...uiHandles.values()].filter(el => el.tagName === "BUTTON");
console.log("title:" + buttons[0].textContent);
const state = uiStateCreate(42);
console.log("state:" + __jsMethodInvoke(__jsMethodGet(state, "get"), []));
"#
        ),
        "plain:TypeError\ntitle:Updated\nstate:42"
    );
}
