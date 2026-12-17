// A function whose last return is a whole-number literal returns an integer
// only if every return does, including the ones nested in loops, try, switch
// and labeled statements. Each result is stored in a local before printing,
// since the i32 slot is what a wrongly integer-typed call fills (#16811).

function forLoop(a: number): number {
  for (let i = 0; i < 2; i = i + 1) {
    if (a > 0.1) { return 0.25; }
  }
  return 1.0;
}

function whileLoop(a: number): number {
  let i = 0;
  while (i < 3) {
    if (a > 0.1) return 0.5;
    i = i + 1;
  }
  return 1;
}

function doWhile(a: number): number {
  do {
    if (a > 0.1) return -1.75;
  } while (a < 0);
  return 2;
}

function nested(a: number): number {
  for (let i = 0; i < 2; i++) {
    for (let j = 0; j < 2; j++) {
      if (i + j + a > 1.5) return i + j + 0.125;
    }
  }
  return 3;
}

function labeled(a: number): number {
  outer: for (let i = 0; i < 2; i++) {
    for (let j = 0; j < 2; j++) {
      if (a < 0) break outer;
      if (j > 0) return 0.75;
    }
  }
  return 4;
}

function viaSwitch(a: number): number {
  switch (a) {
    case 1: return 1.5;
    case 2: return 2;
  }
  return 0;
}

function viaTry(a: number): number {
  try {
    if (a > 0) return a / 4;
  } catch (e) {
    return 6;
  }
  return 5;
}

function viaCatch(a: number): number {
  try {
    if (a > 0) throw new Error("x");
  } catch (e) {
    return 0.0625;
  }
  return 7;
}

function viaFinally(a: number): number {
  try {
    a = a + 1;
  } finally {
    if (a > 1) return 8.5;
  }
  return 8;
}

// All-integer returns at every depth: still integers.
function allWhole(a: number): number {
  for (let i = 0; i < 2; i++) {
    if (a > i) return (a * 3) | 0;
  }
  return 9;
}

const r1 = forLoop(1.0);
const r1w = forLoop(0);
const r2 = whileLoop(1);
const r3 = doWhile(1);
const r4 = nested(1);
const r5 = labeled(1);
const r5w = labeled(-1);
const r6 = viaSwitch(1);
const r6w = viaSwitch(2);
const r7 = viaTry(1);
const r8 = viaCatch(1);
const r9 = viaFinally(1);
const r10 = allWhole(1.5);
const r10w = allWhole(-1);
console.log(r1, r1w, r2, r3, r4, r5, r5w);
console.log(r6, r6w, r7, r8, r9, r10, r10w);

let acc = 0;
for (let k = 0; k < 4; k++) {
  const v = forLoop(k);
  acc = acc + v;
}
console.log("acc", acc);
console.log("inline", forLoop(1.0) + 0.0, "" + nested(1));

// Other whole-number last returns, from the issue's extended list. Each also
// returns 0.25 from inside a construct.
const NONE = -1;
function zeroPointZero(a: number): number {
  for (const q in { x: 1 }) { if (a > 0.1) return 0.25; }
  return 0.0;
}
function minusOne(a: number): number {
  blk: { if (a < -5) break blk; if (a > 0.1) return 0.25; }
  return -1;
}
function parenZero(a: number): number {
  switch (a > 0 ? 1 : 2) { case 1: if (a > 0.1) return 0.25; break; }
  return (0);
}
function ternary(a: number): number {
  try { throw new Error("x"); } catch (e) { if (a > 0.1) return 0.25; }
  return a > 5 ? 1 : 0;
}
function bitOr(a: number): number {
  do { if (a > 0.1) return 0.25; } while (a < 0);
  return a | 0;
}
function shiftRight(a: number): number {
  let i = 0;
  while (i < 3) { if (a > 0.1) return 0.25; i = i + 1; }
  return a >> 1;
}
function moduleConst(a: number): number {
  for (let i = 0; i < 2; i++) { if (a > 0.1) return 0.25; }
  return NONE;
}
// No return outside the loop at all.
function noVisibleReturn(a: number): number {
  while (true) { if (a > 0.1) return 0.25; if (a < -100) break; }
}
// `return g()` of an affected g, from a top-level function.
function forwards(a: number): number {
  return forLoop(a);
}
// The same body as forLoop in forms that never took the integer path.
const arrowForm = (a: number): number => {
  for (let i = 0; i < 2; i = i + 1) { if (a > 0.1) { return 0.25; } }
  return 1.0;
};
class Holder {
  m(a: number): number {
    for (let i = 0; i < 2; i = i + 1) { if (a > 0.1) { return 0.25; } }
    return 1.0;
  }
}

const extended: Array<(a: number) => number> = [
  zeroPointZero, minusOne, parenZero, ternary, bitOr, shiftRight,
  moduleConst, noVisibleReturn, forwards, arrowForm,
];
const e1 = zeroPointZero(1.5);
const e2 = minusOne(1.5);
const e3 = parenZero(1.5);
const e4 = ternary(1.5);
const e5 = bitOr(1.5);
const e6 = shiftRight(1.5);
const e7 = moduleConst(1.5);
const e8 = noVisibleReturn(1.5);
const e9 = forwards(1.5);
const e10 = arrowForm(1.5);
const e11 = new Holder().m(1.5);
console.log("const", e1, e2, e3, e4, e5, e6, e7, e8, e9, e10, e11);
let s1 = 0;
s1 = zeroPointZero(1.5);
let s2 = 0;
s2 = ternary(1.5);
let s3 = 0;
s3 = noVisibleReturn(1.5);
let s4 = 0;
s4 = forwards(1.5);
console.log("assign", s1, s2, s3, s4);
function viaReturn(a: number): number { return moduleConst(a); }
function viaReturn2(a: number): number { return shiftRight(a); }
const t1 = viaReturn(1.5);
const t2 = viaReturn2(1.5);
console.log("return", t1, t2);
console.log("whole", minusOne(0), parenZero(0), ternary(0), bitOr(0), moduleConst(0));
console.log("indirect", extended.map((f) => f(1.5)).join(" "));

// Falling off the end yields undefined, and a whole number past 2^31 does not
// fit the i32 slot.
function fallsOff(a: number): number { while (true) { if (a > 0) return 1; break; } }
function oneCase(a: number): number { switch (a) { case 1: return 1; } }
function pastI32(a: number): number {
  for (let i = 0; i < 2; i++) { if (a > 0) return 3000000000; }
  return 1;
}
const u1 = fallsOff(-1);
const u2 = oneCase(2);
let u3 = 0;
u3 = fallsOff(-1);
const big = pastI32(1);
console.log("end", u1, u2, u3, fallsOff(1), oneCase(1));
console.log("past i32", big);
