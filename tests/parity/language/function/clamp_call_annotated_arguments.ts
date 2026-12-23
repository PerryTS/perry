// clamp arguments whose annotation says number and whose value is not
function u8(v: number): number { if (v < 0) return 0; if (v > 255) return 255; return v | 0; }
function clamp(v: number, lo: number, hi: number): number { if (v < lo) return lo; if (v > hi) return hi; return v; }
const t = (f: () => any): any => { try { const r = f(); return typeof r + ":" + String(r); } catch (e) { return (e as Error).name; } };
const box: any[] = ["300", "7", undefined, null, 6n, true, {}, [400], 12.5];
class C { f: number = 1; static s: number = 1; u!: number; get g(): number { return this.f; } m(): number { return this.f; } }
interface I { n: number; o?: number }
function ret(i: number): number { return box[i]; }
async function ar(i: number): Promise<number> { return box[i]; }
function* gen(i: number): Generator<number> { yield box[i]; }
function viaParam(v: number): string { return t(() => u8(v)) + " " + t(() => clamp(v, 0, 9)); }
function deflt(v: number = box[0]): number { return u8(v); }
function rest(...v: number[]): number { return u8(v[0]); }
function direct(v: number): any { return u8(v); }
function directC(v: number): any { return clamp(v, 0, 9); }
let top: number = 1;
for (let i = 0; i < box.length; i++) {
  const c = new C(); c.f = box[i]; C.s = box[i]; top = box[i];
  const l: number = box[i], arr: number[] = [box[i]], o: I = { n: box[i] }, m = new Map<string, number>([["k", box[i]]]), tup: [number, number] = [box[i], 1];
  let cap: number = 0; const set = () => { cap = box[i]; }; set();
  console.log(i, t(() => u8(l)), t(() => u8(arr[0])), t(() => u8(o.n)), t(() => u8(o.o!)), t(() => u8(m.get("k")!)), t(() => u8(tup[0])), t(() => u8(cap)), t(() => u8(top)));
  console.log(i, t(() => u8(c.f)), t(() => u8(C.s)), t(() => u8(c.u)), t(() => u8(c.g)), t(() => u8(c.m())), t(() => u8(ret(i))), t(() => u8(gen(i).next().value)), t(() => u8(box[i] as number)));
  console.log(i, viaParam(box[i]), t(() => deflt(i ? box[i] : undefined as any)), t(() => rest(box[i])), t(() => direct(box[i])), t(() => directC(box[i])), t(() => u8(+l)), t(() => u8(l * 1)), t(() => u8(l + 1)), t(() => u8(-l)), t(() => u8(l - 1)), t(() => u8(i ? l : 3)), t(() => u8(l || 2)), t(() => u8(l ?? 2)));
  console.log(i, t(() => u8(Math.max(l, 1))), t(() => u8(Math.abs(l))), t(() => { let k: number = box[i]; return u8(k++); }), t(() => { let k: number = box[i]; return u8(++k); }), t(() => { let k: number = 5; k += l; return u8(k); }), t(() => clamp(3, l, 9)), t(() => clamp(3, 0, l)), t(() => clamp(l, l, l)), t(() => u8(arr.length ? arr.pop()! : 0)), t(() => u8(arr.reduce((a, b) => a + b, 0))));
}
ar(0).then((v) => console.log(t(() => u8(v)))); (async () => { console.log(t(() => 0), u8(await ar(1))); })();
for (const v of box as number[]) console.log(t(() => u8(v)), t(() => clamp(v, 0, 9)));
(box as number[]).forEach((v, i) => console.log(t(() => u8(v)), u8(i * 100), clamp(i, 2, 5)));
