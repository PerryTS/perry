// Stores into typed arrays under keys of every kind, in a loop and outside.
type Any = any;
const own = (a: Any): string => Reflect.ownKeys(a).filter((k) => typeof k === "symbol" || !/^\d+$/.test(k)).map((k) => `${String(k)}=${String(a[k])}`).join() || "-";
const sym = Symbol("s");
const list: Any[] = [undefined, null, NaN, 0.5, -1, -0, 5, 1e300, Infinity, true, "1", "x", "01", "-0", sym, [2], { toString: () => "3" }, { toString: () => "name" }, 2n];
const makers: [string, () => Any, () => Any][] = [
  ["i8", () => new Int8Array(5).fill(7), () => 300], ["u8", () => new Uint8Array(5).fill(7), () => 300.5], ["u8c", () => new Uint8ClampedArray(5).fill(7), () => 300],
  ["u16", () => new Uint16Array(5).fill(7), () => 70000], ["i32", () => new Int32Array(5).fill(7), () => 4294967297], ["u32", () => new Uint32Array(5).fill(7), () => -1],
  ["f32", () => new Float32Array(5).fill(7), () => 1.1], ["f64", () => new Float64Array(5).fill(7), () => "2.5"], ["b64", () => new BigInt64Array(5).fill(7n), () => 2n ** 63n], ["ub64", () => new BigUint64Array(5).fill(7n), () => -1n],
];
for (const [name, make, value] of makers) for (const key of list) {
  const a = make(), b = make(), c = make(), d = make();
  const t = (f: () => Any): Any => { try { return f(); } catch (e) { return (e as Error).name; } };
  const r = [t(() => a[key] = value()), t(() => b[key]++), t(() => --c[key]), t(() => { d[key] = value(); return "-"; })];
  console.log(name, typeof key === "symbol" ? "symbol" : typeof key === "object" && key ? "object" : String(key), r.map(String).join(" "));
  for (const x of [a, b, c, d]) console.log("  ", Array.from(x).join(), own(x));
}
function count(freq: Uint32Array, text: Uint8Array, n: number): void { for (let i = 0; i < n; i++) freq[text[i]]++; }
function move(to: Int32Array, order: Uint8Array, from: Int32Array, n: number): void { for (let i = 0; i < n; i++) to[order[i]] = from[i] * 1000003 + i; }
function shift(to: Uint8Array, order: Int16Array, from: Uint8Array, n: number): void { for (let i = 0; i < n; i++) to[order[i] + 1] = from[i] + 250; }
const freq = new Uint32Array(6); count(freq, new Uint8Array([1, 2, 2, 5, 200]), 8); console.log(freq.join(), own(freq));
const to = new Int32Array(4); move(to, new Uint8Array([3, 0, 1]), new Int32Array([5, 60000, -7, 8, 9]), 5); console.log(to.join(), own(to));
const sh = new Uint8Array(4); shift(sh, new Int16Array([2, -1, 1]), new Uint8Array([5, 6, 7, 8]), 5); console.log(sh.join(), own(sh));
const top = new Uint16Array(4), at = new Uint8Array([2, 1]), nums = [0, 3]; let step = 1;
top[at[step + 1]] = values()[0] + 1; top[nums[step + 2]] = values()[0] * 2; top[at[step]] = values()[0] + 5; step = 5; top[at[step]] = values()[1] + 9; console.log(top.join(), own(top));
function values(): Uint32Array { return new Uint32Array([70000, 80000]); }
const v2 = values(); top[at[7]] = v2[0] + 1; for (let i = 0; i < 4; i++) top[at[i]] = v2[1] + i; console.log(top.join(), own(top));
const buf = Buffer.alloc(4, 1); (buf as Any)[(new Uint8Array(1) as Any)[3]] = 300; console.log(buf.join(), own(buf));
export {};
