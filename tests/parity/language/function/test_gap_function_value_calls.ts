// Calls of function VALUES: a field holding an arrow or a function, an own
// literal method, a class method, an imported function, a callback
// parameter and an array element `fs[i](x)`, whose `this` is the array.
// Every kind of value a call can meet goes through the same sites: a plain
// body, a bound function, rest / `arguments` / default parameters, a native
// function, a getter's function, a Proxy, a hole, an index out of range, a
// non-function element and receivers that are no ordinary Array.
import { imported, importedArrow, importedRest } from "./fixtures/value_calls/lib.ts";

function log(label: string, v: any) {
  console.log(label + ": " + String(v));
}
function err(label: string, f: () => any) {
  try {
    log(label, f());
  } catch (e: any) {
    console.log(label + ": " + e.constructor.name + ": " + e.message);
  }
}

// --- field arrow, field function (this), own literal method, class method
class Holder {
  tag = "H";
  h = (i: number) => this.tag + i;
  f: any = function (this: any, i: number) {
    return (this === undefined ? "undef" : this.tag) + "f" + i;
  };
  m(i: number) {
    return this.tag + "m" + i;
  }
}
const ho = new Holder();
const lit: any = {
  tag: "L",
  m(i: number) {
    return this.tag + "lit" + i;
  },
  f: function (i: number) {
    return this.tag + "litf" + i;
  },
};
let acc = "";
for (let i = 0; i < 3; i++) {
  acc += ho.h(i) + "," + ho.f(i) + "," + ho.m(i) + "," + lit.m(i) + "," + lit.f(i) + ";";
}
log("fields", acc);
// A field deleted at its slot: the read falls to the prototype.
const proto: any = {
  g(i: number) {
    return "proto" + i;
  },
};
const own: any = Object.create(proto);
own.g = (i: number) => "own" + i;
log("own", own.g(1));
delete own.g;
log("deleted", own.g(2));
own.g = 5;
err("own-number", () => own.g(3));

// --- imported values and plain calls of a value
const values: any[] = [imported, importedArrow, importedRest];
for (let i = 0; i < 3; i++) {
  const v = values[i];
  log("imported" + i, v(i));
}

function callWith(cb: (x: number) => any, x: number) {
  return cb(x);
}
log("callback", callWith((x) => x * 2, 21));
log("callback-fn", callWith(function (x: number) { return x + 1; }, 1));

const plain: any[] = [
  (a: number, b: number) => "two" + a + "," + b,
  function (this: any, a: number) { return "this:" + typeof this + a; },
  function (...xs: any[]) { return "rest:" + xs.length; },
  function () { return "args:" + arguments.length; },
  function (a: number, b = 7) { return "def:" + a + "," + b; },
  Math.max,
  function (a: number, b: number, c: number) { return "missing:" + a + b + c; },
];
for (let i = 0; i < plain.length; i++) {
  const p = plain[i];
  log("plain" + i, p(1, 2));
}
const bound = function (this: any, x: number) { return this.k + x; }.bind({ k: 10 });
log("bound", bound(5));
const notFn: any = 42;
err("not-fn", () => notFn(1));
const undef: any = undefined;
err("undef", () => undef(1));

// --- array elements fs[i](x): this is the array
const fs: any[] = [
  (x: number) => "arrow" + x,
  function (this: any, x: number) { return "len" + this.length + ":" + x; },
  function (this: any, ...xs: any[]) { return "rest" + this.length + ":" + xs.length; },
  function (this: any) { return "args" + arguments.length + ":" + (this === fs); },
  function (this: any, x: number, y = 3) { return "def" + x + y; },
];
let out = "";
for (let i = 0; i < 10; i++) {
  out += fs[i % fs.length](i) + ";";
}
log("elements", out);
fs.tag = "T";
const withThis: any[] = [function (this: any, x: number) { return this.tag + x + (this === withThis); }];
(withThis as any).tag = "W";
log("this-array", withThis[0](1));
const bnd: any[] = [function (this: any, x: number) { return this.k + x; }.bind({ k: 1 })];
log("bound-element", bnd[0](2));
const nat: any[] = [Math.max, Math.min];
log("native-element", nat[0](3, 9) + "," + nat[1](3, 9));
nat.push(Array.prototype.indexOf);
log("native-this", nat[2](Math.min) + "," + nat[2](Math.abs));

// a hole, out of range, a non-function element
const holes: any[] = [(x: number) => "h" + x, , (x: number) => "h2" + x];
log("hole0", holes[0](1));
err("hole1", () => holes[1](1));
log("hole2", holes[2](1));
let idx = 7;
err("out-of-range", () => holes[idx](1));
idx = -1;
err("negative", () => holes[idx](1));
const mixed: any[] = [1, "s", null, {}, (x: number) => x];
for (let i = 0; i < mixed.length; i++) {
  err("mixed" + i, () => mixed[i](i));
}
err("fraction", () => mixed[1.5](1));
log("string-key", mixed["4"](8));

// a getter produces the element; a Proxy-wrapped function; a sparse array
const getterArr: any[] = [];
let gets = 0;
Object.defineProperty(getterArr, 0, {
  get() {
    gets++;
    return (x: number) => "got" + x;
  },
});
log("getter", getterArr[0](1) + " gets=" + gets);
const prox = new Proxy(function (x: number) { return "target" + x; }, {
  apply(t: any, thisArg: any, args: any[]) {
    return "proxied:" + (Array.isArray(thisArg) ? "array" : typeof thisArg) + ":" + t(...args);
  },
});
const proxArr: any[] = [prox];
log("proxy-element", proxArr[0](4));
log("proxy-value", prox(5));
const sparse: any[] = [];
sparse[1000] = (x: number) => "sparse" + x;
sparse[0] = (x: number) => "first" + x;
log("sparse", sparse[0](1) + "," + sparse[1000](2));
err("sparse-hole", () => sparse[500](3));

// a typed array receiver, a string receiver, an arguments object
const ta = new Float64Array([1, 2, 3]);
err("typed", () => (ta as any)[0](1));
const s = "abc";
err("string", () => (s as any)[0]());
function viaArguments(..._xs: any[]) {
  return (arguments as any)[0](9);
}
log("arguments", viaArguments((x: number) => "argfn" + x));

// a class instance that is an Array
class MyArr extends Array<any> {}
const ma = new MyArr();
ma.push(function (this: any, x: number) { return "sub" + (this instanceof MyArr) + x; });
log("subclass", ma[0](3));
// the element replaced inside the call sequence
const swap: any[] = [
  function (this: any) {
    this[0] = () => "second";
    return "first";
  },
];
log("swap", swap[0]() + "," + swap[0]());
// a frozen array
const frozen = Object.freeze([(x: number) => "frozen" + x]);
log("frozen", (frozen as any)[0](1));
