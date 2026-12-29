// The methods of an unchanged chain on four kinds: order of conversions,
// receivers that change during them, results and errors.
const err = (e: any) => `throws ${e.name} ${e.code} ${e.message}`;
const text = (v: any) => (ArrayBuffer.isView(v) ? v.constructor.name + ":" + Array.from(v as any).join() : String(v));
const show = (n: string, f: () => any) => { try { console.log(n, text(f())); } catch (e: any) { console.log(n, err(e)); } };
const log: string[] = [];
const num = (n: string, v: any, also?: () => void) => ({ valueOf() { log.push(n); also?.(); return v; } }) as any;
// Only the name where the text of the error is the engine's own.
const named = (n: string, f: () => any) => { try { console.log(n, text(f())); } catch (e: any) { console.log(n, "throws", e.name); } };
const flush = () => log.splice(0).join(" ");

function u8() {
  const a = new Uint8Array([5, 3, 9, 1, 7]);
  show("u8 set", () => a.set([1, 2], 3)); show("u8", () => a);
  show("u8 set view", () => { a.set(new Int32Array([300, -1])); return a; });
  show("u8 set string", () => { a.set("12" as any, 1); return a; });
  show("u8 set self", () => { a.set(a.subarray(0, 3), 1); return a; });
  show("u8 subarray", () => a.subarray(1, -1)); show("u8 subarray 0", () => a.subarray());
  show("u8 subarray shares", () => { a.subarray(2)[0] = 77; return a; });
  show("u8 fill", () => a.fill(300, 1, 3)); show("u8 same", () => a.fill(2, 9) === a);
  show("u8 copyWithin", () => a.copyWithin(1, 0, 4)); show("u8 copyWithin -", () => a.copyWithin(-2, 0));
  show("u8 sort", () => a.sort()); show("u8 sort cmp", () => a.sort((x, y) => y - x));
  show("u8 slice", () => a.slice(1, 3)); show("u8 slice copies", () => { a.slice()[0] = 1; return a; });
}
function i32() {
  const a = new Int32Array([5, -3, 9, 1, 7]);
  show("i32 set", () => { a.set([1.9, NaN], 3); return a; });
  show("i32 subarray", () => a.subarray(1, -1)); show("i32 fill", () => a.fill(2 ** 32 + 5, 1, 3));
  show("i32 copyWithin", () => a.copyWithin(1, 0, 4)); show("i32 sort", () => a.sort());
  show("i32 sort cmp", () => a.sort((x, y) => y - x)); show("i32 slice", () => a.slice(-2));
  show("i32 set self", () => { a.set(a.subarray(0, 3), 1); return a; });
}
function f64() {
  const a = new Float64Array([5, -0, 9, NaN, 0]);
  show("f64 sort", () => { a.sort(); return Array.from(a, (x) => (Object.is(x, -0) ? "-0" : x)).join(); });
  show("f64 set", () => { a.set([1.5, undefined as any], 3); return a; }); show("f64 set text", () => { a.set(["2.5" as any]); return a; });
  show("f64 subarray", () => a.subarray(1, -1)); show("f64 fill", () => a.fill(1.25, 1, 3));
  show("f64 copyWithin", () => a.copyWithin(1, 0, 4)); show("f64 slice", () => a.slice(-2));
}
function b64() {
  const a = new BigInt64Array([5n, -3n, 9n]);
  show("b64 set", () => { a.set([2n ** 63n], 1); return a; }); show("b64 subarray", () => a.subarray(1));
  show("b64 fill", () => a.fill(7n, 2)); show("b64 copyWithin", () => a.copyWithin(0, 1)); show("b64 sort", () => a.sort());
  show("b64 slice", () => a.slice(1)); show("b64 set number", () => a.set([1] as any)); show("b64 fill number", () => a.fill(1 as any));
  show("b64 from u8", () => a.set(new Uint8Array(1) as any));
}
u8(); i32(); f64(); b64();

