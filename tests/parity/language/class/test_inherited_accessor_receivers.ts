const left = Symbol("same");
const right = Symbol("same");
const proto: any = {};
Object.defineProperty(proto, left, {
  get() { return this.n; },
  set(v) { this.n = v + 1; }
});
Object.defineProperty(proto, right, {
  get() { return 2 * this.n; },
  set(v) { this.n = 3 * v; }
});
const child = Object.create(Object.create(proto));
child.n = 5;
for (const k of [left, right, left]) {
  console.log(child[k], child[k] = 4, child[left], child[right], Object.hasOwn(child, k));
}

let writes = 0;
class Parent {
  get x(): number { return writes; }
  set x(n: number) { writes += n; }
}
class Child extends Parent {}
function update(o: any) {
  "use strict";
  console.log(o.x = 7, o.x, Object.hasOwn(o, "x"));
}
update(Object.freeze(new Child()));
update(Object.preventExtensions(new Child()));

let calls = 0;
const source: any = {};
const view = Object.create(Object.create(source));
view.n = 8;
function read(o: any) { return o.x; }
Object.defineProperty(source, "x", {
  configurable: true,
  get() {
    calls++;
    Object.defineProperty(source, "x", {
      configurable: true,
      get() { calls++; return this.n + 1; }
    });
    const nested = read(this);
    throw nested;
  }
});
try { read(view); } catch (e) { console.log("caught", e, calls); }
console.log(read(view), calls);
