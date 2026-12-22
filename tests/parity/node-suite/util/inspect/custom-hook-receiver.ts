import { inspect } from "node:util";

// An own hook runs with `this` = the inspected object.
console.log(inspect({ tag: 1, [inspect.custom]() { return String(this.tag); } }));

// A hook assigned on a prototype runs for its instances.
class D {}
(D.prototype as any)[inspect.custom] = () => "DH";
console.log(inspect(new D()));

// An inherited hook on a plain prototype sees the instance as `this`.
const base = { [inspect.custom]() { return "base:" + (this as any).n; } };
const child = Object.create(base);
child.n = 7;
console.log(inspect(child));

// Without a hook, `constructor` is never read, so its getter does not run.
let reads = 0;
console.log(inspect({ a: 1, get constructor() { reads++; return Object; } }), reads);

// The nearest hook wins: a class method over an ancestor's assigned hook,
// and an assigned prototype hook over an ancestor's class method.
class Base {}
class Sub extends Base { [inspect.custom]() { return "S"; } }
(Base.prototype as any)[inspect.custom] = () => "B";
console.log(inspect(new Sub()));
class Mid { [inspect.custom]() { return "M"; } }
class Leaf extends Mid {}
(Leaf.prototype as any)[inspect.custom] = () => "L";
console.log(inspect(new Leaf()));
