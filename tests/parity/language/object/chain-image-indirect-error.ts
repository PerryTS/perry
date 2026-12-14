// CHAINIMG: a declared-layout family born indirectly: the runtime throws its own
// TypeError, whose prototype's parent is this family's prototype; the family's
// name is never written in the source.
let caught: any;
try { (null as any).x; } catch (e) { caught = e; }
const tp: any = Object.getPrototypeOf(caught);
const ep: any = Object.getPrototypeOf(tp);
console.log(caught.name, tp.name, ep.name, JSON.stringify(ep.message));
console.log(Object.getOwnPropertyNames(ep).sort().join(","), Object.getPrototypeOf(ep) === Object.prototype);
console.log(ep.toString.call({ name: "N", message: "m" }), String(caught).startsWith("TypeError"));
const d = Object.getOwnPropertyDescriptor(ep, "name")!;
console.log(d.writable, d.enumerable, d.configurable, typeof ep.constructor);
