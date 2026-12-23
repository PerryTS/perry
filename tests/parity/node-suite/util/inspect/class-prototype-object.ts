import { inspect } from "node:util";

// `C.prototype` is named after the constructor it is an instance of: none
// for a base class, the parent for a subclass.
class D {}
class E { m() {} }
class S extends D {}
console.log(inspect(D.prototype), inspect(E.prototype), inspect(S.prototype));
console.log(inspect(new S()), inspect(new D()));

// Class methods with symbol keys are non-enumerable: hidden unless showHidden.
const s = Symbol("s");
class Hooked { [inspect.custom]() { return "H"; } [s]() { return 1; } }
console.log(inspect(Hooked.prototype));
const o: any = { [s]: 2 };
Object.defineProperty(o, Symbol("hid"), { value: 3, enumerable: false });
console.log(inspect(o), inspect(o, { showHidden: true }));
