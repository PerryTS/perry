// Integer proofs must not admit a value that can be -0: an int32 slot
// cannot hold the sign of zero. Each form below yields -0 for some
// iteration (spec Number::multiply, Number::unaryMinus, Number::remainder,
// Number::divide, Math.round/ceil/trunc), and the ToInt32 forms that clear
// it must keep their integer form.

// A comparison over the parameter makes it a candidate for a raw int32 entry.
function inv(limit: number): number {
  let s = 0;
  for (let j = 0; j < 3; j++) {
    if (j < limit) s += 1;
  }
  return s + 1 / limit;
}

function show(tag: string, v: number): void {
  console.log(tag, Object.is(v, -0), 1 / v, inv(v));
}

let out = "";
for (let i = 0; i < 2; i++) {
  const v = i * -1;
  out += inv(v) + " ";
}
console.log("repro", out);

for (let i = 0; i < 2; i++) {
  const a = i * -1;
  const b = -1 * i;
  const c = -i;
  const d = i * -3 * 2;
  const e = (i - 1) * i;
  console.log("mul", 1 / a, 1 / b, inv(a), inv(b));
  console.log("neg", 1 / c, inv(c), Object.is(c, -0));
  console.log("chain", 1 / d, inv(d), 1 / e, inv(e));
  show("a", a);
  show("c", c);
}

for (let i = -2; i < 1; i++) {
  const p = i * 0;
  const q = 0 * i;
  const r = i * (i + 2);
  console.log("neg*0", i, 1 / p, 1 / q, 1 / r, inv(p), inv(r));
}

for (let i = 0; i < 2; i++) {
  const k = -1;
  const m = i * k;
  console.log("const k", 1 / m, inv(m));
}

for (let i = 0; i < 3; i++) {
  const n = i - 2;
  const x = n % 2;
  const y = (i - 2) % 1;
  console.log("rem", i, 1 / x, 1 / y, inv(x), inv(y));
}

for (let i = 0; i < 2; i++) {
  const n = i / -1;
  const t = Math.trunc((i - 0.5) * 0.9);
  const rd = Math.round(i - 0.4);
  const cl = Math.ceil(i - 0.5);
  console.log("div", 1 / n, inv(n));
  console.log("math", 1 / t, 1 / rd, 1 / cl, inv(t), inv(rd), inv(cl));
}

let z = -0;
for (let i = 0; i < 2; i++) {
  const w = z + i * 0;
  console.log("literal", 1 / z, 1 / w, inv(z), inv(w));
  z = -0;
}

for (let i = 0; i < 2; i++) {
  let acc = -0;
  for (let j = 0; j < i; j++) acc = acc + (j % 3);
  console.log("acc", 1 / acc, inv(acc));
}

// ToInt32 clears -0: these stay integers.
for (let i = 0; i < 2; i++) {
  const a = (i * -1) | 0;
  const b = -i | 0;
  const c = (i * -1) >> 0;
  const d = ((i - 2) % 2) | 0;
  console.log("toint32", 1 / a, 1 / b, 1 / c, 1 / d, inv(a), inv(b));
}

// Sums and differences of int32 values are never -0.
for (let i = 0; i < 2; i++) {
  const a = i - i;
  const b = 0 - i * 0;
  const c = -i + i;
  console.log("addsub", 1 / a, 1 / b, inv(a), inv(b), 1 / c);
}

// A positive multiplier over a non-negative counter is never -0.
let sum = 0;
for (let i = 0; i < 100; i++) {
  const s = i * 4;
  sum += s;
}
console.log("pos", sum, 1 / (0 * 4));

function scale(n: number, f: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s += i * f;
  return 1 / s;
}
console.log("param", scale(1, -1), scale(2, -1), scale(0, -1));

// A -0 literal is an integral Number but not an int32.
for (let i = -0; i < 2; i++) console.log("counter", 1 / i, inv(i));
const nz = -0;
for (let i = 0; i < 2; i++) {
  const w = nz + i;
  const u = nz;
  console.log("const -0", 1 / w, 1 / u, inv(w), inv(u));
}
const ints = [-0, 1, 2];
let isum = 0;
for (let i = 0; i < ints.length; i++) isum += ints[i];
console.log("array", 1 / ints[0], Object.is(ints[0], -0), isum, inv(ints[0]));
const fa = new Float64Array([-0, 1]);
const ia = new Int32Array([-0, 1]);
fa[1] = -0;
console.log("typed", 1 / fa[0], 1 / fa[1], 1 / ia[0]);
function acc2(n: number): number {
  let a = -0;
  for (let i = 0; i < n; i++) a = a + (i & 1);
  return a;
}
console.log("acc2", 1 / acc2(0), 1 / acc2(3), inv(acc2(0)));

// Number::remainder: a zero remainder takes the dividend sign, -0 included.
let rr = "";
for (let i = 0; i < 2; i++) {
  const a = i * -2;
  rr += Object.is(a, -0) + " " + Object.is(a % 2, -0) + "; ";
}
for (let i = 0; i < 2; i++) {
  const v = (i * -2) % 2;
  const w = (i - 4) % 2;
  const u = -0 % 3;
  rr += Object.is(v, -0) + " " + Object.is(w, -0) + " " + Object.is(u, -0) + " | ";
}
const kk = -4;
rr += Object.is(kk % 2, -0) + " " + Object.is(4 % -2, 0);
console.log("rem sign", rr);
