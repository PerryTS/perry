// The `prototype` object of a host function is an ordinary object: its own
// key is `constructor`, its prototype is Object.prototype. Every conversion
// and lookup of another key ends there.
const show = (what: string, f: () => any) => {
  try {
    console.log(what, f());
  } catch (e) {
    console.log(what, e instanceof TypeError ? "TypeError" : "other");
  }
};
const p: any = (setTimeout as any).prototype;
show("ToPrimitive", () => [p + "", p + 1, `${p}`, String(p), Number(p), +p, p == "[object Object]"].join("|"));
const out = new Float32Array(2);
out[0] = p;
show("ToNumber store", () => out[0]);
show("key", () => Object.keys({ [p]: 1 }).join());
show("toString", () => [Object.prototype.toString.call(p), p.toString(), p.valueOf() === p].join("|"));
show("in", () => ["constructor" in p, "then" in p, "toString" in p, Symbol.toPrimitive in p, Symbol.iterator in p].join());
show("hasOwn", () => [Object.hasOwn(p, "constructor"), Object.hasOwn(p, "toString"), p.hasOwnProperty("constructor")].join());
show("symbols", () => [p[Symbol.toPrimitive], p[Symbol.toStringTag], p[Symbol.iterator], p.then, p.nothing].map(String).join());
show("for-of", () => { for (const x of p) console.log("item", x); return "ended"; });
show("spread", () => [...p].length);
show("keys", () => Object.keys(p).length + "," + Object.values(p).length + "," + JSON.stringify(p));
show("copy", () => Object.keys({ ...p, a: 1 }).join() + "," + ({ ...p } as any).constructor.name + "," + Object.keys(Object.assign({}, p)).length);
show("for-in", () => { let n = 0; for (const k in p) n++; return n; });
show("names", () => Object.getOwnPropertyNames(p).join() + "," + Object.getOwnPropertySymbols(p).length + "," + Reflect.ownKeys(p).length);
show("chain", () => [Object.getPrototypeOf(p) === Object.prototype, p instanceof Object, p.constructor === setTimeout, typeof p].join());
const slice: any = (Buffer.prototype.slice as any).prototype;
const both = slice && Object.getPrototypeOf(slice) === Object.prototype;
show("and", () => [both, typeof both, typeof slice, slice === p].join());
show("none", () => [(parseInt as any).prototype, ([].map as any).prototype, (Math.max as any).prototype].map(String).join());
const names = ["parseInt", "setTimeout", "isNaN", "fetch"];
show("either", () => names.map((n) => typeof (globalThis as any)[n].prototype).join());
let calls = 0;
(async () => {
  const v = await p;
  console.log("await", v === p, calls);
  // What the program stores on it is found.
  p.extra = 5;
  p.toString = function () { calls++; return "named"; };
  console.log("written", p.extra, String(p), `${p}`, calls, Object.keys(p).join());
  delete p.toString;
  console.log("deleted", String(p), calls);
  p.constructor = 3;
  console.log("constructor", p.constructor, delete p.constructor, p.constructor === Object);
})();
