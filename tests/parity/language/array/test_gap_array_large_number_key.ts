// Whole-number keys whose full digits are not their JavaScript spelling.
const keys: number[] = [
  0, -0, 1, -1, 4294967294, 4294967295, 4294967296, 9007199254740991, 9007199254740992, 9007199254740994,
  -9007199254740992, -9007199254740994, 36028797018963970, -36028797018963970, 9223372036854775808,
  -9223372036854775808, 18446744073709551616, 1e20, 123456789012345680000, 1e21, -1e21, 1.5e21, 1e300, -1e300,
  Number.MAX_VALUE, 0.5, -0.5, 1e-7, NaN, Infinity, -Infinity,
];
const digits = (k: number): string => (Number.isFinite(k) && Math.trunc(k) === k ? BigInt(k).toString() : String(k));
let cases = 0;
function line(what: string, k: number, ...v: unknown[]): void { cases++; console.log(what, String(k), ...v.map(String)); }

function typed(k: number): void {
  const a: number[] = [1, 2, 3];
  if (k > 3 && k < 4294967295) return;
  a[k] = 7;
  const first = a[k];
  a[k]++; a[k] += 1;
  line("number[]", k, first, a[k], a[String(k) as any], k in a, Object.hasOwn(a, k), a.length, Object.keys(a).join());
  delete (a as any)[k];
  line("number[] deleted", k, a[k], k in a, Object.keys(a).join());
  const b: any[] = [1, 2, 3];
  if (digits(k) !== String(k)) { b[digits(k) as any] = "other"; line("other name", k, b[k], k in b, b[digits(k) as any]); }
}
function get(o: any, k: any): any { return o[k]; }
function set(o: any, k: any, v: any): void { o[k] = v; }
function dynamic(what: string, o: any, k: number, write = true): void {
  let r: unknown[] = [];
  const t = (f: () => unknown): void => { try { r.push(f()); } catch (e) { r.push((e as Error).name); } };
  t(() => get(o, k)); if (write) t(() => { set(o, k, 7); return "set"; }); t(() => get(o, k)); t(() => o[k]); t(() => o[String(k)]);
  t(() => o?.[k]); t(() => k in o); t(() => Object.hasOwn(o, k)); t(() => o.hasOwnProperty(k)); t(() => Reflect.get(o, k)); t(() => Reflect.has(o, k as any));
  t(() => Object.getOwnPropertyDescriptor(o, k)?.value); if (write) { t(() => ++o[k]); t(() => (o[k] += 2)); } t(() => o[digits(k)]);
  if (write) t(() => delete o[k]); t(() => k in o); t(() => o[k]);
  line(what, k, ...r);
}
function argumentsOf(..._: number[]): any { return (function (this: unknown, a: any, b: any) { return arguments; } as any)(1, 2); }
class Indexed { [x: number]: number }
class Sub extends Array<number> {}
for (const k of keys) {
  typed(k);
  if (!(k > 100 && k < 4294967295)) dynamic("any[]", [1, 2, 3], k);
  if (!(k > 100 && k < 4294967295)) dynamic("subclass", Sub.from([1, 2, 3]), k);
  dynamic("holes", [1, , 3], k > 100 && k < 4294967295 ? 1 : k);
  dynamic("object", {}, k);
  dynamic("class", new Indexed(), k);
  dynamic("function", () => 1, k);
  dynamic("Map", new Map(), k);
  dynamic("arguments", argumentsOf(), k);
  dynamic("Uint8Array", new Uint8Array([1, 2, 3]), k);
  dynamic("Float64Array", new Float64Array([1, 2, 3]), k);
  dynamic("Buffer", Buffer.from([1, 2, 3]), k);
  dynamic("string", "abc", k, false);
  dynamic("String", new String("abc"), k);
  dynamic("Date", new Date(0), k);
  dynamic("frozen", Object.freeze([1, 2, 3]), k, false);
  dynamic("null proto", Object.create(null), k);
  dynamic("RegExp", /a/, k);
  dynamic("Proxy", new Proxy([1, 2, 3] as any, { get: (t, p) => (typeof p === "string" ? p : "sym") }), k > 100 && k < 4294967295 ? 1 : k);
}
// constant keys, and typed receivers of the other kinds
const c: any[] = [1, 2, 3]; c["36028797018963968" as any] = "wrong"; c[1e21] = 5; c[-1e21] = 6;
line("constant", 36028797018963970, c[36028797018963968], c[1e21], c[-1e21], c[1e300]);
const u = new Uint8Array([1, 2, 3]); const f = new Float64Array([1, 2, 3]); const s = "abc"; const n: number[] = [1, 2];
for (const k of keys) { u[k] = 9; f[k] = 9; line("typed receivers", k, u[k], f[k], s[k], n[k], s.charAt(k), u.at(k), n.at(k)); }
// the key string is a new allocation: the array must survive a collection there
let sum = 0;
for (let i = 0; i < 20000; i++) { const a: number[] = [i, 2]; const k = 36028797018963970 + (i % 7) * 1024; a[k] = i; sum += a[k] + a[0]; }
line("many", 0, sum);
console.log("cases", cases);
export {};
