// The internal methods of a module namespace object: a definition that changes
// nothing succeeds, freezing fails, and a binding that is not initialized
// throws.
import * as self from "./namespace-define-own-property.ts";
const n: any = self;
const kind = (f: () => unknown) => { try { return f(); } catch (e: any) { return e.name; } };
const text = (f: () => unknown) => { try { return f(); } catch (e: any) { return e.name + " " + e.message; } };
console.log("early", kind(() => Object.keys(n)), kind(() => { for (const k in n) return k; }), kind(() => Reflect.defineProperty(n, "a", { value: 2 })));
export const a = 2;
export function f() {}
export let z = 1;
export const nan = NaN;
console.log(Object.keys(n));
for (const [label, d] of Object.entries({
  same: { value: 2 }, other: { value: 3 }, full: { value: 2, writable: true, enumerable: true, configurable: false },
  configurable: { value: 2, configurable: true }, hidden: { enumerable: false }, readonly: { writable: false },
  empty: {}, accessor: { get() { return 2; } },
}) as [string, PropertyDescriptor][]) {
  for (const key of ["a", "nope", Symbol.iterator]) {
    console.log(label, String(key), Reflect.defineProperty(n, key, d), text(() => Object.defineProperty(n, key, d) === n));
  }
}
console.log(Reflect.defineProperty(n, "nan", { value: NaN }), Reflect.defineProperty(n, "f", { value: f }), Reflect.defineProperty(n, "f", { value: 1 }));
z = 7;
console.log(Reflect.defineProperty(n, "z", { value: 1 }), Reflect.defineProperty(n, "z", { value: 7 }));
console.log(text(() => Object.freeze(n)), Object.isFrozen(n), text(() => Object.seal(n) === n));
console.log(text(() => { n.a = 2; }), "|", text(() => { n.nope = 2; }), "|", text(() => Object.setPrototypeOf(n, {})));
