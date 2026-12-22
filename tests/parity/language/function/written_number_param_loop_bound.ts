// A Number parameter the facts give an int32 slot, written before a loop that
// uses it as its bound. Every store form must reach the storage the loop's
// bound is read from: the loop runs as many times as the value written, not
// as many as the value passed in.

const cfg = { k: 1 };
const u8 = new Uint8Array(4);
u8[0] = 1;
const s = "a";
function sel(f: boolean): number { if (f) return 1; return 2; }

function w1(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = Math.min(passes, 1);
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  return n;
}
function w2(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = fast ? 1 : 2;
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  return n;
}
function w3(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = Math.floor(1.5);
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  return n;
}
function w4(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = cfg.k;
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  return n;
}
function w5(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = u8[0];
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  return n;
}
function w6(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = Math.max(1, 0);
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  return n;
}
function w7(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = (passes, 1);
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  return n;
}
function w8(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = Math.abs(-1);
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  return n;
}
function w9(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = Math.round(passes / 3);
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  return n;
}
function w10(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = Math.trunc(passes / 2);
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  return n;
}
function w11(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = sel(fast);
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  return n;
}
function w12(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = passes - 2;
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  return n;
}
function w13(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = Math.imul(passes, 1) - 2;
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  return n;
}
function w14(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = [1, 2][0];
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  return n;
}
function w15(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = Math.sign(passes);
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  return n;
}
function w16(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = s.length;
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  return n;
}
function w17(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = s.charCodeAt(0) - 96;
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  return n;
}
function w18(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = Number(true);
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  return n;
}
function w19(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = parseInt("1");
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  return n;
}
function w20(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = passes > 1 ? 1 : passes;
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  return n;
}
function w21(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = 1;
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  return n;
}

// The same with `<=`, a `while`, a countdown, a compound write, an update,
// a write inside the loop, and a bound read by a nested loop.
function le(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = cfg.k;
  let n = 0;
  for (let pass = 0; pass <= passes; pass++) n++;
  return n;
}
function wh(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = cfg.k;
  let n = 0;
  let pass = 0;
  while (pass < passes) { n++; pass++; }
  return n;
}
function down(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = cfg.k;
  let n = 0;
  for (let pass = passes; pass > 0; pass--) n++;
  return n;
}
function compound(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes -= cfg.k;
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  return n;
}
function update(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes--;
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  return n;
}
function inside(size: number, passes: number, fast: boolean): number {
  let n = 0;
  for (let pass = 0; pass < passes; pass++) {
    n++;
    if (fast && size > 0) passes = cfg.k;
  }
  return n;
}
function nested(size: number, passes: number, fast: boolean): number {
  if (fast && size > 0) passes = cfg.k;
  let n = 0;
  for (let outer = 0; outer < 2; outer++) {
    for (let pass = 0; pass < passes; pass++) n++;
  }
  return n;
}
function later(size: number, passes: number, fast: boolean): number {
  let n = 0;
  for (let pass = 0; pass < passes; pass++) n++;
  if (fast && size > 0) passes = u8[0];
  for (let pass = 0; pass < passes; pass++) n += 10;
  return n + passes * 100;
}

// The same for a parameter whose values pass int32 (an int64 slot): one call
// passes a value outside int32, the others an int32 the body then changes.
const packed = [1, 2, 3, 4, 5, 6, 7, 8];
const mixed: any[] = [1, "x", 3, {}];
function wideFor(big: number, fast: boolean): number {
  if (fast) big = big - 16;
  let n = 0;
  for (let i = 0; i < big; i++) n++;
  return n;
}
function wideCompound(big: number, fast: boolean): number {
  if (fast) big -= 16;
  let n = 0;
  for (let i = 0; i <= big; i++) n++;
  return n;
}
function wideUpdate(big: number, fast: boolean): number {
  if (fast) big--;
  let n = 0;
  let i = 0;
  while (i < big) { n++; i++; }
  return n;
}
function wideDown(big: number, fast: boolean): number {
  if (fast) big = big - 16;
  let n = 0;
  for (let i = big; i > 0; i--) n++;
  return n;
}
function wideSum(big: number, arr: number[]): number {
  big = big - 16;
  let n = 0;
  for (let i = 0; i < big; i++) n += arr[i];
  return n;
}
function wideAny(big: number, arr: any[]): number {
  big -= 16;
  let n = 0;
  for (let i = 0; i < big; i++) { if (arr[i] !== undefined) n++; else n += 100; }
  return n;
}
function wideInside(big: number, fast: boolean): number {
  let n = 0;
  for (let i = 0; i < big; i++) {
    n++;
    if (fast) big = 4;
  }
  return n;
}
function wideLater(big: number, fast: boolean): number {
  let n = 0;
  for (let i = 0; i < big; i++) n++;
  if (fast) big = big - 16;
  for (let i = 0; i < big; i++) n += 100;
  return n + big * 10000;
}

const z = process.argv.length + 4;
console.log("written", w1(z, 3, true), w2(z, 3, true), w3(z, 3, true), w4(z, 3, true), w5(z, 3, true), w6(z, 3, true), w7(z, 3, true), w8(z, 3, true), w9(z, 3, true), w10(z, 3, true), w11(z, 3, true), w12(z, 3, true), w13(z, 3, true), w14(z, 3, true), w15(z, 3, true), w16(z, 3, true), w17(z, 3, true), w18(z, 3, true), w19(z, 3, true), w20(z, 3, true), w21(z, 3, true));
console.log("written shapes", le(z, 3, true), wh(z, 3, true), down(z, 3, true), compound(z, 3, true), update(z, 3, true), inside(z, 3, true), nested(z, 3, true), later(z, 3, true));
console.log("kept", w1(z, 3, false), w2(z, 3, false), w3(z, 3, false), w4(z, 3, false), w5(z, 3, false), w6(z, 3, false), w7(z, 3, false), w8(z, 3, false), w9(z, 3, false), w10(z, 3, false), w11(z, 3, false), w12(z, 3, false), w13(z, 3, false), w14(z, 3, false), w15(z, 3, false), w16(z, 3, false), w17(z, 3, false), w18(z, 3, false), w19(z, 3, false), w20(z, 3, false), w21(z, 3, false));
console.log("kept shapes", le(z, 3, false), wh(z, 3, false), down(z, 3, false), compound(z, 3, false), update(z, 3, false), inside(z, 3, false), nested(z, 3, false), later(z, 3, false));
console.log("wide", w4(z, 7, true), w4(z, 7, false), w5(z, 0, true), w5(z, 0, false), later(z, 5, true));
console.log("int64 far", wideFor(-5000000000, true), wideCompound(-5000000000, true), wideUpdate(-5000000000, true), wideDown(-5000000000, true), wideSum(-5000000000, packed), wideAny(-5000000000, mixed), wideInside(-5000000000, true), wideLater(-5000000000, true));
console.log("int64 written", wideFor(20, true), wideCompound(20, true), wideUpdate(20, true), wideDown(20, true), wideSum(20, packed), wideAny(20, packed), wideAny(20, mixed), wideInside(20, true), wideLater(20, true));
console.log("int64 kept", wideFor(20, false), wideCompound(20, false), wideUpdate(20, false), wideDown(20, false), wideInside(20, false), wideLater(20, false));
