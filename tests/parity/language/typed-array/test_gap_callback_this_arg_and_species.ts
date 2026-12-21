// Callback `this` and TypedArraySpeciesCreate for the %TypedArray%.prototype
// and Array.prototype callback methods.
//
// thisArg (23.1.3.* / 23.2.3.*): every callback method that takes a thisArg
// calls the callback with it as `this`, on every call path: a direct method
// call, .call, .apply, Reflect.apply, a method taken as a value, and a bound
// function. The %TypedArray% value-path thunks kept only the callback and
// dropped thisArg; reduce / reduceRight take none.
//
// Species (23.2.4.1): map / filter on a typed array whose static type is lost
// build the receiver's kind through SpeciesConstructor, honouring an own or
// inherited constructor[Symbol.species].
//
// This file is a module (strict); the sloppy half, where a primitive or
// nullish thisArg is boxed / replaced by globalThis, is
// test_gap_callback_this_arg_sloppy.cjs.

const KINDS: [string, () => any][] = [
  ["Int8Array", () => new Int8Array([1, 2, 3])],
  ["Uint8Array", () => new Uint8Array([1, 2, 3])],
  ["Uint8ClampedArray", () => new Uint8ClampedArray([1, 2, 3])],
  ["Int16Array", () => new Int16Array([1, 2, 3])],
  ["Uint16Array", () => new Uint16Array([1, 2, 3])],
  ["Int32Array", () => new Int32Array([1, 2, 3])],
  ["Uint32Array", () => new Uint32Array([1, 2, 3])],
  ["Float32Array", () => new Float32Array([1, 2, 3])],
  ["Float64Array", () => new Float64Array([1, 2, 3])],
  ["BigInt64Array", () => new BigInt64Array([1n, 2n, 3n])],
  ["Array", () => [1, 2, 3]],
];
const METHODS = ["every", "some", "find", "findIndex", "findLast", "findLastIndex", "forEach", "map", "filter", "flatMap"];

function desc(t: any): string {
  if (t === undefined) return "undefined";
  if (t === null) return "null";
  if (t === globalThis) return "global";
  if (typeof t !== "object" && typeof t !== "function") return typeof t + ":" + String(t);
  if (t instanceof Number) return "Number(" + t.valueOf() + ")";
  if (t instanceof String) return "String(" + t.valueOf() + ")";
  if (t instanceof Boolean) return "Boolean(" + t.valueOf() + ")";
  if ("k" in t) return "obj" + t.k;
  return "object";
}

function shape(r: any): string {
  if (r === undefined) return "undefined";
  if (typeof r !== "object" || r === null) return typeof r + ":" + String(r);
  const tag = Object.prototype.toString.call(r).slice(8, -1);
  return tag + "[" + Array.prototype.join.call(r, ",") + "]";
}

// The callback records its `this`; its answer depends on `this.k` so a lost
// thisArg also changes the method's result.
function makeCb(strict: boolean, seen: string[]) {
  if (strict) {
    return function (this: any, x: any) {
      "use strict";
      seen.push(desc(this));
      const k = this != null && typeof this === "object" && "k" in this ? this.k : 0;
      return Number(x) + k > 2 ? Number(x) + k : 0;
    };
  }
  return function (this: any, x: any) {
    seen.push(desc(this));
    const k = this != null && typeof this === "object" && "k" in this ? this.k : 0;
    return Number(x) + k > 2 ? Number(x) + k : 0;
  };
}

function protoOf(kind: string): any {
  return kind === "Array" ? Array.prototype : Object.getPrototypeOf(Uint8Array.prototype);
}

