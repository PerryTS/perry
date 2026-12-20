// R-DECL-CALL: a by-name method call on a typed array runs the builtin body at
// once when the prototype chain's layout words say the method is the declared
// builtin. Every case here makes the call differ from that: the chain, the
// receiver or an argument, plus the plain calls that take the direct path.
const TAP: any = Object.getPrototypeOf(Uint8Array.prototype);
const U32P: any = Uint32Array.prototype;
function show(v: any): string {
  if (typeof v === "string") return JSON.stringify(v);
  if (v === null || typeof v !== "object") return String(v);
  if (ArrayBuffer.isView(v)) return v.constructor.name + "[" + Array.prototype.join.call(v, ",") + "]";
  return Object.prototype.toString.call(v);
}
function t(label: string, f: () => any): void {
  try {
    console.log(label + ": " + show(f()));
  } catch (e: any) {
    console.log(label + ": threw " + e.constructor.name);
  }
}
const kinds: any[] = [Uint8Array, Uint8ClampedArray, Int16Array, Uint32Array, Float32Array, Float64Array];
const mk = (K: any): any => new K([5, 3, 9, 1, 7, 2, 8, 4]);

// Plain calls: numbers, undefined, null, booleans and typed arrays.
function plain(tag: string): void {
  for (const K of kinds) {
    const n = tag + " " + K.name + " ";
    t(n + "copyWithin", () => mk(K).copyWithin(0, 3, 6));
    t(n + "copyWithin undefined", () => mk(K).copyWithin(undefined, 5, undefined));
    t(n + "fill", () => mk(K).fill(6, 1, 3));
    t(n + "fill null", () => mk(K).fill(null, true));
    t(n + "fill view", () => mk(K).fill(new Uint8Array([7])));
    t(n + "set", () => { const a = mk(K); const r = a.set(a.subarray(0, 3), 2); return show(r) + show(a); });
    t(n + "set other kind", () => { const a = mk(K); a.set(new Float64Array([1.5, 300]), 6); return a; });
    t(n + "set array", () => { const a = mk(K); a.set([0, 0], 1); return a; });
    t(n + "set range", () => mk(K).set(new Uint8Array(4), 5));
    t(n + "set negative", () => mk(K).set(new Uint8Array(1), -1));
    t(n + "subarray", () => mk(K).subarray(2, 5));
    t(n + "subarray shares", () => { const a = mk(K); a.subarray(1).fill(0); return a; });
    t(n + "slice", () => mk(K).slice(-3));
    t(n + "sort", () => mk(K).sort());
    t(n + "sort undefined", () => mk(K).sort(undefined));
    t(n + "sort null", () => mk(K).sort(null));
    t(n + "toSorted", () => mk(K).toSorted());
    t(n + "reverse", () => mk(K).reverse());
    t(n + "toReversed", () => mk(K).toReversed());
    t(n + "with", () => mk(K).with(1, 6));
    t(n + "with range", () => mk(K).with(8, 6));
    t(n + "at", () => [mk(K).at(-1), mk(K).at(), mk(K).at(8)].join());
    t(n + "search", () => [mk(K).indexOf(9), mk(K).lastIndexOf(4), mk(K).includes(7), mk(K).includes(undefined)].join());
    t(n + "join", () => mk(K).join());
    t(n + "toString", () => mk(K).toString());
    t(n + "toLocaleString", () => mk(K).toLocaleString());
    t(n + "iterators", () => [...mk(K).keys()].join() + [...mk(K).values()].join() + [...mk(K).entries()].join());
    t(n + "map no callback", () => mk(K).map());
    t(n + "reduce no callback", () => mk(K).reduce(1));
    t(n + "map", () => mk(K).map((x: number) => x + 1));
    t(n + "object argument", () => mk(K).fill({ valueOf() { return 2; } }));
    t(n + "undeclared", () => mk(K).push(1));
    t(n + "inherited", () => mk(K).hasOwnProperty(0));
    t(n + "length call", () => mk(K).length());
  }
}
plain("plain");
t("toHex", () => (mk(Uint8Array) as any).toHex());
t("toHex u32", () => mk(Uint32Array).toHex());

// Receivers off their kind's chain.
for (const K of kinds) {
  const n = K.name + " ";
  t(n + "own method", () => { const a = mk(K); a.fill = () => "own"; return a.fill(1); });
  t(n + "own other key", () => { const a = mk(K); a.x = 1; return a.fill(1); });
  t(n + "own prototype", () => Object.setPrototypeOf(mk(K), { fill: () => "linked" }).fill(1));
  t(n + "null prototype", () => Object.setPrototypeOf(mk(K), null).fill(1));
  class Sub extends K { fill(): any { return "sub"; } }
  class Bare extends K {}
  t(n + "subclass override", () => new (Sub as any)(3).fill(1));
  t(n + "subclass inherits", () => { const r = new (Bare as any)(3).fill(1); return (r instanceof Bare) + r.join(); });
  t(n + "detached", () => { const a = mk(K); a.buffer.transfer(); return a.fill(1); });
}
t("plain object", () => ({ fill: () => "object" } as any).fill(1));
t("Buffer", () => (Buffer.from([1, 2, 3]) as any).fill(4).join());

// A species getter runs program code inside a direct call on a receiver that
// nothing else refers to.
let junk: any;
for (const K of [Uint8Array, Uint32Array] as any[]) {
  Object.defineProperty(K, Symbol.species, {
    configurable: true,
    get() { for (let i = 0; i < 20000; i++) junk = { i, a: [i, i] }; return K; },
  });
  t(K.name + " species slice", () => mk(K).slice(2));
  t(K.name + " species subarray", () => mk(K).subarray(1, 5));
}

// The kind prototype is written, then %TypedArray%.prototype.
function fill32(a: Uint32Array, v: number, b: number, e: number): any { return a.fill(v, b, e); }
function copy16(a: Int16Array, x: number, y: number): any { return a.copyWithin(x, y); }
function sort64(a: Float64Array): any { return a.sort(); }
U32P.fill = function (this: any, v: any): any { return "kind " + v; };
t("kind replaced", () => fill32(mk(Uint32Array), 1, 0, 1));
t("kind replaced, other method", () => mk(Uint32Array).slice(1, 3));
t("kind replaced, other kind", () => mk(Float64Array).fill(1));
delete U32P.fill;
t("kind restored", () => mk(Uint32Array).fill(1));
Object.setPrototypeOf(Int16Array.prototype, { copyWithin: () => "relinked", __proto__: TAP });
t("kind relinked", () => copy16(mk(Int16Array), 0, 3));
Object.setPrototypeOf(Int16Array.prototype, TAP);
t("kind link restored", () => mk(Int16Array).fill(1));
const sort = TAP.sort;
TAP.sort = function (): any { return "replaced"; };
t("shared replaced", () => sort64(mk(Float64Array)));
t("shared replaced, other method", () => mk(Float64Array).slice(0, 2));
TAP.sort = sort;
plain("restored");
