// Helpers that loop over a typed array and are copied into their callers are
// still functions for everything else that reaches them.
import * as self from "./loop-helper-still-reached.ts";
const out: string[] = [];
const show = (name: string, f: () => unknown) => {
  try { out.push(name + " " + String(f())); } catch (e) { out.push(name + " " + (e as Error).name); }
};
function s1(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function s2(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function s3(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function s4(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function s5(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function s6(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function s7(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function s8(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function s9(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function s10(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function s11(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function s12(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function s13(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function s14(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
export function own(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function renamed(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
export { renamed as other };
export default function byDefault(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function activate(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
const a = new Uint8Array([1, 2, 3, 4]);
// Every helper is copied once here.
function copies(a: Uint8Array): number {
  let r = 0;
  for (let j = 1; j < 3; j++) {
    r = r + s1(a, j); r = r + s2(a, j); r = r + s3(a, j); r = r + s4(a, j); r = r + s5(a, j); r = r + s6(a, j);
    r = r + s7(a, j); r = r + s8(a, j); r = r + s9(a, j); r = r + s10(a, j); r = r + s11(a, j); r = r + s12(a, j);
    r = r + s13(a, j); r = r + s14(a, j); r = r + own(a, j); r = r + renamed(a, j); r = r + byDefault(a, j); r = r + activate(a, j);
  }
  return r;
}
show("copies", () => copies(a));
show("value", () => { const f = s1; return f(a, 4); });
show("name and length", () => s2.name + s2.length);
show("text", () => s3.toString().length > 60);
show("new", () => typeof new (s4 as any)(a, 4));
show("call", () => s5.call(null, a, 4) + s6.apply(null, [a, 3]) + s7.bind(null, a)(2));
show("callback", () => [1, 2, 3].map((n) => [a].map((x) => s8(x, n)).concat([[a, n] as any].map(([x, m]) => Reflect.apply(s8, null, [x, m])))).join());
show("global", () => { (globalThis as any).helper = s9; return (globalThis as any).helper(a, 4); });
show("object", () => { const o: any = { s10, t: { s10 } }; return o["s1" + "0"](a, 4) + o.t.s10(a, 1); });
show("tag", () => (s11 as any)`x`);
show("import", () => self.own(a, 4) + self.other(a, 3) + self.default(a, 2));
show("dynamic", () => { const n = ["own", "other", "default"].map((k) => (self as any)[k](a, 4)); return n.join(); });
// The copy is tried behind a call that may do something, and dropped.
let calls = 0;
function bump(): number { calls++; if (calls > 100) console.log(calls); return calls; }
function dropped(a: Uint8Array): number { let r = 0; for (let j = 0; j < 3; j++) r = bump() * 10 + s12(a, j); return r; }
show("dropped", () => dropped(a) + " " + calls);
// In a generator, an async function, and as the default of a parameter.
function* gen(a: Uint8Array): Generator<number> { for (let j = 0; j < 3; j++) yield s13(a, j); }
show("generator", () => [...gen(a)].join());
function withDefault(a: Uint8Array, n = s14(a, 2)): number { let r = n; for (let j = 0; j < 2; j++) r = r + j; return r; }
show("default", () => withDefault(a) + withDefault(a, 1));
async function later(a: Uint8Array): Promise<number> { let r = 0; for (let j = 0; j < 3; j++) { await null; r = r + s13(a, j); } return r; }
later(a).then(async (r) => {
  out.push("async " + r);
  const m: any = await import("./loop-helper-still-reached.ts");
  out.push("import() " + m.own(a, 4) + m.other(a, 4) + m.default(a, 4));
  console.log(out.join("\n"));
});
