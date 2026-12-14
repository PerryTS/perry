// A regex literal before the realm global, then a vm context with its own
// RegExp family: the two realms stay apart (R-V).
import * as vm from "node:vm";
const re = /v(\d)/;
const m = re.exec("v7");
const ctx = vm.createContext({});
const inner = vm.runInContext("/w(\\d)/", ctx);
const innerMatch = vm.runInContext("\"w8\".match(/w(\\d)/)[1]", ctx);
const innerCtor = vm.runInContext("RegExp", ctx);
console.log(m && m[1], innerMatch);
console.log(re instanceof innerCtor, innerCtor === RegExp);
console.log(Object.getPrototypeOf(re) === RegExp.prototype, Object.prototype.toString.call(inner));
const late = /late/;
console.log(Object.getPrototypeOf(late) === RegExp.prototype, late.constructor === RegExp);