// Order of the conversions.
{
  const a = new Uint8Array([1, 2, 3, 4]);
  show("order fill", () => { a.fill(num("v", 9), num("s", 1), num("e", 3)); return a; }); console.log(flush());
  show("order copyWithin", () => { a.copyWithin(num("t", 0), num("s", 1), num("e", 3)); return a; }); console.log(flush());
  show("order subarray", () => a.subarray(num("b", 1), num("e", 3))); console.log(flush());
  show("order slice", () => a.slice(num("b", 1), num("e", 3))); console.log(flush());
  show("order set", () => { a.set({ get length() { log.push("len"); return 2; }, get 0() { log.push("0"); return 8; }, get 1() { log.push("1"); return num("one", 7); } } as any, num("o", 1)); return a; });
  console.log(flush());
}
// An argument's conversion shrinks, detaches or grows the receiver.
{
  const rab = () => { const b = new (ArrayBuffer as any)(4, { maxByteLength: 8 }); const t = new Uint8Array(b); t.set([1, 2, 3, 4]); return [b, t] as [any, Uint8Array]; };
  for (const to of [2, 8]) {
    show(`resize ${to} fill`, () => { const [b, t] = rab(); t.fill(num("v", 9, () => { b.resize(to); })); return t; });
    show(`resize ${to} copyWithin`, () => { const [b, t] = rab(); t.copyWithin(num("v", 1, () => { b.resize(to); }), 0); return t; });
    show(`resize ${to} subarray`, () => { const [b, t] = rab(); return t.subarray(num("v", 1, () => { b.resize(to); })); });
    show(`resize ${to} slice`, () => { const [b, t] = rab(); return t.slice(num("v", 1, () => { b.resize(to); })); });
    show(`resize ${to} set`, () => { const [b, t] = rab(); t.set([7, 7], num("v", 1, () => { b.resize(to); })); return t; });
    show(`resize ${to} sort`, () => { const [b, t] = rab(); let n = 0; t.sort((x, y) => { if (!n++) { b.resize(to); } return y - x; }); return t; });
  }
  show("length tracking subarray", () => { const [b, t] = rab(); const s = t.subarray(1); b.resize(6); return s.length + " " + t.length; });
  const gone = (t: Uint8Array) => () => { structuredClone(t.buffer, { transfer: [t.buffer] }); };
  named("detach fill", () => { const t = new Uint8Array(3); t.fill(num("v", 1, gone(t))); return t.length; });
  named("detach copyWithin", () => { const t = new Uint8Array(3); t.copyWithin(num("v", 1, gone(t)), 0); return t.length; });
  named("detach subarray", () => { const t = new Uint8Array(3); return t.subarray(num("v", 1, gone(t))).length; });
  named("detach set", () => { const t = new Uint8Array(3); t.set([1], num("v", 1, gone(t))); return t.length; });
  named("detach slice", () => { const t = new Uint8Array(3); return t.slice(num("v", 1, gone(t))).length; });
  show("detach sort", () => { const t = new Uint8Array([2, 1, 3]); t.sort((x, y) => { if (t.length) gone(t)(); return x - y; }); return t.length; });
  flush();
}
// null and undefined: the arguments do not run.
for (const v of [new Uint8Array([4, 2]), null, undefined] as (Uint8Array | null | undefined)[]) {
  const arg = () => { log.push("arg"); return 1; };
  show("nullish subarray", () => v!.subarray(arg())); console.log(flush());
  show("nullish set", () => v!.set([arg()])); console.log(flush());
  show("nullish fill", () => v!.fill(arg())); console.log(flush());
  show("nullish slice", () => v!.slice(arg())); console.log(flush());
  show("optional", () => v?.subarray(arg())); console.log(flush());
  show("optional set", () => v?.set([arg()])); console.log(flush());
}
// Range errors, on a Uint8Array and on a view of a Buffer's memory.
{
  const b = Buffer.from([1, 2, 3, 4]);
  const over = new Uint8Array(b.buffer, b.byteOffset, 4), plain = new Uint8Array(4), wide = new Int32Array(4);
  for (const [n, t] of [["over", over], ["plain", plain], ["wide", wide], ["part", plain.subarray(1)]] as [string, any][]) {
    show(n + " past", () => t.set([1, 2], 3)); show(n + " negative", () => t.set([1], -1)); show(n + " long", () => t.set(new Uint8Array(9)));
    show(n + " infinite", () => t.set([], Infinity)); show(n + " empty at end", () => t.set([], t.length)); show(n + " array-like", () => t.set({ length: 9 }));
    show(n + " null", () => t.set(null)); show(n + " none", () => t.set()); show(n + " number", () => t.set(5)); show(n + " symbol", () => t.set([Symbol("s")]));
  }
  show("buffer set", () => (b as any).set([1, 2], 3)); show("buffer set negative", () => (b as any).set([1], -1));
}
// The comparator.
{
  const a = new Uint8Array([3, 1, 2]);
  show("sort undefined", () => a.sort(undefined)); show("sort null", () => a.sort(null as any)); show("sort object", () => a.sort({} as any));
  show("sort throws", () => a.sort(() => { throw new RangeError("from the comparator"); })); show("sort NaN", () => a.sort(() => NaN));
  show("sort text", () => a.sort(((x: number, y: number) => String(x - y)) as any)); show("sort symbol", () => a.sort((() => Symbol("s")) as any));
}
function caught(a: Uint8Array, src: any): string {
  let s = "start";
  try { s += "|in"; a.set(src, 1); s += "|after"; } catch (e: any) { s += "|" + e.name; } finally { s += "|finally"; }
  try { a.sort((): number => { throw s; }); } catch (e: any) { s += "|" + (e === s); }
  return s;
}
console.log(caught(new Uint8Array(2), [1]), caught(new Uint8Array(2), [1, 2]), caught(new Uint8Array(2), { get length() { throw new TypeError("length"); } }));
// Species.
{
  const a: any = new Uint8Array([1, 2, 3, 4]);
  a.constructor = { [Symbol.species]: Int8Array };
  show("species subarray", () => a.subarray(1, 3)); show("species slice", () => a.slice(1, 3));
  a.constructor = { [Symbol.species]: function (...x: any[]) { log.push(x.length + ":" + x.slice(1).join()); return new (Uint16Array as any)(8); } };
  show("species function", () => a.subarray(2)); console.log(flush());
  a.constructor = { [Symbol.species]: function () { return {}; } };
  named("species object", () => a.subarray(1));
}
