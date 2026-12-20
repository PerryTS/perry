// R-SUM-GUARD on a module binding: a test `g + n > C` (the stream-base guard
// of a deflate window) bounds `g` for the code it guards, until the first
// step that may run other code, and across an `if` whose one arm ends with a
// write of `g`. Every row below would print a wrong sum if a bound outlived
// its kill: the value read is then far outside it.
const W = 32768;
const LIMIT = 0x7fffffff - W;
const table = new Int32Array(64);
let next = W + 1;
let base = W + 1;

// The guarded stream start: reset on overflow, then take the base.
function start(n: number): number {
  if (next + n > LIMIT) {
    table.fill(0);
    next = W + 1;
  }
  base = next;
  next += n + W;
  return base;
}
function key(pos: number): number {
  const b = base;
  const k = pos + b;
  table[pos & 63] = k;
  return table[pos & 63] - b;
}
let acc = 0;
for (let i = 0; i < 70000; i++) {
  const b = start(40000 + (i & 1023));
  acc = (acc + key(i) + (b & 7)) | 0;
  if (b + 40000 + 1023 > LIMIT) throw new Error("base past the limit " + b);
}
console.log("start", acc, base, next);

// Kills between the guard and the read. Each row has its own binding, an
// integer bounded below, and reads it into an integer consumer (`| 0`).
const big = 1099511627776;
let a1 = 1;
function bump1(): void { a1 = big + 1; }
function afterCall(n: number): number {
  if (a1 + n > 1000) return -1;
  bump1();
  const v = a1;
  return (v | 0) + v;
}
console.log("call", afterCall(5));
let a2 = 7;
function afterWrite(n: number): number {
  if (a2 + n > 1000) return -1;
  a2 = a2 * 1000000000;
  const v = a2;
  return (v | 0) + v;
}
console.log("write", afterWrite(5));
let a3 = 1;
const holder = {
  get poke(): number {
    a3 = big + 3;
    return 0;
  },
};
function afterGetter(n: number, o: { poke: number }): number {
  if (a3 + n > 1000) return -1;
  const z = o.poke;
  const v = a3;
  return (v | 0) + v + z;
}
console.log("getter", afterGetter(5, holder));
let a4 = 1;
function afterPrimitive(n: number, o: any): number {
  if (a4 + n > 1000) return -1;
  const z = o + 1;
  const v = a4;
  return (v | 0) + v + z;
}
console.log("toprim", afterPrimitive(5, { valueOf() { a4 = big + 4; return 1; } }));
// The offset itself converts after the binding was read: its valueOf writes it.
let a5 = 1;
function offsetObject(n: any): number {
  if (a5 + n > 1000) return -1;
  const v = a5;
  return (v | 0) + v;
}
console.log("offset", offsetObject(3), offsetObject({ valueOf() { a5 = big + 5; return 0; } }));
let a6 = 1;
function inTry(n: number): number {
  let r = 0;
  if (a6 + n > 1000) return -1;
  try {
    a6 = big + 6;
    throw new Error("x");
  } catch {
    const v = a6;
    r = (v | 0) + v;
  } finally {
    const w = a6;
    r += w | 0;
  }
  return r;
}
console.log("try", inTry(5));
let a7 = 1;
function bump7(): void { a7 += big; }
function inLoop(n: number): number {
  let r = 0;
  if (a7 + n > 1000) return -1;
  for (let i = 0; i < 2; i++) {
    const v = a7;
    r += (v | 0) + v;
    bump7();
  }
  return r;
}
console.log("loop", inLoop(5));
let a8 = 1;
function viaIndirect(n: number, f: () => void): number {
  if (a8 + n > 1000) return -1;
  f();
  const v = a8;
  return (v | 0) + v;
}
console.log("indirect", viaIndirect(5, () => { a8 = big + 8; }));
let a9 = 1;
function viaNew(n: number): number {
  if (a9 + n > 1000) return -1;
  new (class { constructor() { a9 = big + 9; } })();
  const v = a9;
  return (v | 0) + v;
}
console.log("new", viaNew(5));
let a10 = 1;
function viaTemplate(n: number, o: object): number {
  if (a10 + n > 1000) return -1;
  const s = `${o}`;
  const v = a10;
  return (v | 0) + v + s.length;
}
console.log("template", viaTemplate(5, { toString() { a10 = big + 10; return "ab"; } }));
let a11 = 1;
async function viaAwait(n: number): Promise<number> {
  if (a11 + n > 1000) return -1;
  await null;
  const v = a11;
  return (v | 0) + v;
}
let a12 = 1;
function* viaYield(n: number): Generator<number, number, void> {
  if (a12 + n > 1000) return -1;
  yield 0;
  const v = a12;
  return (v | 0) + v;
}
const it = viaYield(5);
it.next();
a12 = big + 12;
console.log("yield", it.next().value);
const pending = viaAwait(5);
a11 = big + 11;
pending.then((v) => console.log("await", v));

