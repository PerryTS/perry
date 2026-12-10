// Regression test: reading object-metadata properties (`prototype`, `__proto__`, `constructor`) on
// a value the HIR tagged as a *native instance* must be a property GET, not an invoking native
// method call.
import { Readable } from "stream";
const lN: any = Readable.from(["a", "b"]);
// `.prototype` / `.constructor` / `.__proto__` are metadata reads, not calls.
console.log("prototype:", typeof lN.prototype);
console.log("constructor-is-fn:", typeof lN.constructor === "function");
console.log("ok");
