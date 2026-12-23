// A local that holds an element read of an integer typed array may be kept as
// an int32 only where every use is ToInt32 of it: a read past the end is
// `undefined`, and its int32 image is 0. The value of `o[i] = b` is `b`, not
// the element, and an annotation proves nothing about a receiver.
const t = (name: string, f: () => any) => {
  let r: string;
  try {
    const v = f();
    r = typeof v + " " + String(v);
  } catch (e: any) {
    r = "throws " + e.name;
  }
  console.log(name + ": " + r);
};
const i3 = new Int32Array([5, -6, 7]);
const u3 = new Uint8Array([4, 5, 255]);
const zero: any = JSON.parse("0");
const past: number = JSON.parse("9");

// The assignment's own value.
function valueReturned(u: Int32Array, n: number): any { const o = new Int32Array(4); const b = u[n]; return (o[1] = b); }
function valueNullish(u: Uint8Array, n: number): any { const o = new Uint8Array(2); const b = u[n]; return (o[0] = b) ?? "none"; }
function valueKept(u: Int32Array, n: number): any { const o = new Int32Array(4); const b = u[n]; const r: any = (o[1] = b); return [r === undefined, "v" + r, r + 1].join(); }
function valueChained(u: Uint8Array, n: number): any { const o = new Uint8Array(4), p = new Uint8Array(4); const b = u[n]; const x: any[] = []; x.push(o[0] = p[0] = b); return String(x[0]) + o[0] + p[0]; }
function valueChainedPlain(u: Uint8Array, n: number): any { const o: any = {}; const p = new Uint8Array(4); const b = u[n]; o.k = p[0] = b; return "k" in o ? o.k : "absent"; }
function valueInLoop(u: Uint8Array, n: number, z: any): any { const o = new Uint8Array(40); let h: any = z; let r: any = 7; for (let i = 0; i < n; i++) { const b = u[i]; r = (o[i] = b); h = (h ^ b) + 1; } return h + "/" + r; }
function valueCompared(u: Uint8Array, n: number, z: any): any { const o = new Uint8Array(40); let h: any = z; let r: any = 7; for (let i = 0; i < n; i++) { const b = u[i]; if ((o[i] = b) === undefined) r = i; h = (h ^ b) + 1; } return h + "/" + r; }
function valueComma(u: Uint8Array, n: number): any { const o = new Uint8Array(4); const b = u[n]; const r = (o[0] = b, o[1] = b); return r; }
function valueConditional(u: Uint8Array, n: number, c: boolean): any { const o = new Uint8Array(4); const b = u[n]; return c ? (o[0] = b) : 1; }
function valueLogical(u: Uint8Array, n: number): any { const o = new Uint8Array(4); const b = u[n]; return (o[0] = b) || "falsy"; }
function valueArgument(u: Uint8Array, n: number): any { const o = new Uint8Array(4); const b = u[n]; return String(o[0] = b); }
function valueCondition(u: Uint8Array, n: number): any { const o = new Uint8Array(4); let k = 0; let b = u[n]; while ((o[0] = b) !== undefined && k < 5) { k++; b = u[n + k]; } return k; }
function valueBitwise(u: Uint8Array, n: number): any { const o = new Uint8Array(4); const b = u[n]; return (o[0] = b) | 0; }
const arrow = (u: Uint8Array, n: number): any => { const o = new Uint8Array(4); const b = u[n]; return o[0] = b; };
function* valueYielded(u: Uint8Array, n: number): any { const o = new Uint8Array(4); const b = u[n]; yield (o[0] = b); return b; }
async function valueAwaited(u: Uint8Array, n: number): Promise<any> { const o = new Uint8Array(4); const b = u[n]; await null; const r: any = (o[0] = b); await null; return [r, o[0], b ^ 3].join("|"); }
for (const n of [1, past]) {
  t("returned " + n, () => valueReturned(i3, n));
  t("nullish " + n, () => valueNullish(u3, n));
  t("kept " + n, () => valueKept(i3, n));
  t("chained " + n, () => valueChained(u3, n));
  t("chained plain " + n, () => valueChainedPlain(u3, n));
  t("in loop " + n, () => valueInLoop(u3, n, zero));
  t("compared " + n, () => valueCompared(u3, n, zero));
  t("comma " + n, () => valueComma(u3, n));
  t("conditional " + n, () => valueConditional(u3, n, n > 0));
  t("logical " + n, () => valueLogical(u3, n));
  t("argument " + n, () => valueArgument(u3, n));
  t("condition " + n, () => valueCondition(u3, n));
  t("bitwise " + n, () => valueBitwise(u3, n));
  t("arrow " + n, () => arrow(u3, n));
  t("yielded " + n, () => [...valueYielded(u3, n)].map(String).join());
}

