// Object and array literals of a text the compiler does not see: their
// prototype, their keys and what a program changed before they are made.
import * as vm from "node:vm";

const tail = "\n//" + process.argv.length;
const R = (body: string, ...args: any[]) => {
  try {
    const result = new Function(body + tail)(...args);
    console.log(JSON.stringify(result, (_, value) => (value === undefined ? "undefined" : value)));
  } catch (error: any) {
    console.log(`${error?.name}: ${error?.message}`);
  }
};
R("return { a: 1, b: [2], c: { d: undefined } }");
R("return { b: 1, a: 2, 10: 3, 1: 4, '0x': 5, '-1': 6, '': 7 }");
R("return { a: 1, b: 2, a: 3 }");
R("return { a: 1, 'a': 2, ['a']: 3 }");
R("var a = 1, b = 2; return { a, b, 'c d': 3, é: 4, '😀': 5 }");
R("return Object.getPrototypeOf({ a: 1, __proto__: null })");
R("return Object.getPrototypeOf({ '__proto__': [] }) instanceof Array");
R("var __proto__ = 5; return Object.keys({ a: 1, __proto__ })");
R("return Object.keys({ ['__proto__']: 1 })");
R("var log = []; const v = (x) => (log.push(x), x); const o = { a: v(1), b: v(2), c: { d: v(3) } }; return [log, o]");
R("return { a: 1, get b() { return this.a }, c: 3 }");
R("return { f() { return 1 }, g: function () {}, h: 2 }.f()");
R("return [{ a: class {} }.a.name, { 'b c': class {} }['b c'].name]");
R("return Object.getOwnPropertyDescriptor({ a: 1 }, 'a')");
R("const o = { constructor: 1, toString: 2, hasOwnProperty: 3 }; o.x = 4; delete o.constructor; return [Object.keys(o), typeof o.constructor]");
R("return { a: new Error('e').message, b: [...'xy'], c: new RegExp('a').source }");
R(`return Object.keys({ ${Array.from({ length: 30 }, (_, i) => `k${i}: ${i}`).join(", ")} }).length`);

// The realm keeps its own constructors when a program replaces the globals.
const probe = `return [
  Object.getPrototypeOf([]) === arrayPrototype, Object.getPrototypeOf({}) === objectPrototype,
  Object.getPrototypeOf({ a: 1 }) === objectPrototype, [1].map((x) => x + 1).length ]`;
const inspectLiterals = new Function("arrayPrototype", "objectPrototype", probe + tail);
const { Array: RealArray, Object: RealObject, TypeError: RealTypeError, RegExp: RealRegExp } = globalThis;
class Other {
  own = "other";
}
const makeError = new Function("const e = new TypeError('m'); return [e.own, e.message, new RegExp('a').own]" + tail);
const makeNamed = new Function("return [new Array(2).length, new Error('m').message, {} instanceof Object]" + tail);
console.log(makeError(), makeNamed());
(globalThis as any).Array = Other;
(globalThis as any).TypeError = Other;
(globalThis as any).RegExp = Other;
const replaced = [inspectLiterals(RealArray.prototype, RealObject.prototype), makeError(), makeNamed()];
globalThis.Array = RealArray;
globalThis.TypeError = RealTypeError;
globalThis.RegExp = RealRegExp;
console.log(JSON.stringify(replaced));

const context = vm.createContext({});
console.log(
  vm.runInContext("[[1] instanceof Array, { a: 1 } instanceof Object, Object.getPrototypeOf({ a: 1 }) === Object.prototype]" + tail, context),
);
// A setter on the prototype does not take the property of a literal.
console.log(
  vm.runInContext(`(() => {
    const caught = [];
    Object.defineProperty(Object.prototype, "trap", { configurable: true, set(value) { caught.push(value) } });
    const trap = 2, assigned = {};
    assigned.trap = 3;
    return [Object.keys({ trap: 1, other: 2 }), Object.keys({ trap }), Object.keys(assigned), caught].join("|");
  })()` + tail, context),
);
