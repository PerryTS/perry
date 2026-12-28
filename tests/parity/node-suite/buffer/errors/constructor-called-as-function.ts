import { Buffer } from "node:buffer";

// Buffer and the constructor of an instance are one function, and check their
// second argument however they are reached.
const B: any = Buffer;
const C: any = Buffer.from("ab").constructor;
const show = (label: string, f: () => any) => {
  try {
    const r = f();
    console.log(label, Buffer.isBuffer(r), r.toString("hex"));
  } catch (e: any) {
    console.log(label, e.name, e.code, e.message);
  }
};
console.log(B === C);
const seconds: [string, unknown][] = [
  ["function", () => {}],
  ["symbol", Symbol("s")],
  ["object", {}],
  ["null", null],
  ["undefined", undefined],
  ["number", 3],
  ["hex", "hex"],
  ["nope", "nope"],
];
for (const [name, second] of seconds) {
  show(`C(text, ${name})`, () => C("6162", second));
  show(`new C(text, ${name})`, () => new C("6162", second));
  show(`Buffer(text, ${name})`, () => B("6162", second));
  show(`Buffer.call(text, ${name})`, () => B.call(null, "6162", second));
  show(`Reflect.construct(text, ${name})`, () => Reflect.construct(C, ["6162", second]));
}
show("C(function)", () => C(() => {}));
show("C()", () => C());
show("C(-1)", () => C(-1));
