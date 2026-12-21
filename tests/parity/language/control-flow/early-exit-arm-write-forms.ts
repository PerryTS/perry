// The arm of an early-exit `if` that completes writes the tested local in
// every form a write takes: destructuring, a `for-of`/`for-in` head, compound
// and logical assignment, a labeled block left by `break`, a `switch` clause.
// None of what the test implied holds of the reads after the `if`.
const a = new Int32Array(16);
for (let k = 0; k < 16; k++) a[k] = k * 3;
const far = [1000, 2000];
const obj = { i: 3000 };
const keyed: Record<string, number> = { 4000: 1 };
// Read by string keys too (`forInHead`): kept apart from `a`.
const byKey = new Int32Array(16);
for (let k = 0; k < 16; k++) byKey[k] = k * 3;

function destructArray(i: number, q: number): number {
  if (i >= 10) { return -1; } else { if (q > 0) { [i] = far; } }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

function destructObject(i: number, q: number): number {
  if (i >= 10) { return -1; } else { if (q > 0) { ({ i } = obj); } }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

function destructSwap(i: number, q: number): number {
  let j = 500;
  if (i < 10) { if (q > 0) { [i, j] = [j, i]; } } else { return -1; }
  const v = a[i];
  return (v === undefined ? 7 : v + i) + j;
}

function forOfHead(i: number, q: number): number {
  if (i >= 10) { return -1; } else { if (q > 0) { for (i of far) { q++; } } }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

function forInHead(i: any, q: number): number {
  if (i >= 10) { return -1; } else { if (q > 0) { for (i in keyed) { q++; } } }
  const v = byKey[i];
  return v === undefined ? 7 : v + Number(i);
}

function compoundAdd(i: number, q: number): number {
  if (i >= 10) { return -1; } else { if (q > 0) { i += 1000; } }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

function compoundShift(i: number, q: number): number {
  if (i < 10) { if (q > 0) { i <<= 8; } } else { return -1; }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

function logicalOr(i: number, q: number): number {
  if (i >= 10) { return -1; } else { i ||= 900; }
  const v = a[i];
  return v === undefined ? 7 : v + i + q;
}

function logicalAnd(i: number, q: number): number {
  if (i >= 10) { return -1; } else { if (q > 0) { i &&= 700; } }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

function nullishAssign(x: number | undefined, q: number): number {
  if (typeof x !== "undefined") { return -1; } else { if (q > 0) { x ??= 1000; } }
  return x === undefined ? -2 : x + 1;
}

function nullishKeeps(x: number | undefined, q: number): number {
  if (x === undefined) { return -1; } else { if (q > 0) { x = undefined; x ??= 1000 + q; } }
  const v = a[x as number];
  return v === undefined ? 7 : v + (x as number);
}

function labeledBlock(i: number, q: number): number {
  if (i >= 10) { return -1; } else {
    blk: { if (q > 0) { i = i + 1000; break blk; } q = q + 1; }
  }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

function labeledLoop(i: number, q: number): number {
  if (i < 10) {
    outer: for (let r = 0; r < 3; r++) { for (let c = 0; c < 3; c++) { if (q > 0) { i = i + 50; continue outer; } if (c > 1) break outer; } }
  } else { return -1; }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

function switchCase(i: number, q: number): number {
  if (i >= 10) { return -1; } else {
    switch (q) { case 0: break; case 1: i = 4096; break; default: i = i + 300; }
  }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

function switchFallthrough(i: number, q: number): number {
  if (i < 10) {
    switch (q) { case 1: i++; case 2: i += 64; break; default: break; }
  } else { return -1; }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

function decrement(i: number, q: number): number {
  if (i < 0) { return -1; } else { if (q > 0) { i--; --i; } }
  if (i >= 16) { return -4; }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

// Each function is called directly, so its parameters hold these integers only.
{
  let s = 0;
  for (let k = 0; k < 18; k++) s += destructArray(k, k & 1) + destructArray(k, 0) * 3 + destructArray(k, 2);
  console.log("destructArray", s);
}
{
  let s = 0;
  for (let k = 0; k < 18; k++) s += destructObject(k, k & 1) + destructObject(k, 0) * 3 + destructObject(k, 2);
  console.log("destructObject", s);
}
{
  let s = 0;
  for (let k = 0; k < 18; k++) s += destructSwap(k, k & 1) + destructSwap(k, 0) * 3 + destructSwap(k, 2);
  console.log("destructSwap", s);
}
{
  let s = 0;
  for (let k = 0; k < 18; k++) s += forOfHead(k, k & 1) + forOfHead(k, 0) * 3 + forOfHead(k, 2);
  console.log("forOfHead", s);
}
{
  let s = 0;
  for (let k = 0; k < 18; k++) s += forInHead(k, k & 1) + forInHead(k, 0) * 3 + forInHead(k, 2);
  console.log("forInHead", s);
}
{
  let s = 0;
  for (let k = 0; k < 18; k++) s += compoundAdd(k, k & 1) + compoundAdd(k, 0) * 3 + compoundAdd(k, 2);
  console.log("compoundAdd", s);
}
{
  let s = 0;
  for (let k = 0; k < 18; k++) s += compoundShift(k, k & 1) + compoundShift(k, 0) * 3 + compoundShift(k, 2);
  console.log("compoundShift", s);
}
{
  let s = 0;
  for (let k = 0; k < 18; k++) s += logicalOr(k, k & 1) + logicalOr(k, 0) * 3 + logicalOr(k, 2);
  console.log("logicalOr", s);
}
{
  let s = 0;
  for (let k = 0; k < 18; k++) s += logicalAnd(k, k & 1) + logicalAnd(k, 0) * 3 + logicalAnd(k, 2);
  console.log("logicalAnd", s);
}
{
  let s = 0;
  for (let k = 0; k < 18; k++) s += labeledBlock(k, k & 1) + labeledBlock(k, 0) * 3 + labeledBlock(k, 2);
  console.log("labeledBlock", s);
}
{
  let s = 0;
  for (let k = 0; k < 18; k++) s += labeledLoop(k, k & 1) + labeledLoop(k, 0) * 3 + labeledLoop(k, 2);
  console.log("labeledLoop", s);
}
{
  let s = 0;
  for (let k = 0; k < 18; k++) s += switchCase(k, k & 1) + switchCase(k, 0) * 3 + switchCase(k, 2);
  console.log("switchCase", s);
}
{
  let s = 0;
  for (let k = 0; k < 18; k++) s += switchFallthrough(k, k & 1) + switchFallthrough(k, 0) * 3 + switchFallthrough(k, 2);
  console.log("switchFallthrough", s);
}
{
  let s = 0;
  for (let k = 0; k < 18; k++) s += decrement(k, k & 1) + decrement(k, 0) * 3 + decrement(k, 2);
  console.log("decrement", s);
}
{
  let s = 0;
  for (let k = 0; k < 8; k++) {
    s += nullishAssign(k % 2 === 0 ? undefined : k, k & 2);
    s += nullishKeeps(k % 3 === 0 ? undefined : k, k & 1);
  }
  console.log("nullish", s);
}
