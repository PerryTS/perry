// R-UNBORN-PROTO-MISS: a miss on an object of a vm context uses that
// realm own Object.prototype, never the program realm one. A key added to
// the context Object.prototype is found by the context objects only.
import * as vm from "node:vm";
const ctx = vm.createContext({});
const vo = vm.runInContext("({ x: 1 })", ctx);
console.log(vo.allowNegative, vo.toString === vm.runInContext("Object.prototype.toString", ctx), typeof vo.hasOwnProperty);
vm.runInContext("Object.prototype.vmOnly = 5", ctx);
const po: any = { y: 2 };
console.log(vo.vmOnly, po.vmOnly, vo.allowNegative);
console.log(Object.getPrototypeOf(vo) === Object.prototype, Object.getPrototypeOf(vo) === vm.runInContext("Object.prototype", ctx));
