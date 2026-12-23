// showHidden lists the accessors an instance inherits from user-class prototypes.
import { inspect } from "node:util";
class Base { get b() { return 0; } baseM() {} }
class Inst extends Base { x = 1; get g() { return 2; } set s(v: number) {} get gs() { return 1; } set gs(v: number) {} m() {} }
const i = new Inst();
console.log(inspect(i, { showHidden: true }));
console.log("%o", i);
console.log(inspect({ i }, { showHidden: true }));
console.log(inspect(i));
console.log(inspect(Inst.prototype, { showHidden: true }));
console.log(inspect(new Base(), { showHidden: true }));
class Deep extends Inst { get d() { return 1; } }
class Deeper extends Deep { get e() { return 1; } }
console.log(inspect(new Deeper(), { showHidden: true }));