// Discarded stores and every other ToInt32 use keep the right element.
function storedInLoop(u: Int32Array, n: number): any { const o = new Uint8Array(12); let h = 0; for (let i = 0; i < n; i++) { const b = u[i]; o[i] = b; h ^= b; } return o.join() + "/" + h; }
function storedInUpdate(u: Uint8Array, n: number): any { const o = new Uint8Array(12); let b = u[0]; let i = 0; for (; i < n; i++, b = u[i], o[i] = b); return o.join(); }
function updateWritesThenReads(u: Uint8Array, n: number): any { let s = ""; let b = u[0]; for (let i = 0; i < n; b = u[++i], s += (b ^ 1) + ","); return s; }
function updateWritesThenStores(u: Uint8Array, n: number): any { const o = new Uint8Array(12); const r: any[] = []; let b = u[0]; for (let i = 0; i < n; b = u[++i], r.push(o[i] = b)); return r.map(String).join() + o.join(); }
function compound(u: Uint8Array, n: number): any { const o = new Uint8Array([1, 2, 3]); const b = u[n]; const r = (o[0] ^= b); o[1] |= b; o[2] <<= b; return [r, ...o].join(); }
function compoundAdd(u: Uint8Array, n: number): any { const o = new Uint8Array([1, 2, 3]); const b = u[n]; const r = (o[0] += b); return [r, ...o].join(); }
function shifts(u: Int32Array, n: number): any { const b = u[n]; return [b << 2, b >> 1, b >>> 1, 9 << b, 9 >>> b, ~b, b | 0, b & 6, Math.imul(b, 3), Math.imul(3, b)].join(); }
function assignmentAsValue(u: Uint8Array, n: number): any { let b = 1; const r = (b = u[n]); return String(r) + (b | 0); }
function assignmentStored(u: Uint8Array, n: number): any { const o: any[] = []; const p = new Uint8Array(2); let b = 1; o[0] = b = u[n]; p[0] = b = u[n]; return String(o[0]) + p[0] + (b & 7); }
function logicalAssignment(u: Uint8Array, n: number): any { let b: any = u[n]; b ??= "x"; return b; }
function keptByClosure(u: Uint8Array, n: number): any { const o = new Uint8Array(2); const b = u[n]; o[0] = b; const f = () => b; return f(); }
function clamped(u: Int32Array, n: number): any { const o = new Uint8ClampedArray(2); let b = u[n]; o[0] = b; b = b >>> 0; o[1] = b; return o.join(); }
function clampedSum(u: Int32Array): any { const w = new Int32Array([2147483647]); const o = new Uint8ClampedArray(1); let b = u[0]; b = w[0]; b = b + w[0]; o[0] = b; return o.join(); }
function floats(u: Int32Array, n: number): any { const o = new Float64Array(1), f = new Float32Array(1); const b = u[n]; o[0] = b; const c = u[n]; f[0] = c; return o[0] + "," + f[0]; }
function bigints(u: Int32Array, n: number): any { const o = new BigInt64Array(1); const b = u[n]; (o as any)[0] = b; return o[0]; }
function namedKey(u: Int32Array, n: number, k: any): any { const o: any = new Int32Array(2); const b = u[n]; o[k] = b; return o[k]; }
for (const n of [1, past]) {
  t("stored " + n, () => storedInLoop(i3, n));
  t("stored in update " + n, () => storedInUpdate(u3, n));
  t("update reads " + n, () => updateWritesThenReads(u3, n));
  t("update stores " + n, () => updateWritesThenStores(u3, n));
  t("compound " + n, () => compound(u3, n));
  t("compound add " + n, () => compoundAdd(u3, n));
  t("shifts " + n, () => shifts(i3, n));
  t("assignment value " + n, () => assignmentAsValue(u3, n));
  t("assignment stored " + n, () => assignmentStored(u3, n));
  t("logical assignment " + n, () => logicalAssignment(u3, n));
  t("closure " + n, () => keptByClosure(u3, n));
  t("clamped " + n, () => clamped(i3, n));
  t("floats " + n, () => floats(i3, n));
  t("bigints " + n, () => bigints(i3, n));
  t("named key " + n, () => namedKey(i3, n, "tag"));
}
t("clamped sum", () => clampedSum(i3));