const FORMS: Record<string, (recv: any, m: string, cb: any, t: any) => any> = {
  direct: (recv: any, m: string, cb: any, t: any) => recv[m](cb, t),
  call: (recv: any, m: string, cb: any, t: any) => protoOf(Array.isArray(recv) ? "Array" : "ta")[m].call(recv, cb, t),
  apply: (recv: any, m: string, cb: any, t: any) => protoOf(Array.isArray(recv) ? "Array" : "ta")[m].apply(recv, [cb, t]),
  reflect: (recv: any, m: string, cb: any, t: any) => Reflect.apply(recv[m], recv, [cb, t]),
  value: (recv: any, m: string, cb: any, t: any) => {
    const fn = recv[m];
    const holder = { fn };
    return holder.fn.call(recv, cb, t);
  },
  bound: (recv: any, m: string, cb: any, t: any) => recv[m].bind(recv)(cb, t),
  boundArgs: (recv: any, m: string, cb: any, t: any) => recv[m].bind(recv, cb, t)(),
};

function run(m: string, kindName: string, make: () => any, form: string, strict: boolean, thisArg: any): string {
  const recv = make();
  if (typeof recv[m] !== "function") return "-";
  const seen: string[] = [];
  let r: any;
  try {
    r = FORMS[form](recv, m, makeCb(strict, seen), thisArg);
  } catch (e) {
    return "throw:" + (e && e.constructor && e.constructor.name);
  }
  if (m === "flatMap" && Array.isArray(r)) r = r.map((v: any) => v);
  return shape(r) + " this=" + Array.from(new Set(seen)).join("|");
}

function grid(strict: boolean) {
  const mode = strict ? "strict" : "sloppy";
  for (const m of METHODS) {
    for (const [kindName, make] of KINDS) {
      if (m === "flatMap" && kindName !== "Array") continue;
      const byForm: string[] = [];
      let first: string | undefined;
      let same = true;
      for (const form of Object.keys(FORMS)) {
        const out = run(m, kindName, make, form, strict, { k: 1 });
        byForm.push(form + "=" + out);
        if (first === undefined) first = out;
        else if (out !== first) same = false;
      }
      console.log(mode, m, kindName, same ? "all=" + first : byForm.join(" ; "));
    }
  }
  // thisArg values: undefined, null, primitives, absent.
  const THIS_ARGS: [string, any][] = [["undef", undefined], ["null", null], ["num", 5], ["str", "s"], ["bool", true]];
  for (const m of ["forEach", "map", "filter", "every", "some", "find", "findIndex", "findLast", "findLastIndex"]) {
    for (const [kindName, make] of [KINDS[1], KINDS[6], KINDS[8], KINDS[10]]) {
      const row: string[] = [];
      for (const [tn, tv] of THIS_ARGS) {
        row.push(tn + ":" + run(m, kindName, make, "direct", strict, tv) + " / " + run(m, kindName, make, "call", strict, tv));
      }
      const seen: string[] = [];
      const recv = make();
      try {
        recv[m](makeCb(strict, seen));
        row.push("absent:" + Array.from(new Set(seen)).join("|"));
      } catch (e) {
        row.push("absent:throw");
      }
      console.log(mode, "thisArg", m, kindName, row.join(" ; "));
    }
  }
  // reduce / reduceRight take no thisArg: the callback's this is undefined.
  for (const m of ["reduce", "reduceRight"]) {
    for (const [kindName, make] of [KINDS[1], KINDS[8], KINDS[10]]) {
      const seen: string[] = [];
      const cb = strict
        ? function (this: any, a: any, x: any) { "use strict"; seen.push(desc(this)); return Number(a) + Number(x); }
        : function (this: any, a: any, x: any) { seen.push(desc(this)); return Number(a) + Number(x); };
      const recv = make();
      const r1 = recv[m](cb, 0);
      const r2 = protoOf(kindName === "Array" ? "Array" : "ta")[m].call(recv, cb, 0);
      console.log(mode, m, kindName, r1, r2, Array.from(new Set(seen)).join("|"));
    }
  }
}

