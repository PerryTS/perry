// Every binary, compound and relational operator evaluates each operand
// expression exactly once, left before right, whatever lowering it takes:
// constant or non-constant right operand; int, double or unknown operands.
// (`this.b |= s[this.p++] << this.c` advanced p by 2 when a native i32
// lowering emitted the left operand, gave up on the right one, and the
// generic lowering emitted the left operand again.)

let log: string[] = [];
function note(s: string): void { log.push(s); }

class R {
  p = 0; b = 0; c = 0; d = 1.5; u: any = 3;
  readonly s: Uint8Array;
  readonly f: Float64Array;
  readonly m: any[];
  constructor(s: Uint8Array, f: Float64Array, m: any[]) { this.s = s; this.f = f; this.m = m; }
  shl(): void { const s = this.s; this.b |= s[this.p++] << this.c; }
  shlAssign(): void { const s = this.s; this.b = this.b | (s[this.p++] << this.c); }
  shlConst(): void { const s = this.s; this.b |= s[this.p++] << 0; }
  shr(): void { this.b = this.b | (this.s[this.p++] >> this.c); }
  ushr(): void { this.b = this.b | (this.s[this.p++] >>> this.c); }
  and(): void { this.b = this.b | (this.s[this.p++] & this.u); }
  xor(): void { this.b = this.b ^ (this.s[this.p++] ^ this.u); }
  or(): void { this.b = this.b + (this.s[this.p++] | this.u); }
  add(): void { this.b = this.b + (this.s[this.p++] + this.d); }
  sub(): void { this.b = this.b + (this.s[this.p++] - this.u); }
  mul(): void { this.b = this.b + (this.s[this.p++] * this.d); }
  div(): void { this.b = this.b + (this.s[this.p++] / this.u); }
  mod(): void { this.b = this.b + (this.s[this.p++] % this.u); }
  pow(): void { this.b = this.b + (this.s[this.p++] ** this.c); }
  fshl(): void { this.b = this.b | (this.f[this.p++] << this.c); }
  fadd(): void { this.b = this.b + (this.f[this.p++] + this.u); }
  fmod(): void { this.b = this.b + (this.f[this.p++] % this.u); }
  mshl(): void { this.b = this.b | (this.m[this.p++] << this.c); }
  madd(): void { this.b = this.b + (this.m[this.p++] + this.u); }
  lt(): boolean { return this.s[this.p++] < this.u; }
  le(): boolean { return this.s[this.p++] <= this.d; }
  gt(): boolean { return this.f[this.p++] > this.u; }
  ge(): boolean { return this.m[this.p++] >= this.c; }
  eq(): boolean { return this.s[this.p++] === this.u; }
  ne(): boolean { return this.s[this.p++] != this.u; }
  ltc(): boolean { return this.s[this.p++] < this.c; }
  lec(): boolean { return this.f[this.p++] <= this.d; }
  eqc(): boolean { return this.s[this.p++] === this.c; }
  nec(): boolean { return this.s[this.p++] !== this.d; }
  addc(): void { this.b = this.b + (this.s[this.p++] + this.c); }
  subc(): void { this.b = this.b + (this.f[this.p++] - this.d); }
  shlb(): void { this.b = this.b | (this.s[this.p++] << this.b); }
  cshl(): void { this.s[this.p++] <<= this.c; }
  cshr(): void { this.s[this.p++] >>= this.u; }
  cushr(): void { this.f[this.p++] >>>= this.u; }
  cor(): void { this.s[this.p++] |= this.u; }
  cadd(): void { this.f[this.p++] += this.u; }
  cmod(): void { this.f[this.p++] %= this.u; }
  cpow(): void { this.m[this.p++] **= this.c; }
}

const names = [
  "shl", "shlAssign", "shlConst", "shr", "ushr", "and", "xor", "or", "add", "sub", "mul", "div", "mod", "pow",
  "fshl", "fadd", "fmod", "mshl", "madd", "lt", "le", "gt", "ge", "eq", "ne", "ltc", "lec", "eqc", "nec", "addc", "subc", "shlb",
  "cshl", "cshr", "cushr", "cor", "cadd", "cmod", "cpow",
];
for (const name of names) {
  const r: any = new R(new Uint8Array([1, 2, 4, 8]), new Float64Array([1.5, 2.5, 4.5]), [3, "5", 7]);
  const out = r[name]();
  console.log(name, r.p, r.b, out, r.s[0], r.s[1], r.f[0], r.f[1], String(r.m[0]));
}
function direct(): void {
  const r = new R(new Uint8Array([1, 2, 4, 8]), new Float64Array([1.5, 2.5]), [3, 5]);
  r.shl(); r.shr(); r.fshl(); r.cshl(); r.mshl();
  console.log("direct", r.p, r.b, r.s[0], r.s[1], r.s[2], r.s[3]);
}
direct();