// Receivers that only their annotation calls an integer typed array.
function lieStore(u: Uint8Array, n: number, o: Uint8Array): any { const b = u[n]; o[0] = b; return o[0]; }
function lieStoreInt(u: Int32Array, n: number, o: Int32Array): any { const b = u[n]; o[0] = b; return o[0]; }
function lieStoreLoop(u: Uint8Array, n: number, o: Uint8Array): any { for (let i = 0; i < n; i++) { const b = u[i]; o[i] = b; } return o[n - 1]; }
t("store ok", () => lieStore(u3, past, new Uint8Array(1)));
t("store array", () => lieStore(u3, past, ["x"] as any));
t("store object", () => lieStore(u3, past, {} as any));
t("store float", () => lieStore(u3, past, new Float64Array(2) as any));
t("store setter", () => { let seen: any = "none"; lieStore(u3, past, { set 0(v: any) { seen = v; } } as any); return seen; });
t("store int array", () => lieStoreInt(i3, past, ["x"] as any));
t("store loop", () => lieStoreLoop(u3, 5, [] as any));
t("store bigint array", () => lieStoreInt(i3, 1, new BigInt64Array(1) as any));

// Sources that only their annotation calls one.
let log = "";
const three = { valueOf() { log += "b"; return 3; } };
const one = { valueOf() { log += "h"; return 1; } };
function lieXor(u: Int32Array, n: number, z: any): any { const b = u[n]; return z ^ b; }
function lieXorInline(u: Int32Array, n: number, z: any): any { return z ^ u[n]; }
function lieXorByte(u: Uint8Array, n: number, z: any): any { const b = u[n]; return z ^ b; }
function lieXorLoop(u: Uint8Array, n: number, z: any): any { let h: any = z; for (let i = 0; i < n; i++) { const b = u[i]; h ^= b; } return h; }
function lieSum(u: Int32Array, n: number): any { let b: any = u[n]; b = b & 3; return b; }
function lieNot(u: Int32Array, n: number): any { const b = u[n]; return ~b; }
for (const [name, f] of [["xor", lieXor], ["inline", lieXorInline], ["byte", lieXorByte]] as [string, any][]) {
  t(name + " bigint", () => f([5n], 0, 1n));
  t(name + " mixed", () => f([5n], 0, 1));
  t(name + " string", () => f(["12"], 0, 1));
  t(name + " fraction", () => f([4294967299.5], 0, 1));
  log = "";
  t(name + " object", () => f([three], 0, one) + log);
}
t("direct xor bigint", () => lieXor([5n] as any, 0, 1n));
t("direct xor string", () => lieXor(["12"] as any, 0, 1));
t("direct inline bigint", () => lieXorInline([5n] as any, 0, 1n));
t("direct inline string", () => lieXorInline(["12"] as any, 0, 1));
t("direct byte string", () => lieXorByte(["12"] as any, 0, 1));
t("loop bigint", () => lieXorLoop([5n, 6n] as any, 2, 1n));
t("loop string", () => lieXorLoop(["5", "6"] as any, 2, 1));
t("and bigint", () => lieSum([5n] as any, 0));
t("not bigint", () => lieNot([5n] as any, 0));
t("not string", () => lieNot(["5"] as any, 0));

// The array detaches or shrinks while the loop runs.
function detaches(u: Uint8Array, n: number, at: number, z: any): any { const o = new Uint8Array(8); let h: any = z; let r: any = 0; for (let i = 0; i < n; i++) { if (i === at) structuredClone(u.buffer, { transfer: [u.buffer as ArrayBuffer] }); const b = u[i]; r = (o[i] = b); h = (h ^ b) + 1; } return h + "/" + r + "/" + o.join(); }
function shrinks(u: Uint8Array, buf: any, n: number, at: number, z: any): any { const o = new Uint8Array(8); let h: any = z; let r: any = 0; for (let i = 0; i < n; i++) { if (i === at) buf.resize(1); const b = u[i]; o[i] = b; r = (o[i] = b); h = (h ^ b) + 1; } return h + "/" + r + "/" + o.join(); }
t("detach", () => detaches(new Uint8Array([9, 8, 7, 6]), 4, 2, zero));
t("shrink", () => { const buf = new (ArrayBuffer as any)(4, { maxByteLength: 8 }); const u = new Uint8Array(buf); u.set([9, 8, 7, 6]); return shrinks(u, buf, 4, 2, zero); });
async function asyncLoop(u: Uint8Array, n: number, z: any): Promise<any> { const o = new Uint8Array(8); let h: any = z; let r: any = 0; for (let i = 0; i < n; i++) { const b = u[i]; if (i === 1) await null; r = (o[i] = b); h = (h ^ b) + 1; } return h + "/" + r; }
(async () => {
  for (const n of [1, past]) console.log("awaited " + n + ": " + (await valueAwaited(u3, n)));
  console.log("async loop: " + (await asyncLoop(u3, 5, zero)));
})();
