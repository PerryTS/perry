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
