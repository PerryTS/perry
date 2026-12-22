// `(undefined).toString(radix)` throws: the member read on a nullish receiver
// is a TypeError before any argument runs. The receivers are elements read
// past the end of a BigInt view and of other typed or plain arrays, elements
// passed through functions, and plain `undefined` and `null`.
// Each line prints a label and what one form gives for an element past the end.
function show(label: string, f: () => unknown): void {
  let s: string;
  try { const v = f(); s = typeof v + ":" + String(v); } catch (e) { s = (e as Error).name; }
  console.log(label + " " + s);
}
const mu = new BigUint64Array(4);
const mi = new BigInt64Array(4);
mu[1] = 255n; mi[1] = -255n;
function u(k: number, r: number): void {
  const a = new BigUint64Array(4); a[1] = 255n;
  const t = "u" + k + " ";
  show(t + "const16", () => { const b = new BigUint64Array(4); b[1] = 255n; const v = b[k]; return v.toString(16); });
  { let s; try { const v = a[k]; s = v.toString(16); } catch (e) { s = (e as Error).name; } console.log(t + "in const16 " + s); }
  { let s; try { let v = a[k]; s = v.toString(16); } catch (e) { s = (e as Error).name; } console.log(t + "in let16 " + s); }
  { let s; try { var w = a[k]; s = w.toString(16); } catch (e) { s = (e as Error).name; } console.log(t + "in var16 " + s); }
  { let s; try { let v = 1n; v = a[k]; s = v.toString(16); } catch (e) { s = (e as Error).name; } console.log(t + "in reassigned16 " + s); }
  { let s; try { const v: bigint = a[k]; s = v.toString(16); } catch (e) { s = (e as Error).name; } console.log(t + "in annotated16 " + s); }
  { let s; try { const v = a[k]; s = v.toString(); } catch (e) { s = (e as Error).name; } console.log(t + "in noradix " + s); }
  { let s; try { const v = a[k]; s = v.toString(undefined); } catch (e) { s = (e as Error).name; } console.log(t + "in undefradix " + s); }
  { let s; try { const v = a[k]; s = v.toString(10); } catch (e) { s = (e as Error).name; } console.log(t + "in 10 " + s); }
  { let s; try { const v = a[k]; s = v.toString(2); } catch (e) { s = (e as Error).name; } console.log(t + "in 2 " + s); }
  { let s; try { const v = a[k]; s = v.toString(36); } catch (e) { s = (e as Error).name; } console.log(t + "in 36 " + s); }
  { let s; try { const v = a[k]; s = v.toString(37); } catch (e) { s = (e as Error).name; } console.log(t + "in 37 " + s); }
  { let s; try { const v = a[k]; s = v.toString(r); } catch (e) { s = (e as Error).name; } console.log(t + "in dynradix " + s); }
  { let s; try { const v = a[k]; s = v.toLocaleString(); } catch (e) { s = (e as Error).name; } console.log(t + "in locale " + s); }
  { let s; try { const v = a[k]; s = String(v.valueOf()); } catch (e) { s = (e as Error).name; } console.log(t + "in valueOf " + s); }
  { let s; try { const v = a[k]; s = String(v?.toString(16)); } catch (e) { s = (e as Error).name; } console.log(t + "in opt16 " + s); }
  { let s; try { const v = a[k]; s = String(v?.toString()); } catch (e) { s = (e as Error).name; } console.log(t + "in opt " + s); }
  { let s; try { s = a[k].toString(16); } catch (e) { s = (e as Error).name; } console.log(t + "in direct16 " + s); }
  { let s; try { s = a[k].toString(r); } catch (e) { s = (e as Error).name; } console.log(t + "in directdyn " + s); }
  { let s; try { s = a[k].toString(); } catch (e) { s = (e as Error).name; } console.log(t + "in direct " + s); }
  { let s; try { s = a[k].toLocaleString(); } catch (e) { s = (e as Error).name; } console.log(t + "in directlocale " + s); }
  { let s; try { s = String(a[k].valueOf()); } catch (e) { s = (e as Error).name; } console.log(t + "in directvalueOf " + s); }
  { let s; try { s = String(a[k]?.toString(16)); } catch (e) { s = (e as Error).name; } console.log(t + "in directopt16 " + s); }
  { let s; try { s = String((a[k] as any).constructor === BigInt); } catch (e) { s = (e as Error).name; } console.log(t + "in ctor " + s); }
  { let s; try { s = mu[k].toString(16); } catch (e) { s = (e as Error).name; } console.log(t + "mod direct16 " + s); }
  { let s; try { const v = mu[k]; s = v.toString(16); } catch (e) { s = (e as Error).name; } console.log(t + "mod const16 " + s); }
  { let s; try { const v = a[k]; s = String(v) + `${v}` + typeof v + (v === undefined) + (v == null) + (v ? 1 : 0); } catch (e) { s = (e as Error).name; } console.log(t + "in observe " + s); }
  { let s; try { const v = a[k]; s = String(v + 1n); } catch (e) { s = (e as Error).name; } console.log(t + "in add " + s); }
  { let s; try { const v = a[k]; s = String(-v) ; } catch (e) { s = (e as Error).name; } console.log(t + "in neg " + s); }
  { let s; try { const v = a[k]; s = String(v < 5n) + (v > 5n) + (v === 255n) + (v == 255n) + (v !== 255n); } catch (e) { s = (e as Error).name; } console.log(t + "in cmp " + s); }
  { let s; try { const v = a[k]; s = String(Number(v)); } catch (e) { s = (e as Error).name; } console.log(t + "in Number " + s); }
  { let s; try { const v = a[k]; s = String(BigInt(v)); } catch (e) { s = (e as Error).name; } console.log(t + "in BigInt " + s); }
  { let s; try { const v = a[k] ?? 7n; s = v.toString(16); } catch (e) { s = (e as Error).name; } console.log(t + "in nullish " + s); }
  { let s; try { const v = a.at(k)!; s = v.toString(16); } catch (e) { s = (e as Error).name; } console.log(t + "in at16 " + s); }
}
function i(k: number, r: number): void {
  const a = new BigInt64Array(4); a[1] = -255n;
  const t = "i" + k + " ";
  { let s; try { const v = a[k]; s = v.toString(16); } catch (e) { s = (e as Error).name; } console.log(t + "in const16 " + s); }
  { let s; try { let v = a[k]; s = v.toString(16); } catch (e) { s = (e as Error).name; } console.log(t + "in let16 " + s); }
  { let s; try { const v = a[k]; s = v.toString(); } catch (e) { s = (e as Error).name; } console.log(t + "in noradix " + s); }
  { let s; try { const v = a[k]; s = v.toString(r); } catch (e) { s = (e as Error).name; } console.log(t + "in dynradix " + s); }
  { let s; try { const v = a[k]; s = v.toLocaleString(); } catch (e) { s = (e as Error).name; } console.log(t + "in locale " + s); }
  { let s; try { const v = a[k]; s = String(v.valueOf()); } catch (e) { s = (e as Error).name; } console.log(t + "in valueOf " + s); }
  { let s; try { s = a[k].toString(16); } catch (e) { s = (e as Error).name; } console.log(t + "in direct16 " + s); }
  { let s; try { s = mi[k].toString(16); } catch (e) { s = (e as Error).name; } console.log(t + "mod direct16 " + s); }
}
function pass(v: bigint): string { return v.toString(16); }
function passAny(v: any): string { return v.toString(16); }
function passU(v: bigint | undefined): string { return (v as bigint).toString(16); }
function passPlain(v: bigint): string { return v.toString(); }
function passLocale(v: bigint): string { return v.toLocaleString(); }
function get(a: BigUint64Array, k: number): bigint { return a[k]; }
function opt(v?: bigint): string { return v!.toString(16); }
class C { f: bigint; constructor(v: bigint) { this.f = v; } hex(): string { return this.f.toString(16); } }
for (const k of [1, 9, -1, 4, 1.5]) { u(k, 16); i(k, 16); }
for (const k of [1, 9]) {
  show("pass " + k, () => pass(mu[k]));
  show("passAny " + k, () => passAny(mu[k]));
  show("passU " + k, () => passU(mu[k]));
  show("passPlain " + k, () => passPlain(mu[k]));
  show("passLocale " + k, () => passLocale(mu[k]));
  show("get " + k, () => get(mu, k).toString(16));
  show("field " + k, () => new C(mu[k]).hex());
  show("arrow16 " + k, () => mu[k].toString(16));
  show("arrow " + k, () => mu[k].toString());
  show("map " + k, () => [mu[k]].map((x) => x.toString(16))[0]);
}
show("opt", () => opt());
{ let w: bigint; show("unassigned", () => (w as any).toString(16)); }
function uninit(c: boolean): string { var w!: bigint; if (c) w = 5n; return w.toString(16); }
show("uninit f", () => uninit(false)); show("uninit t", () => uninit(true));
// other primitives through the same radix form
const f64 = new Float64Array(2), u32 = new Uint32Array(2); u32[1] = 255;
function n16(k: number): string { return u32[k].toString(16); }
function n16v(k: number): string { const v = u32[k]; return v.toString(16); }
function n16f(k: number): string { const v = f64[k]; return v.toString(2); }
const narr: number[] = [255];
function na(k: number): string { const v = narr[k]; return v.toString(16); }
function nd(k: number): string { return narr[k].toString(16); }
function nfix(k: number): string { return narr[k].toFixed(2); }
const barr: bigint[] = [255n];
function ba(k: number): string { const v = barr[k]; return v.toString(16); }
function bd(k: number): string { return barr[k].toString(16); }
function nul(v: any): string { return v.toString(16); }
for (const k of [0, 1, 5]) {
  show("n16 " + k, () => n16(k)); show("n16v " + k, () => n16v(k)); show("n16f " + k, () => n16f(k));
  show("na " + k, () => na(k)); show("nd " + k, () => nd(k)); show("nfix " + k, () => nfix(k)); show("ba " + k, () => ba(k)); show("bd " + k, () => bd(k));
}
show("null", () => nul(null)); show("undef", () => nul(undefined)); show("true", () => nul(true)); show("obj", () => nul({}));
show("proto", () => nul(Object.create({ toString(r: number) { return "r" + r; } })));