// TypedArraySpeciesCreate (23.2.4.1): map / filter on a typed array held as
// `any` build the receiver's own kind, through SpeciesConstructor.
function speciesChecks() {
  for (const [kindName, make] of KINDS) {
    if (kindName === "Array") continue;
    const a: any = make();
    const big = kindName === "BigInt64Array";
    const mapped = a.map((x: any) => (big ? x * 2n : x * 2));
    const kept = a.filter((x: any) => (big ? x > 1n : x > 1));
    const viaCall = (Object.getPrototypeOf(Uint8Array.prototype) as any).map.call(a, (x: any) => x);
    console.log("species", kindName, shape(mapped), shape(kept), shape(viaCall));
  }
  // A subclass with its own @@species.
  class Sub extends Float64Array {
    static get [Symbol.species]() {
      return Int16Array;
    }
  }
  const s: any = new Sub([1.5, 2, 3]);
  console.log("species sub", shape(s.map((x: number) => x * 2)), shape(s.filter((x: number) => x > 1)));
  class Keep extends Uint32Array {}
  const k: any = new Keep([4, 5]);
  const km = k.map((x: number) => x + 1);
  console.log("species keep", shape(km), km instanceof Keep, km.constructor === Keep);
  // An own `constructor` whose @@species is another kind, on every kind.
  for (const [kindName, make] of KINDS) {
    if (kindName === "Array" || kindName === "BigInt64Array") continue;
    const a: any = make();
    Object.defineProperty(a, "constructor", { value: { [Symbol.species]: Float32Array } });
    console.log("species own", kindName, shape(a.map((x: number) => x / 2)), shape(a.filter((x: number) => x !== 2)));
  }
  // A species constructor that observes the requested length.
  const lens: number[] = [];
  class Spy extends Int32Array {
    constructor(n: any) {
      super(n);
      lens.push(typeof n === "number" ? n : -1);
    }
  }
  const sp: any = new Uint16Array([1, 2, 3, 4]);
  sp.constructor = { [Symbol.species]: Spy };
  const sm = sp.map((x: number) => x * 3);
  const sf = sp.filter((x: number) => x % 2 === 0);
  console.log("species spy", shape(sm), shape(sf), sm instanceof Spy, sf instanceof Spy, lens.join(","));
  // A species that is not a constructor throws a TypeError.
  const bad: any = new Uint8Array([1]);
  bad.constructor = { [Symbol.species]: 5 };
  try {
    bad.map((x: number) => x);
    console.log("species bad: no throw");
  } catch (e: any) {
    console.log("species bad", e.constructor.name);
  }
  // Array: an Array subclass keeps its species.
  class MyArr extends Array {}
  const ma: any = MyArr.from([1, 2, 3]);
  console.log("species array", ma.map((x: number) => x).constructor === MyArr, ma.filter(() => true) instanceof MyArr);
}

