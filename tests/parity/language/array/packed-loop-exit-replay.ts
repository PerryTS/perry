// A packed loop copy that leaves in the middle of an iteration re-runs that
// iteration in the ordinary loop. Nothing the iteration already wrote may be
// written twice: a counter, a running total, an array element.
function nums(n: number): number[] { const a: number[] = []; for (let i = 0; i < n; i++) a.push(i + 0.5); return a; }
function holey(n: number): number[] { const a = nums(n); delete a[n - 3]; return a; }

// The own counter at an offset, read after a write.
function offs(a: number[]): string {
  let c = 0; let s = 0;
  for (let k = 0; k < a.length; k++) { c = c + 1; s = s + (a[k - 1] as number); }
  return c + " " + s;
}
function offs2(a: number[]): string {
  let t = 0; let s = 0;
  for (let k = 0; k < a.length; k++) { t = t + a[k]; s = s + (a[k + 1] as number); }
  return t + " " + s;
}
// An enclosing loop's counter, past the end of the array.
function foreign(a: number[], n: number): string {
  let t = 0; let s = 0; let c = 0;
  for (let j = 0; j < n; j++) {
    for (let i = 0; i < a.length; i++) { c++; t = t + a[i]; s = s + (a[j] as number); }
  }
  return c + " " + t + " " + s;
}
function foreign1(a: number[], n: number): string {
  let t = 0;
  for (let j = 0; j < n; j++) {
    for (let i = 0; i < a.length; i++) { t = t + a[i]; t = t + (a[j] === undefined ? 0 : 1); }
  }
  return "" + t;
}
// The same in one statement: the read runs before the write.
function foreignOne(a: number[], n: number): string {
  let t = 0;
  for (let j = 0; j < n; j++) {
    for (let i = 0; i < a.length; i++) { t = t + a[j] + a[i]; }
  }
  return "" + t;
}
// A write inside a branch, then the read.
function branch(a: number[], n: number): string {
  let c = 0; let s = 0;
  for (let j = 0; j < n; j++) {
    for (let i = 0; i < a.length; i++) { if (a[i] < 50) { c = c + 1; } s = s + (a[j] as number); }
  }
  return c + " " + s;
}
// A per-iteration binding written before the read is not carried.
function perIteration(a: number[], n: number): string {
  let s = 0;
  for (let j = 0; j < n; j++) {
    for (let i = 0; i < a.length; i++) { let x = a[i]; x = x * 2; s = s + x + (a[j] as number); }
  }
  return "" + s;
}
// A hole read after a write.
function holeAfter(a: number[]): string {
  let c = 0; let s = 0;
  for (let k = 0; k < a.length; k++) { c = c + 1; s = s + (a[k] === undefined ? 1000 : a[k]); }
  return c + " " + s;
}
function holeOffset(a: number[]): string {
  let c = 0; let s = 0;
  for (let k = 0; k < a.length; k++) { c++; s = s + (a[(k + 3) & 63] === undefined ? 7 : 1); }
  return c + " " + s;
}
// A store, then a read that can leave.
function storeThenRead(a: number[], b: number[]): string {
  let s = 0;
  for (let k = 0; k < a.length; k++) { b[k] = b[k] + 1; s = s + (a[k + 1] as number); }
  return s + " " + b[0] + " " + b[b.length - 1];
}
function countThenStore(a: number[]): string {
  let c = 0;
  for (let k = 0; k < a.length; k++) { c = c + 1; a[k] = a[k] * 2; }
  return c + " " + a[0] + " " + a[a.length - 1];
}
// A `var` keeps its value between iterations.
function varInit(a: number[]): string {
  let s = 0;
  for (let k = 0; k < a.length; k++) { var c: number = k === 0 ? 1 : c! + 1; s = s + (a[k + 1] as number); }
  return c! + " " + s;
}
function varBranch(a: number[]): string {
  let s = 0;
  for (let k = 0; k < a.length; k++) { if (k === 0) { var c: number = 0; } c = c! + 1; s = s + (a[k + 1] as number); }
  return c! + " " + s;
}
// for-of's element binding is given afresh by every iteration.
function forOf(xs: number[]): number {
  let s = 0;
  for (const x of xs) { if (x === 77.5) s = x; }
  return s;
}
for (let r = 0; r < 3; r++) {
  const a = nums(100);
  console.log("for of", forOf(a));
  console.log("var init", varInit(a), "var branch", varBranch(a));
  console.log("offs", offs(a)); console.log("offs2", offs2(a));
  console.log("foreign", foreign(a, 103)); console.log("foreign1", foreign1(a, 103));
  console.log("foreign one", foreignOne(a, 103)); console.log("branch", branch(a, 103));
  console.log("per iteration", perIteration(a, 103));
  console.log("hole after", holeAfter(holey(64)), holeAfter(a));
  console.log("hole offset", holeOffset(holey(64)));
  console.log("store then read", storeThenRead(nums(100), nums(100)), storeThenRead(nums(100), holey(100)));
  console.log("count then store", countThenStore(nums(100)), countThenStore(holey(100)));
}
// The range tier: a bound that is not the array's length.
function rangeOffset(a: number[], n: number): string {
  let c = 0; let s = 0;
  for (let k = 0; k < n; k++) { c = c + 1; s = s + (a[k + 1] as number); }
  return c + " " + s;
}
function rangeHole(a: number[], n: number): string {
  let c = 0; let s = 0;
  for (let k = 0; k < n; k++) { c = c + 1; s = s + a[k]; }
  return c + " " + s;
}
function rangeAffine(a: number[], n: number): string {
  let c = 0; let s = 0;
  for (let k = 0; k < n; k++) { c = c + 1; s = s + a[2 * k + 1]; }
  return c + " " + s;
}
function rangeTwoArrays(a: number[], b: number[], n: number): string {
  let s = 0; let t = 0;
  for (let k = 0; k < n; k++) { s = s + a[k]; t = t + b[k]; }
  return s + " " + t;
}
function rangeMasked(a: number[], n: number): string {
  let c = 0; let s = 0;
  for (let k = 0; k < n; k++) { c = c + 1; s = s + a[k & 63]; }
  return c + " " + s;
}
function affineMat(a: number[], m: number): string {
  let c = 0; let s = 0;
  for (let i = 0; i < m; i++) { for (let k = 0; k < m; k++) { c = c + 1; s = s + a[i * m + k]; } }
  return c + " " + s;
}
for (let r = 0; r < 3; r++) {
  const a = nums(100);
  console.log("range offset", rangeOffset(a, 100), "range hole", rangeHole(holey(100), 100), rangeHole(a, 100));
  console.log("range affine", rangeAffine(a, 60), rangeAffine(a, 40));
  console.log("range two arrays", rangeTwoArrays(a, holey(100), 100), rangeTwoArrays(a, nums(50), 100));
  console.log("range masked", rangeMasked(nums(64), 100), rangeMasked(holey(64), 100), rangeMasked(nums(40), 100));
  console.log("affine mat", affineMat(a, 10), affineMat(a, 11));
}
