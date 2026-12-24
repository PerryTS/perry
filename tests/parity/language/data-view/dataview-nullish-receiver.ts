// A DataView or typed-array receiver that may be null/undefined: the read
// throws node's TypeError, and it throws BEFORE any argument runs code
// (ECMA-262 13.3.6.1 EvaluateCall: the member read's ToObject precedes the
// argument list). Optional chaining yields undefined.
function mk(n: number): DataView | null { return n >= 4 ? new DataView(new ArrayBuffer(n)) : null; }
function mku(n: number): DataView | undefined { return n >= 4 ? new DataView(new ArrayBuffer(n)) : undefined; }
const log: string[] = [];
function eff(v: number): number { log.push("arg" + v); return v; }
function rd(v: DataView | null, i: number): number { return v!.getUint32(i) ^ 0x5a5a; }
function rdu(v: DataView | undefined, i: number): number { return v!.getUint32(i) | 0; }
function rde(v: DataView | null, i: number): number { return v!.getUint32(eff(i)); }
function rdo(v: DataView | null, i: number): number | undefined { return v?.getUint32(i); }
function rdd(o: { v: DataView | null }, i: number): number { const { v } = o; return v!.getUint32(i) >>> 0; }
function ta(a: Uint8Array | undefined): number { return a!.length; }
function taOff(a: Float64Array | null): number { return a!.byteOffset; }
let k = 0;
function rdInc(v: DataView | null): number { return v!.getUint32(k++); }
function wr(v: DataView | null, o: number): void { v!.setUint32(o, eff(o + 100)); }
function wrLe(v: DataView | undefined, o: number, x: number): void { v!.setUint16(o, x, eff(1) > 0); }
const vo = { valueOf(): number { log.push("valueOf"); return 0; } };
function rdObj(v: DataView | null): number { return v!.getUint32(vo as any); }
function rdSum(v: DataView | null, a: any, b: number): number { return v!.getUint32(a + b); }
const big = mk(16)!;
big.setUint32(0, 0xdeadbeef);
big.setUint32(4, 7);
let s = 0;
for (let i = 0; i < 1000; i++) s = (s + rd(big, (i & 1) * 4)) | 0;
console.log(s);
console.log(rdu(mku(8), 0), rdo(big, 0), rdo(mk(1), 0), rdd({ v: big }, 0), ta(new Uint8Array(5)), taOff(new Float64Array(2)));
console.log(rdInc(big), k, rdObj(big), rdSum(big, vo, 4), log.join(","));
log.length = 0;
wr(big, 8);
wrLe(mku(8)!, 0, 513);
console.log(big.getUint32(8), log.join(","));
log.length = 0;
const fails: Array<[string, () => unknown]> = [
  ["rd", () => rd(mk(1), 0)],
  ["rdu", () => rdu(mku(1), 0)],
  ["rde", () => rde(mk(1), 3)],
  ["rdd", () => rdd({ v: mk(2) }, 0)],
  ["ta", () => ta(undefined)],
  ["taOff", () => taOff(null)],
  ["rdInc", () => rdInc(null)],
  ["wr", () => wr(null, 0)],
  ["wrLe", () => wrLe(undefined, 0, 1)],
  ["rdObj", () => rdObj(null)],
  ["rdSum", () => rdSum(null, vo, 1)],
];
for (const [name, f] of fails) {
  try { console.log(name, f()); } catch (e: any) { console.log(name, e.constructor.name, e.message); }
}
for (let i = 0; i < 3; i++) {
  try { rde(i === 1 ? big : null, 4); } catch (e: any) { console.log("loop", i, e.constructor.name); }
}
console.log("k", k, "log", log.join(","));
// A detached buffer behind the same sites keeps its own error.
const ab = new ArrayBuffer(8);
const dv = new DataView(ab);
console.log(rd(dv, 0));
(ab as any).transfer();
try { rd(dv, 0); } catch (e: any) { console.log("detached", e.constructor.name); }
