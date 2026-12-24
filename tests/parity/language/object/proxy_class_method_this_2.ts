// Regression tests for #6699 (pi TUI wall #13 / gate 3): a class method invoked through a `Proxy`
// must run with `this === proxy`, so the method body's `this.field` reads/writes route back through
// the proxy's traps — exactly as node does.
class Counter {
  count;
  constructor() { this.count = 0; }
  bump(): number { this.count = this.count + 1; return this.count; }
  value(): number { return this.count; }
}
const KEY = Symbol.for("pi:counter");
(globalThis as any)[KEY] = new Counter();
const counter: any = new Proxy({}, {
  get(_t, prop) { return (globalThis as any)[KEY][prop]; },
  set(_t, prop, value) { (globalThis as any)[KEY][prop] = value; return true; },
});
console.log("bump:", counter.bump(), counter.bump(), counter.bump());
console.log("value:", counter.value());