function typed(s: Uint8Array, f: Float64Array, k: number, x: number): string {
  let p = 0;
  const a = s[p++] << k;
  const b = s[p++] >>> x;
  const c = f[p++] % k;
  const d = s[p++] < x;
  const e = (s[p++] | 0) + k;
  return [p, a, b, c, d, e].join(" ");
}
console.log("typed", typed(new Uint8Array([1, 2, 4, 8, 16, 32]), new Float64Array([1.5, 2.5, 3.5, 4.5]), 1, 2));

// Free-standing operands: a counter and getters that log.
let i = 0;
const box = {
  get v(): number { note("get v"); return 6; },
  get k(): number { note("get k"); return 1; },
};
const u8 = new Uint8Array([3, 5, 9, 17]);
function next(): number { note("next " + i); return u8[i++]; }
function shift(): number { note("shift"); return 2; }
const objs: any = { a: 1 };
class K {}
const kInst = new K();

function pair(label: string, v: unknown): void { console.log(label, String(v), i, log.join(",")); log = []; i = 0; }
let k: any = 1;
const ops: [string, () => unknown][] = [
  ["<<", () => next() << shift()], [">>", () => next() >> k], [">>>", () => next() >>> box.k],
  ["**", () => next() ** shift()], ["%", () => next() % box.k], ["/", () => next() / shift()],
  ["*", () => box.v * next()], ["+", () => next() + box.v], ["-", () => u8[i++] - box.k],
  ["&", () => u8[i++] & box.v], ["|", () => box.v | u8[i++]], ["^", () => u8[i++] ^ shift()],
  ["<", () => u8[i++] < box.v], ["<=", () => box.v <= u8[i++]], [">", () => u8[i++] > k],
  [">=", () => next() >= shift()], ["==", () => u8[i++] == box.k], ["!=", () => next() != k],
  ["===", () => u8[i++] === box.v], ["!==", () => box.k !== u8[i++]],
  ["in", () => (note("key"), "a") in (note("obj"), objs)],
  ["instanceof", () => (note("lhs"), kInst) instanceof (note("rhs"), K)],
  ["`${}`", () => `${next()}-${box.v}`], ["str+", () => "s" + next() + box.v],
  ["<<k", () => u8[i++] << k], ["<<0", () => u8[i++] << 0], [">>>0", () => u8[i++] >>> 0],
];
for (const [label, f] of ops) pair(label, f());

// Compound assignment: the target's subexpressions run once.
const arr = [1, 2, 3, 4, 5, 6, 7, 8];
const tgt = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]);
const flt = new Float64Array([1.5, 2.5, 3.5, 4.5]);
function idx(): number { note("idx " + i); return i++; }
const compounds: [string, () => void][] = [
  ["a[i++] <<= k", () => { arr[i++] <<= k; }], ["a[i++] >>= shift()", () => { arr[i++] >>= shift(); }],
  ["a[idx()] >>>= box.k", () => { arr[idx()] >>>= box.k; }], ["a[idx()] **= 2", () => { arr[idx()] **= 2; }],
  ["t[i++] <<= k", () => { tgt[i++] <<= k; }], ["t[idx()] |= box.v", () => { tgt[idx()] |= box.v; }],
  ["t[idx()] %= shift()", () => { tgt[idx()] %= shift(); }], ["f[i++] += box.v", () => { flt[i++] += box.v; }],
  ["f[idx()] /= k", () => { flt[idx()] /= k; }], ["f[idx()] -= shift()", () => { flt[idx()] -= shift(); }],
  ["f[idx()] *= 3", () => { flt[idx()] *= 3; }], ["o[key] ^= k", () => { (objs as any)[(note("okey"), "a")] ^= k; }],
];
for (const [label, f] of compounds) { f(); pair(label, ""); }
console.log(arr.join(","), Array.from(tgt).join(","), Array.from(flt).join(","), objs.a);
