// NEGZERO1: a value that may be -0 keeps an integer interval (I32) only when
// no use can observe the sign of its zero. Each function takes `i * -1`
// (-0 at i == 0), tests it with `|` (int demand: I32 is wanted) and hands it
// to a different use; the caller prints whether the result is -0. The
// controls at the end only absorb the sign.

function half(x: number): number { return (x | 0) === 7 ? 1 : x * 0.5 }
function mulHalf(x: number): number { if ((x | 0) === 7) return 1; return x * 0.5 }
function div2(x: number): number { if ((x | 0) === 7) return 1; return x / 2 }
function inv(x: number): number { if ((x | 0) === 7) return 1; return 1 / x }
function neg(x: number): number { if ((x | 0) === 7) return 1; return -x }
function plusNegZero(x: number): number { if ((x | 0) === 7) return 1; return x + -0 }
function maxNegZero(x: number): number { if ((x | 0) === 7) return 1; return Math.max(x, -0) }
function minZero(x: number): number { if ((x | 0) === 7) return 1; return Math.min(x, 0) }
function isNegZero(x: number): number { if ((x | 0) === 7) return 1; return Object.is(x, -0) ? 1 : 0 }
function floorHalf(x: number): number { if ((x | 0) === 7) return 1; return Math.floor(x * 0.5) }
function roundTenth(x: number): number { if ((x | 0) === 7) return 1; return Math.round(x * 0.1) }
function ceilHalf(x: number): number { if ((x | 0) === 7) return 1; return Math.ceil(x - 0.5) }
function field(x: number): number { if ((x | 0) === 7) return 1; const o = { p: 1 }; o.p = x * 0.5; return o.p }
function element(x: number): number { if ((x | 0) === 7) return 1; const a = [1]; a[0] = x * 0.5; return a[0] }
function id(y: number): number { return y }
function chain(x: number): number { if ((x | 0) === 7) return 1; return id(id(x)) * 0.5 }
function viaCall(x: number): number { if ((x | 0) === 7) return 1; return id(x * 0.5) }
function rem(x: number): number { if ((x | 0) === 7) return 1; const w = x % 2; return w * 0.5 }
function remNeg(x: number): number { if ((x | 0) === 7) return 1; return (x - 2) % 2 }
function f64(x: number): number { if ((x | 0) === 7) return 1; const t = new Float64Array(1); t[0] = x * 0.5; return t[0] }
function f32(x: number): number { if ((x | 0) === 7) return 1; const t = new Float32Array(1); t[0] = x; return t[0] }
function dv(x: number): number { if ((x | 0) === 7) return 1; const d = new DataView(new ArrayBuffer(8)); d.setFloat64(0, x); return d.getFloat64(0) }
function tmpl(x: number): string { if ((x | 0) === 7) return "7"; return `${x * 0.5}` }
function json(x: number): string { if ((x | 0) === 7) return "7"; return JSON.stringify([x * 0.5]) }
function sign(x: number): number { if ((x | 0) === 7) return 1; return Math.sign(x) }
function atan(x: number): number { if ((x | 0) === 7) return 1; return Math.atan2(x, -1) }

function show(name: string, o: (number | string)[]): void {
  console.log(name + ": " + o.map((r) => (typeof r === "string" ? r : Object.is(r, -0) ? "-0" : String(r))).join(" "));
}
// Each function is called directly with `i * -1`: the facts see every call.
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(half(i * -1)); show("half", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(mulHalf(i * -1)); show("mulHalf", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(div2(i * -1)); show("div2", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(inv(i * -1)); show("inv", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(neg(i * -1)); show("neg", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(plusNegZero(i * -1)); show("plusNegZero", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(maxNegZero(i * -1)); show("maxNegZero", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(minZero(i * -1)); show("minZero", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(isNegZero(i * -1)); show("isNegZero", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(floorHalf(i * -1)); show("floorHalf", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(roundTenth(i * -1)); show("roundTenth", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(ceilHalf(i * -1)); show("ceilHalf", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(field(i * -1)); show("field", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(element(i * -1)); show("element", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(chain(i * -1)); show("chain", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(viaCall(i * -1)); show("viaCall", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(rem(i * -1)); show("rem", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(remNeg(i * -1)); show("remNeg", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(f64(i * -1)); show("f64", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(f32(i * -1)); show("f32", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(dv(i * -1)); show("dv", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(tmpl(i * -1)); show("tmpl", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(json(i * -1)); show("json", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(sign(i * -1)); show("sign", o); }
{ const o: (number | string)[] = []; for (let i = 0; i < 3; i++) o.push(atan(i * -1)); show("atan", o); }

// Direct calls in a loop test of their own.
let d = "";
for (let i = 0; i < 3; i++) d += Object.is(half(i * -1), -0) + " ";
console.log("direct half: " + d);
let e = "";
for (let i = 0; i < 3; i++) {
  const v = i * -1;
  e += Object.is(v * 0.5, -0) + " " + Object.is(-v * 2, -0) + " " + (1 / Math.floor(v * 0.25) < 0) + "; ";
}
console.log("inline: " + e);
const z = 0 * -1;
console.log("0 * -1: " + Object.is(z, -0) + " " + Object.is(z * 0.5, -0) + " " + (1 / z));
const lit = -0;
console.log("-0 literal: " + Object.is(lit, -0) + " " + (1 / lit));
console.log("round/ceil: " + Object.is(Math.round(-0.4), -0) + " " + Object.is(Math.ceil(-0.5), -0) + " " + Object.is(Math.trunc(-0.9), -0));

// Controls: only absorbing uses; the results are the same with or without the sign.
let c = 0;
for (let i = 0; i < 3; i++) {
  const v = i * -1;
  c += (v | 0) + (v >>> 0) + ([1, 2, 3][-v] ?? 0) + (v < -1 ? 1 : 0) + (v === 0 ? 1 : 2);
  c += v + 1 + Math.abs(v) + (v * 0.5 < 1 ? 1 : 0);
}
let s = 0;
for (let x = 0; x < 10; x++) s += x + 1;
console.log("controls: " + c + " " + s);
