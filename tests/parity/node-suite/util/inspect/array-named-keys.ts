// An array prints its own non-index keys, string then symbol, after the elements.
import { inspect } from "node:util";
const a: any = [1, 2];
a.extra = "x";
a[Symbol.iterator] = function () { return [][Symbol.iterator](); };
console.log(a);
const b: any = [1];
b.fn = function () {};
console.log([b], { b });
const e: any = [];
e.k = 1;
console.log(e, [e]);
Object.defineProperty(e, "hid", { value: 2, enumerable: false });
console.log(inspect(e, { showHidden: true }));
console.log(inspect([1, 2], { showHidden: true }));
const s: any = [1, , 3];
s.name = "n";
console.log(inspect(b, { showHidden: true }));
