// An accessor the program defines over a builtin object's own property is
// that property from then on: a read of it calls the getter with the object
// as receiver (ECMA-262 10.1.8.1 OrdinaryGet steps 5-8), a store calls the
// setter (10.1.9.2 OrdinarySetWithOwnDescriptor step 7), and what either
// writes is seen by the code that reads it afterwards.
let hits = 0;
const seen: any[] = [];
class Box {
  v: any = 1;
  get(): any {
    return this.v;
  }
}
const b = new Box();
function show(...a: any[]) {
  console.log(...a, "|", hits, b.get() + 1, typeof b.v, seen.length);
}

// a getter over a function property of each non-callable builtin object
Object.defineProperty(Math, "sign", {
  get() { hits++; b.v = "math"; seen.push(1); return function (n: number) { return n + ":" + hits; }; },
  configurable: true,
});
const f: any = Math.sign;
show(typeof f, f(3));
show(Math.sign(4), (Math as any)["sign"](5));

Object.defineProperty(JSON, "stringify", {
  get() { hits++; b.v = "json"; seen.push(2); return (x: any) => "S" + x; },
  configurable: true,
});
show(JSON.stringify(3));

const realGet = Reflect.get;
Object.defineProperty(Reflect, "get", {
  get() { hits++; b.v = "reflect"; seen.push(3); return realGet; },
  configurable: true,
});
show(Reflect.get({ a: 1 }, "a"));

Object.defineProperty(Atomics, "load", {
  get() { hits++; b.v = "atomics"; seen.push(4); return () => 77; },
  configurable: true,
});
show(Atomics.load(new Int32Array(new SharedArrayBuffer(8)), 0));

Object.defineProperty(Intl, "NumberFormat", {
  get() { hits++; b.v = "intl"; seen.push(5); return class Z { format(n: number) { return "z" + n; } }; },
  configurable: true,
});
show(new Intl.NumberFormat("en").format(3));

// the other state a getter may change: a binding, a field, an array
let k: number | string = 1;
Object.defineProperty(Math, "trunc", { get() { k = "later"; return 7; }, configurable: true });
const t: any = Math.trunc;
show(t, k + 1, typeof k);
const o: any = { a: [1, 2, 3] };
Object.defineProperty(Math, "cbrt", { get() { o.a = null; return 1; }, configurable: true });
const c: any = Math.cbrt;
show(c, o.a === null, o.a?.length);
let arr = [1, 2, 3];
Object.defineProperty(Math, "log1p", { get() { arr = []; return 1; }, configurable: true });
const l: any = Math.log1p;
show(l, arr.length, arr[1]);

// read forms
Object.defineProperty(Math, "abs", { get() { hits++; b.v = "abs"; return 5; }, configurable: true });
const { abs } = Math as any;
const M: any = Math;
const viaHelper = ((m: any) => m.abs)(Math);
show(abs, M.abs, viaHelper, Reflect.get(Math, "abs"), "abs" in Math, typeof Math.abs);
const inherits: any = Object.create(Math);
show(inherits.abs);

// define forms
Object.defineProperties(Math, { floor: { get() { hits++; b.v = "floor"; return 6; }, configurable: true } });
show((Math as any).floor);
show(Reflect.defineProperty(Math, "ceil", { get() { hits++; b.v = "ceil"; return 7; }, configurable: true }), (Math as any).ceil);
for (const key of ["round", "sqrt"]) {
  Object.defineProperty(Math, key, { get() { hits++; b.v = key; return 8; }, configurable: true });
}
show((Math as any).round, (Math as any).sqrt);
function install(target: any, key: string) {
  Object.defineProperty(target, key, { get() { hits++; b.v = "installed"; return 9; }, configurable: true });
}
install(Math, "min");
show((Math as any).min);

// a setter, then a data redefinition and a delete
let store: any = 10;
Object.defineProperty(Math, "max", {
  get() { hits++; return store; },
  set(v: any) { hits++; b.v = "set:" + v; seen.push(v); store = v; },
  configurable: true,
});
(Math as any).max = 2;
show(store);
(Math as any).max += 1;
show(store);
Object.defineProperty(Math, "max", { value: 9, writable: true, configurable: true });
show((Math as any).max);
delete (Math as any).max;
show((Math as any).max);

// a setter over a global function and over a global the program adds
Object.defineProperty(globalThis, "parseInt", { set(v: any) { hits++; b.v = "g:" + v; }, configurable: true });
(globalThis as any).parseInt = 1;
show(typeof (globalThis as any).parseInt);
Object.defineProperty(globalThis, "ownGlobal", { set(v: any) { hits++; b.v = "n:" + v; }, configurable: true });
(globalThis as any).ownGlobal = 2;
show("own");
