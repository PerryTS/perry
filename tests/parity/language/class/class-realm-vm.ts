// CLASSREALM + R-V: a class value's Function family is the program realm's;
// a vm context's own Function family never replaces it, before or after.
import * as vm from "node:vm";

class Main {
  static who(): string {
    return "main";
  }
}
console.log("main", Main.who());
const ctx = vm.createContext({});
const res = vm.runInContext(
  "function V(a, b) { return a + b; } [V(1, 2), V.call(null, 3, 4), typeof Function.prototype.call]",
  ctx,
);
console.log("vm", res[0], res[1], res[2]);
console.log("main proto", Object.getPrototypeOf(Main) === Function.prototype);
class Late {
  static l(): number {
    return 9;
  }
}
console.log("late", Late.l(), Object.getPrototypeOf(Late) === Function.prototype);
const f = function () {};
console.log("fn", Object.getPrototypeOf(f) === Function.prototype);