// Named method calls `recv.m(cb, thisArg)` on receivers whose static type the
// compiler sees: a typed binding, an `any` binding, an object field, an
// optional call, and unions. The callback reads `this.k`, so a dropped
// thisArg changes the answer; map / filter print the result kind.
const K = { k: 1 };
function pick(this: any, x: any): boolean {
  return Number(x) + (this && this.k ? this.k : 0) > 2;
}
function plus(this: any, x: any): number {
  return Number(x) + (this && this.k ? this.k : 0);
}
function counter(): { n: number; cb: (this: any) => void } {
  const c = { n: 0, cb(this: any) {} };
  c.cb = function (this: any) {
    if (this === K) c.n++;
  };
  return c;
}
function report(label: string, recv: any, r: any[]) {
  console.log("named", label, r.map((v) => (typeof v === "object" && v !== null ? shape(v) : String(v))).join(" "));
}
function namedChecks() {
  {
    const r_local = new Int8Array([1, 2, 3]);
    const c = counter();
    r_local.forEach(c.cb, K);
    report("Int8Array local", 0, [r_local.map(plus, K), r_local.filter(pick, K), r_local.find(pick, K), r_local.findIndex(pick, K), r_local.findLast(pick, K), r_local.findLastIndex(pick, K), r_local.some(pick, K), r_local.every(pick, K), c.n]);
  }
  {
    const r_any: any = new Int8Array([1, 2, 3]);
    const c = counter();
    r_any.forEach(c.cb, K);
    report("Int8Array any", 0, [r_any.map(plus, K), r_any.filter(pick, K), r_any.find(pick, K), r_any.findIndex(pick, K), r_any.findLast(pick, K), r_any.findLastIndex(pick, K), r_any.some(pick, K), r_any.every(pick, K), c.n]);
  }
  {
    const r_field = { inner: new Int8Array([1, 2, 3]) };
    const c = counter();
    r_field.inner.forEach(c.cb, K);
    report("Int8Array field", 0, [r_field.inner.map(plus, K), r_field.inner.filter(pick, K), r_field.inner.find(pick, K), r_field.inner.findIndex(pick, K), r_field.inner.findLast(pick, K), r_field.inner.findLastIndex(pick, K), r_field.inner.some(pick, K), r_field.inner.every(pick, K), c.n]);
  }
  {
    const r_optional: Int8Array | undefined = new Int8Array([1, 2, 3]) as Int8Array | undefined;
    const c = counter();
    r_optional?.forEach(c.cb, K);
    report("Int8Array optional", 0, [r_optional?.map(plus, K), r_optional?.filter(pick, K), r_optional?.find(pick, K), r_optional?.findIndex(pick, K), r_optional?.findLast(pick, K), r_optional?.findLastIndex(pick, K), r_optional?.some(pick, K), r_optional?.every(pick, K), c.n]);
  }
  {
    const r_local = new Uint8Array([1, 2, 3]);
    const c = counter();
    r_local.forEach(c.cb, K);
    report("Uint8Array local", 0, [r_local.map(plus, K), r_local.filter(pick, K), r_local.find(pick, K), r_local.findIndex(pick, K), r_local.findLast(pick, K), r_local.findLastIndex(pick, K), r_local.some(pick, K), r_local.every(pick, K), c.n]);
  }
  {
    const r_any: any = new Uint8Array([1, 2, 3]);
    const c = counter();
    r_any.forEach(c.cb, K);
    report("Uint8Array any", 0, [r_any.map(plus, K), r_any.filter(pick, K), r_any.find(pick, K), r_any.findIndex(pick, K), r_any.findLast(pick, K), r_any.findLastIndex(pick, K), r_any.some(pick, K), r_any.every(pick, K), c.n]);
  }
  {
    const r_field = { inner: new Uint8Array([1, 2, 3]) };
    const c = counter();
    r_field.inner.forEach(c.cb, K);
    report("Uint8Array field", 0, [r_field.inner.map(plus, K), r_field.inner.filter(pick, K), r_field.inner.find(pick, K), r_field.inner.findIndex(pick, K), r_field.inner.findLast(pick, K), r_field.inner.findLastIndex(pick, K), r_field.inner.some(pick, K), r_field.inner.every(pick, K), c.n]);
  }
  {
    const r_optional: Uint8Array | undefined = new Uint8Array([1, 2, 3]) as Uint8Array | undefined;
    const c = counter();
    r_optional?.forEach(c.cb, K);
    report("Uint8Array optional", 0, [r_optional?.map(plus, K), r_optional?.filter(pick, K), r_optional?.find(pick, K), r_optional?.findIndex(pick, K), r_optional?.findLast(pick, K), r_optional?.findLastIndex(pick, K), r_optional?.some(pick, K), r_optional?.every(pick, K), c.n]);
  }
  {
    const r_local = new Uint8ClampedArray([1, 2, 3]);
    const c = counter();
    r_local.forEach(c.cb, K);
    report("Uint8ClampedArray local", 0, [r_local.map(plus, K), r_local.filter(pick, K), r_local.find(pick, K), r_local.findIndex(pick, K), r_local.findLast(pick, K), r_local.findLastIndex(pick, K), r_local.some(pick, K), r_local.every(pick, K), c.n]);
  }
  {
    const r_any: any = new Uint8ClampedArray([1, 2, 3]);
    const c = counter();
    r_any.forEach(c.cb, K);
    report("Uint8ClampedArray any", 0, [r_any.map(plus, K), r_any.filter(pick, K), r_any.find(pick, K), r_any.findIndex(pick, K), r_any.findLast(pick, K), r_any.findLastIndex(pick, K), r_any.some(pick, K), r_any.every(pick, K), c.n]);
  }
  {
    const r_field = { inner: new Uint8ClampedArray([1, 2, 3]) };
    const c = counter();
    r_field.inner.forEach(c.cb, K);
    report("Uint8ClampedArray field", 0, [r_field.inner.map(plus, K), r_field.inner.filter(pick, K), r_field.inner.find(pick, K), r_field.inner.findIndex(pick, K), r_field.inner.findLast(pick, K), r_field.inner.findLastIndex(pick, K), r_field.inner.some(pick, K), r_field.inner.every(pick, K), c.n]);
  }
  {
    const r_optional: Uint8ClampedArray | undefined = new Uint8ClampedArray([1, 2, 3]) as Uint8ClampedArray | undefined;
    const c = counter();
    r_optional?.forEach(c.cb, K);
    report("Uint8ClampedArray optional", 0, [r_optional?.map(plus, K), r_optional?.filter(pick, K), r_optional?.find(pick, K), r_optional?.findIndex(pick, K), r_optional?.findLast(pick, K), r_optional?.findLastIndex(pick, K), r_optional?.some(pick, K), r_optional?.every(pick, K), c.n]);
  }
  {
    const r_local = new Int16Array([1, 2, 3]);
    const c = counter();
    r_local.forEach(c.cb, K);
    report("Int16Array local", 0, [r_local.map(plus, K), r_local.filter(pick, K), r_local.find(pick, K), r_local.findIndex(pick, K), r_local.findLast(pick, K), r_local.findLastIndex(pick, K), r_local.some(pick, K), r_local.every(pick, K), c.n]);
  }
  {
    const r_any: any = new Int16Array([1, 2, 3]);
    const c = counter();
    r_any.forEach(c.cb, K);
    report("Int16Array any", 0, [r_any.map(plus, K), r_any.filter(pick, K), r_any.find(pick, K), r_any.findIndex(pick, K), r_any.findLast(pick, K), r_any.findLastIndex(pick, K), r_any.some(pick, K), r_any.every(pick, K), c.n]);
  }
  {
    const r_field = { inner: new Int16Array([1, 2, 3]) };
    const c = counter();
    r_field.inner.forEach(c.cb, K);
    report("Int16Array field", 0, [r_field.inner.map(plus, K), r_field.inner.filter(pick, K), r_field.inner.find(pick, K), r_field.inner.findIndex(pick, K), r_field.inner.findLast(pick, K), r_field.inner.findLastIndex(pick, K), r_field.inner.some(pick, K), r_field.inner.every(pick, K), c.n]);
  }
  {
    const r_optional: Int16Array | undefined = new Int16Array([1, 2, 3]) as Int16Array | undefined;
    const c = counter();
    r_optional?.forEach(c.cb, K);
    report("Int16Array optional", 0, [r_optional?.map(plus, K), r_optional?.filter(pick, K), r_optional?.find(pick, K), r_optional?.findIndex(pick, K), r_optional?.findLast(pick, K), r_optional?.findLastIndex(pick, K), r_optional?.some(pick, K), r_optional?.every(pick, K), c.n]);
  }
  {
    const r_local = new Uint16Array([1, 2, 3]);
    const c = counter();
    r_local.forEach(c.cb, K);
    report("Uint16Array local", 0, [r_local.map(plus, K), r_local.filter(pick, K), r_local.find(pick, K), r_local.findIndex(pick, K), r_local.findLast(pick, K), r_local.findLastIndex(pick, K), r_local.some(pick, K), r_local.every(pick, K), c.n]);
  }
  {
    const r_any: any = new Uint16Array([1, 2, 3]);
    const c = counter();
    r_any.forEach(c.cb, K);
    report("Uint16Array any", 0, [r_any.map(plus, K), r_any.filter(pick, K), r_any.find(pick, K), r_any.findIndex(pick, K), r_any.findLast(pick, K), r_any.findLastIndex(pick, K), r_any.some(pick, K), r_any.every(pick, K), c.n]);
  }
  {
    const r_field = { inner: new Uint16Array([1, 2, 3]) };
    const c = counter();
    r_field.inner.forEach(c.cb, K);
    report("Uint16Array field", 0, [r_field.inner.map(plus, K), r_field.inner.filter(pick, K), r_field.inner.find(pick, K), r_field.inner.findIndex(pick, K), r_field.inner.findLast(pick, K), r_field.inner.findLastIndex(pick, K), r_field.inner.some(pick, K), r_field.inner.every(pick, K), c.n]);
  }
  {
    const r_optional: Uint16Array | undefined = new Uint16Array([1, 2, 3]) as Uint16Array | undefined;
    const c = counter();
    r_optional?.forEach(c.cb, K);
    report("Uint16Array optional", 0, [r_optional?.map(plus, K), r_optional?.filter(pick, K), r_optional?.find(pick, K), r_optional?.findIndex(pick, K), r_optional?.findLast(pick, K), r_optional?.findLastIndex(pick, K), r_optional?.some(pick, K), r_optional?.every(pick, K), c.n]);
  }
  {
    const r_local = new Int32Array([1, 2, 3]);
    const c = counter();
    r_local.forEach(c.cb, K);
    report("Int32Array local", 0, [r_local.map(plus, K), r_local.filter(pick, K), r_local.find(pick, K), r_local.findIndex(pick, K), r_local.findLast(pick, K), r_local.findLastIndex(pick, K), r_local.some(pick, K), r_local.every(pick, K), c.n]);
  }
  {
    const r_any: any = new Int32Array([1, 2, 3]);
    const c = counter();
    r_any.forEach(c.cb, K);
    report("Int32Array any", 0, [r_any.map(plus, K), r_any.filter(pick, K), r_any.find(pick, K), r_any.findIndex(pick, K), r_any.findLast(pick, K), r_any.findLastIndex(pick, K), r_any.some(pick, K), r_any.every(pick, K), c.n]);
  }
  {
    const r_field = { inner: new Int32Array([1, 2, 3]) };
    const c = counter();
    r_field.inner.forEach(c.cb, K);
    report("Int32Array field", 0, [r_field.inner.map(plus, K), r_field.inner.filter(pick, K), r_field.inner.find(pick, K), r_field.inner.findIndex(pick, K), r_field.inner.findLast(pick, K), r_field.inner.findLastIndex(pick, K), r_field.inner.some(pick, K), r_field.inner.every(pick, K), c.n]);
  }
  {
    const r_optional: Int32Array | undefined = new Int32Array([1, 2, 3]) as Int32Array | undefined;
    const c = counter();
    r_optional?.forEach(c.cb, K);
    report("Int32Array optional", 0, [r_optional?.map(plus, K), r_optional?.filter(pick, K), r_optional?.find(pick, K), r_optional?.findIndex(pick, K), r_optional?.findLast(pick, K), r_optional?.findLastIndex(pick, K), r_optional?.some(pick, K), r_optional?.every(pick, K), c.n]);
  }
  {
    const r_local = new Uint32Array([1, 2, 3]);
    const c = counter();
    r_local.forEach(c.cb, K);
    report("Uint32Array local", 0, [r_local.map(plus, K), r_local.filter(pick, K), r_local.find(pick, K), r_local.findIndex(pick, K), r_local.findLast(pick, K), r_local.findLastIndex(pick, K), r_local.some(pick, K), r_local.every(pick, K), c.n]);
  }
  {
    const r_any: any = new Uint32Array([1, 2, 3]);
    const c = counter();
    r_any.forEach(c.cb, K);
    report("Uint32Array any", 0, [r_any.map(plus, K), r_any.filter(pick, K), r_any.find(pick, K), r_any.findIndex(pick, K), r_any.findLast(pick, K), r_any.findLastIndex(pick, K), r_any.some(pick, K), r_any.every(pick, K), c.n]);
  }
  {
    const r_field = { inner: new Uint32Array([1, 2, 3]) };
    const c = counter();
    r_field.inner.forEach(c.cb, K);
    report("Uint32Array field", 0, [r_field.inner.map(plus, K), r_field.inner.filter(pick, K), r_field.inner.find(pick, K), r_field.inner.findIndex(pick, K), r_field.inner.findLast(pick, K), r_field.inner.findLastIndex(pick, K), r_field.inner.some(pick, K), r_field.inner.every(pick, K), c.n]);
  }
  {
    const r_optional: Uint32Array | undefined = new Uint32Array([1, 2, 3]) as Uint32Array | undefined;
    const c = counter();
    r_optional?.forEach(c.cb, K);
    report("Uint32Array optional", 0, [r_optional?.map(plus, K), r_optional?.filter(pick, K), r_optional?.find(pick, K), r_optional?.findIndex(pick, K), r_optional?.findLast(pick, K), r_optional?.findLastIndex(pick, K), r_optional?.some(pick, K), r_optional?.every(pick, K), c.n]);
  }
  {
    const r_local = new Float32Array([1, 2, 3]);
    const c = counter();
    r_local.forEach(c.cb, K);
    report("Float32Array local", 0, [r_local.map(plus, K), r_local.filter(pick, K), r_local.find(pick, K), r_local.findIndex(pick, K), r_local.findLast(pick, K), r_local.findLastIndex(pick, K), r_local.some(pick, K), r_local.every(pick, K), c.n]);
  }
  {
    const r_any: any = new Float32Array([1, 2, 3]);
    const c = counter();
    r_any.forEach(c.cb, K);
    report("Float32Array any", 0, [r_any.map(plus, K), r_any.filter(pick, K), r_any.find(pick, K), r_any.findIndex(pick, K), r_any.findLast(pick, K), r_any.findLastIndex(pick, K), r_any.some(pick, K), r_any.every(pick, K), c.n]);
  }
  {
    const r_field = { inner: new Float32Array([1, 2, 3]) };
    const c = counter();
    r_field.inner.forEach(c.cb, K);
    report("Float32Array field", 0, [r_field.inner.map(plus, K), r_field.inner.filter(pick, K), r_field.inner.find(pick, K), r_field.inner.findIndex(pick, K), r_field.inner.findLast(pick, K), r_field.inner.findLastIndex(pick, K), r_field.inner.some(pick, K), r_field.inner.every(pick, K), c.n]);
  }
  {
    const r_optional: Float32Array | undefined = new Float32Array([1, 2, 3]) as Float32Array | undefined;
    const c = counter();
    r_optional?.forEach(c.cb, K);
    report("Float32Array optional", 0, [r_optional?.map(plus, K), r_optional?.filter(pick, K), r_optional?.find(pick, K), r_optional?.findIndex(pick, K), r_optional?.findLast(pick, K), r_optional?.findLastIndex(pick, K), r_optional?.some(pick, K), r_optional?.every(pick, K), c.n]);
  }
  {
    const r_local = new Float64Array([1, 2, 3]);
    const c = counter();
    r_local.forEach(c.cb, K);
    report("Float64Array local", 0, [r_local.map(plus, K), r_local.filter(pick, K), r_local.find(pick, K), r_local.findIndex(pick, K), r_local.findLast(pick, K), r_local.findLastIndex(pick, K), r_local.some(pick, K), r_local.every(pick, K), c.n]);
  }
  {
    const r_any: any = new Float64Array([1, 2, 3]);
    const c = counter();
    r_any.forEach(c.cb, K);
    report("Float64Array any", 0, [r_any.map(plus, K), r_any.filter(pick, K), r_any.find(pick, K), r_any.findIndex(pick, K), r_any.findLast(pick, K), r_any.findLastIndex(pick, K), r_any.some(pick, K), r_any.every(pick, K), c.n]);
  }
  {
    const r_field = { inner: new Float64Array([1, 2, 3]) };
    const c = counter();
    r_field.inner.forEach(c.cb, K);
    report("Float64Array field", 0, [r_field.inner.map(plus, K), r_field.inner.filter(pick, K), r_field.inner.find(pick, K), r_field.inner.findIndex(pick, K), r_field.inner.findLast(pick, K), r_field.inner.findLastIndex(pick, K), r_field.inner.some(pick, K), r_field.inner.every(pick, K), c.n]);
  }
  {
    const r_optional: Float64Array | undefined = new Float64Array([1, 2, 3]) as Float64Array | undefined;
    const c = counter();
    r_optional?.forEach(c.cb, K);
    report("Float64Array optional", 0, [r_optional?.map(plus, K), r_optional?.filter(pick, K), r_optional?.find(pick, K), r_optional?.findIndex(pick, K), r_optional?.findLast(pick, K), r_optional?.findLastIndex(pick, K), r_optional?.some(pick, K), r_optional?.every(pick, K), c.n]);
  }
  {
    const r_local = [1, 2, 3];
    const c = counter();
    r_local.forEach(c.cb, K);
    report("Array local", 0, [r_local.map(plus, K), r_local.filter(pick, K), r_local.find(pick, K), r_local.findIndex(pick, K), r_local.findLast(pick, K), r_local.findLastIndex(pick, K), r_local.some(pick, K), r_local.every(pick, K), r_local.flatMap(plus, K), c.n]);
  }
  {
    const r_any: any = [1, 2, 3];
    const c = counter();
    r_any.forEach(c.cb, K);
    report("Array any", 0, [r_any.map(plus, K), r_any.filter(pick, K), r_any.find(pick, K), r_any.findIndex(pick, K), r_any.findLast(pick, K), r_any.findLastIndex(pick, K), r_any.some(pick, K), r_any.every(pick, K), r_any.flatMap(plus, K), c.n]);
  }
  {
    const r_field = { inner: [1, 2, 3] };
    const c = counter();
    r_field.inner.forEach(c.cb, K);
    report("Array field", 0, [r_field.inner.map(plus, K), r_field.inner.filter(pick, K), r_field.inner.find(pick, K), r_field.inner.findIndex(pick, K), r_field.inner.findLast(pick, K), r_field.inner.findLastIndex(pick, K), r_field.inner.some(pick, K), r_field.inner.every(pick, K), r_field.inner.flatMap(plus, K), c.n]);
  }
  {
    const r_optional: number[] | undefined = [1, 2, 3] as number[] | undefined;
    const c = counter();
    r_optional?.forEach(c.cb, K);
    report("Array optional", 0, [r_optional?.map(plus, K), r_optional?.filter(pick, K), r_optional?.find(pick, K), r_optional?.findIndex(pick, K), r_optional?.findLast(pick, K), r_optional?.findLastIndex(pick, K), r_optional?.some(pick, K), r_optional?.every(pick, K), r_optional?.flatMap(plus, K), c.n]);
  }
  {
    const u: Uint32Array | number[] = (Math.random() < 2 ? new Uint32Array([1, 2, 3]) : [1, 2, 3]) as Uint32Array | number[];
    report("union typed", 0, [(u as any).map(plus, K), (u as Uint32Array).filter(pick, K), u.findLast(pick, K), u.findLastIndex(pick, K)]);
    const n: number[] | null = Math.random() < 2 ? [1, 2, 3] : null;
    if (n) report("union nullable", 0, [n.map(plus, K), n.filter(pick, K), n.findLast(pick, K), n.findLastIndex(pick, K), n.find(pick, K)]);
    const t: [number, number, number] = [1, 2, 3];
    report("tuple", 0, [t.map(plus, K), t.findLast(pick, K), t.findLastIndex(pick, K)]);
    const o = { arr: [1, 2, 3] };
    report("Array field2", 0, [o.arr.findLast(function (this: any, x: number) { return x === this.v; }, { v: 2 }), o.arr.findLastIndex(function (this: any, x: number) { return x === this.v; }, { v: 2 })]);
  }
}

speciesChecks();
namedChecks();
grid(true);
