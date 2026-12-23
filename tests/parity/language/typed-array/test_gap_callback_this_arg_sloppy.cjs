// Sloppy half of test_gap_callback_this_arg_and_species.ts: a CommonJS
// script, so a callback without "use strict" sees a nullish thisArg as
// globalThis and a primitive thisArg boxed (10.2.1.2 OrdinaryCallBindThis),
// for every %TypedArray%.prototype / Array.prototype callback method and
// every call path. Strict callbacks run beside them.

const KINDS = [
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

function desc(t) {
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

function shape(r) {
  if (r === undefined) return "undefined";
  if (typeof r !== "object" || r === null) return typeof r + ":" + String(r);
  const tag = Object.prototype.toString.call(r).slice(8, -1);
  return tag + "[" + Array.prototype.join.call(r, ",") + "]";
}

// The callback records its `this`; its answer depends on `this.k` so a lost
// thisArg also changes the method's result.
function makeCb(strict, seen) {
  if (strict) {
    return function (x) {
      "use strict";
      seen.push(desc(this));
      const k = this != null && typeof this === "object" && "k" in this ? this.k : 0;
      return Number(x) + k > 2 ? Number(x) + k : 0;
    };
  }
  return function (x) {
    seen.push(desc(this));
    const k = this != null && typeof this === "object" && "k" in this ? this.k : 0;
    return Number(x) + k > 2 ? Number(x) + k : 0;
  };
}

function protoOf(kind) {
  return kind === "Array" ? Array.prototype : Object.getPrototypeOf(Uint8Array.prototype);
}

const FORMS = {
  direct: (recv, m, cb, t) => recv[m](cb, t),
  call: (recv, m, cb, t) => protoOf(Array.isArray(recv) ? "Array" : "ta")[m].call(recv, cb, t),
  apply: (recv, m, cb, t) => protoOf(Array.isArray(recv) ? "Array" : "ta")[m].apply(recv, [cb, t]),
  reflect: (recv, m, cb, t) => Reflect.apply(recv[m], recv, [cb, t]),
  value: (recv, m, cb, t) => {
    const fn = recv[m];
    const holder = { fn };
    return holder.fn.call(recv, cb, t);
  },
  bound: (recv, m, cb, t) => recv[m].bind(recv)(cb, t),
  boundArgs: (recv, m, cb, t) => recv[m].bind(recv, cb, t)(),
};

function run(m, kindName, make, form, strict, thisArg) {
  const recv = make();
  if (typeof recv[m] !== "function") return "-";
  const seen = [];
  let r;
  try {
    r = FORMS[form](recv, m, makeCb(strict, seen), thisArg);
  } catch (e) {
    return "throw:" + (e && e.constructor && e.constructor.name);
  }
  if (m === "flatMap" && Array.isArray(r)) r = r.map((v) => v);
  return shape(r) + " this=" + Array.from(new Set(seen)).join("|");
}

function grid(strict) {
  const mode = strict ? "strict" : "sloppy";
  for (const m of METHODS) {
    for (const [kindName, make] of KINDS) {
      if (m === "flatMap" && kindName !== "Array") continue;
      const byForm = [];
      let first;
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
  const THIS_ARGS = [["undef", undefined], ["null", null], ["num", 5], ["str", "s"], ["bool", true]];
  for (const m of ["forEach", "map", "filter", "every", "some", "find", "findIndex", "findLast", "findLastIndex"]) {
    for (const [kindName, make] of [KINDS[1], KINDS[6], KINDS[8], KINDS[10]]) {
      const row = [];
      for (const [tn, tv] of THIS_ARGS) {
        row.push(tn + ":" + run(m, kindName, make, "direct", strict, tv) + " / " + run(m, kindName, make, "call", strict, tv));
      }
      const seen = [];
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
      const seen = [];
      const cb = strict
        ? function (a, x) { "use strict"; seen.push(desc(this)); return Number(a) + Number(x); }
        : function (a, x) { seen.push(desc(this)); return Number(a) + Number(x); };
      const recv = make();
      const r1 = recv[m](cb, 0);
      const r2 = protoOf(kindName === "Array" ? "Array" : "ta")[m].call(recv, cb, 0);
      console.log(mode, m, kindName, r1, r2, Array.from(new Set(seen)).join("|"));
    }
  }
}

grid(false);
grid(true);
