// With getters, an accessor runs with the inspected object as its receiver.
import { inspect } from "node:util";
class C { get g() { return typeof this === "object" && this instanceof C ? "inst" : typeof this; } }
console.log(inspect(new C(), { showHidden: true, getters: true }));
const arr: any = [1];
Object.defineProperty(arr, "len2", { get() { return this.length * 2; }, enumerable: true });
console.log(inspect(arr, { getters: true }));
const obj = { get o() { return { self: this === obj } } };
console.log(inspect(obj, { getters: true }));
