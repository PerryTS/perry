// CLASSREALM + R-V: a class value's Function family is the program realm's;
// a vm context's classes get the context's own Function.prototype.
import * as vm from "node:vm";

class Main {
  static who(): string {
    return "main";
  }
}
console.log("main", Main.who());
const ctx = vm.createContext({});
const res = vm.runInContext(
  "class V { static who() { return 'vm'; } } " +
    "[V.who(), Object.getPrototypeOf(V) === Function.prototype, new V() instanceof V]",
  ctx,
);
console.log("vm", res[0], res[1], res[2]);
const V = vm.runInContext("V", ctx);
console.log("cross", Object.getPrototypeOf(V) === Function.prototype, V instanceof Function);
console.log("main proto", Object.getPrototypeOf(Main) === Function.prototype);
vm.runInContext("Function.prototype.vmOnly = 1", ctx);
console.log("isolated", (Main as any).vmOnly, (function () {} as any).vmOnly);
class Late {
  static l(): number {
    return 9;
  }
}
console.log("late", Late.l(), Object.getPrototypeOf(Late) === Function.prototype, (Late as any).vmOnly);
