// What counts as an Error: `warning instanceof Error` for emitWarning and an
// unhandled "error" event, [[ErrorData]] for Error.isError, and either for an
// assert message.
import assert from "node:assert";
import { EventEmitter } from "node:events";
import { types } from "node:util";

class Sub extends Error {}
class SubSub extends Sub {
  code = "E_SUB";
}
class TypeSub extends TypeError {}
class NotError {}
function Old(this: any) {}
(Old as any).prototype = Object.create(Error.prototype);
const nullProto: any = new Error("np");
Object.setPrototypeOf(nullProto, null);

const cases: [string, any][] = [
  ["Error", new Error("a")],
  ["TypeError", new TypeError("b")],
  ["subclass", new Sub("c")],
  ["second subclass", new SubSub("d")],
  ["TypeError subclass", new TypeSub("e")],
  ["Object.create", Object.create(Error.prototype)],
  ["old style", new (Old as any)()],
  ["proxy", new Proxy(new Error("f"), {})],
  ["proxy of subclass", new Proxy(new Sub("g"), {})],
  ["DOMException", new DOMException("h")],
  ["null prototype", nullProto],
  ["Error.prototype", Error.prototype],
  ["other class", new NotError()],
  ["look-alike", { name: "Error", message: "m", stack: "" }],
  ["array", []],
  ["null", null],
  ["undefined", undefined],
  ["number", 1],
];

let delivered = 0;
process.on("warning", (w: any) => {
  if (cases.some(([, v]) => v === w)) delivered++;
});

const outcome = (f: () => void, v: any): string => {
  try {
    f();
    return "ok";
  } catch (e: any) {
    return e === v ? "same" : String(e.code);
  }
};

for (const [label, v] of cases) {
  console.log(
    label,
    outcome(() => process.emitWarning(v), v),
    outcome(() => {
      new EventEmitter().emit("error", v);
    }, v),
    (Error as any).isError(v),
    types.isNativeError(v),
  );
}
for (const [label, v] of cases.slice(0, 10)) {
  console.log(label, outcome(() => assert(false, v), v), outcome(() => assert.fail(v), v));
}
setTimeout(() => console.log("delivered", delivered), 20);