// An `if` that does not leave: the arm's last step must be the write.
let b1 = 5000;
function bumpB1(): void { b1 = big + 21; }
function armThenCall(n: number): number {
  if (b1 + n > 1000) {
    b1 = 1;
    bumpB1();
  }
  const v = b1;
  return (v | 0) + v;
}
console.log("arm-call", armThenCall(5));
let b2 = 5000;
function bumpB2(): void { b2 = big + 22; }
function armNested(n: number, again: boolean): number {
  if (b2 + n > 1000) {
    if (again) {
      b2 = 2;
      bumpB2();
    }
    b2 = b2 + 0;
  }
  const v = b2;
  return (v | 0) + v;
}
console.log("arm-nested", armNested(5, true));
let b3 = 1;
function bumpB3(): void { b3 = big + 23; }
function armElse(n: number): number {
  if (b3 + n > 1000) {
    b3 = 1;
  } else {
    bumpB3();
  }
  const v = b3;
  return (v | 0) + v;
}
console.log("arm-else", armElse(5));
let b4 = 990;
function armReset(n: number): number {
  if (b4 + n > 1000) {
    table.fill(1);
    b4 = 3;
  }
  const v = b4;
  b4 = v + n;
  return (v | 0) * 2 + 1;
}
console.log("arm-reset", armReset(5), armReset(5), armReset(5), b4);
// The version after the `if` ends at a call too.
let b5 = 990;
function bumpB5(): void { b5 = big + 25; }
function armThenAfter(n: number): number {
  if (b5 + n > 1000) {
    b5 = 3;
  }
  bumpB5();
  const v = b5;
  return (v | 0) + v;
}
console.log("arm-after", armThenAfter(5));

// The offset's sign and the sum's exactness.
let c1 = 2400;
function negative(n: number): number {
  if (c1 + n > 1000) return -1;
  const v = c1;
  return (v | 0) + (v & 4095);
}
console.log("negative", negative(-1500), negative(1));
let c2 = 2400;
function mirrored(n: number): number {
  if (1000 < n + c2) return -1;
  const v = c2;
  return (v | 0) + (v & 4095);
}
console.log("mirror", mirrored(-1500), mirrored(1));
let c3 = 2400;
function minus(n: number): number {
  if (c3 - n > 1000) return -1;
  const v = c3;
  return (v | 0) + (v & 4095);
}
console.log("minus", minus(1500), minus(-1));
let c4 = 9007199254740992;
function rounded(n: number): number {
  if (c4 + n > 9007199254740992) return -1;
  const v = c4;
  return v - 9007199254740990 + (v | 0);
}
console.log("rounded", rounded(1), rounded(2));
c4 = 5;
console.log("rounded2", rounded(1));
let c5 = 0.5;
function fraction(n: number): number {
  if (c5 + n > 1000) return -1;
  const v = c5;
  return v * 2 + (v | 0);
}
console.log("fraction", fraction(1), fraction(999.75));
let c6: any = "12";
function concat(n: number): number | string {
  if (c6 + n > 1000) return -1;
  const v = c6;
  return v + 1;
}
console.log("string", concat(3), concat(-5));
c6 = 20;
console.log("string2", concat(3));
// The bound's own operands: a const and a binding another call moves.
let lim = 1000;
let c7 = 1;
function movedLimit(n: number): number {
  if (c7 + n > lim - 100) return -1;
  const v = c7;
  return (v | 0) + v;
}
console.log("limit", movedLimit(5));
lim = big * 4;
c7 = big + 37;
console.log("limit2", movedLimit(5));
// A captured binding of a function, the same test.
function outer(): (n: number) => number {
  let c = 1;
  const grow = (): void => { c = big + 40; };
  return (n: number): number => {
    if (c + n > 1000) return -1;
    const a = c;
    grow();
    const v = c;
    return (v | 0) + v + (a | 0);
  };
}
console.log("capture", outer()(5));
