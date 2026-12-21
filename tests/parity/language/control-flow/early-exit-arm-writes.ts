// After `if (c) A else B` where exactly one arm always leaves, the statements
// that follow run after the OTHER arm ran. A local that arm wrote no longer
// holds the value the test saw: nothing the test implies of it (an interval,
// non-nullish) may be claimed of the reads after the `if`.
const a = new Int32Array(16);
for (let k = 0; k < 16; k++) a[k] = k * 3;

function rd(i: number): number {
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

// The arm that completes writes the tested local in a nested `if`.
function thenLeaves(i: number, q: number): number {
  if (i >= 10) { return -1; } else { if (q > 0) { i = i + 1000; } }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

// Mirror: the `else` arm leaves, the `then` arm writes.
function elseLeaves(i: number, q: number): number {
  if (i < 10) { if (q > 0) { i = i + 1000; } } else { return -1; }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

// Nested if/else in the arm, a different write on each side.
function nested(i: number, q: number): number {
  if (i >= 10) { return -1; } else {
    if (q > 0) { i = i + 1000; } else { if (i > 5) { i = -3; } }
  }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

// A loop in the arm.
function looped(i: number, q: number): number {
  if (i >= 10) { return -1; } else {
    for (let j = 0; j < q; j++) { i += 9; }
  }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

function whiled(i: number, q: number): number {
  if (i < 10) { while (q > 0) { i = i * 3 + 1; q--; } } else { return -1; }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

// try/catch and try/finally in the arm.
function caught(i: number, q: number): number {
  if (i >= 10) { return -1; } else {
    try { if (q > 0) throw new Error("x"); } catch { i = 2000 + i; }
  }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

function finallyWrites(i: number, q: number): number {
  if (i >= 10) { return -1; } else {
    try { q = q + 1; } finally { if (q > 1) i = i + 64; }
  }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

// An update and a compound assignment.
function updated(i: number, q: number): number {
  if (i >= 15) { return -1; } else { if (q > 0) { i++; i++; } }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

// A `switch` in the arm.
function switched(i: number, q: number): number {
  if (i >= 10) { return -1; } else {
    switch (q) { case 1: i = 4096; break; default: break; }
  }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

// The arm writes the local on every path (definite assignment): the reads
// after the `if` see the written value, never the test's interval.
function always(i: number, q: number): number {
  if (i >= 10) { return -1; } else { i = 500 + q; }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

// `var` redeclared with an initializer in the arm.
function redeclared(i0: number, q: number): number {
  var i = i0;
  if (i >= 10) { return -1; } else { if (q > 0) { var i = 300; } }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

// In a loop: the arm that leaves is a `continue` / a `break`.
function continued(n: number, q: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    if (i >= 10) { continue; } else { if (q > 0) { i = i + 20; } }
    const v = a[i];
    s += v === undefined ? 7 : v + i;
  }
  return s;
}

function broken(n: number, q: number): number {
  let s = 0;
  let i = 0;
  while (i < n) {
    if (i < 10) { if (q > 0) { i = i + 40; } } else { break; }
    const v = a[i];
    s += v === undefined ? 7 : v + i;
    i++;
  }
  return s;
}

// The test reads a copy of the local (`let v = x` right before the `if`).
function aliased(i: number, q: number): number {
  const c = i;
  if (c >= 10) { return -1; } else { if (q > 0) { i = i + 1000; } }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

// Two bounds in one test.
function twoBounds(i: number, q: number): number {
  if (i < 0 || i >= 10) { return -1; } else { if (q > 0) { i = i - 1000; } }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

// The bound is the array's length.
function lengthBound(i: number, q: number): number {
  if (i >= a.length) { return -1; } else { if (q > 0) { i = i + a.length; } }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

// Presence: the arm writes `undefined` / `null` back.
function presence(x: { n: number } | undefined, q: number): number {
  if (x === undefined) { return -1; } else { if (q > 0) { x = undefined; } }
  return x === undefined ? -2 : x.n;
}

function nullish(x: { n: number } | null, q: number): number {
  if (x != null) { if (q > 0) { x = null; } } else { return -1; }
  try { return (x as { n: number }).n; } catch { return -3; }
}

function typeofWritten(x: number | string, q: number): string {
  if (typeof x !== "number") { return "s"; } else { if (q > 0) { x = "w" + x; } }
  return typeof x === "number" ? "n" + (x + 1) : "str:" + x;
}

// A write through a closure the arm calls (the local is captured).
function viaClosure(i0: number, q: number): number {
  let i = i0;
  const bump = (): void => { i = i + 1000; };
  if (i >= 10) { return -1; } else { if (q > 0) { bump(); } }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

// The written value is itself in bounds: the read stays right.
function smallWrite(i: number, q: number): number {
  if (i >= 10) { return -1; } else { if (q > 0) { i = 15; } }
  const v = a[i];
  return v === undefined ? 7 : v + i;
}

// Controls: the arm that completes does not write the tested local.
function armWritesOther(i: number, q: number): number {
  let t = 0;
  if (i >= 10) { return -1; } else { if (q > 0) { t = t + 1000; } }
  const v = a[i];
  return (v === undefined ? 7 : v + i) + t;
}

function leavingArmWrites(i: number, q: number): number {
  if (i >= 10) { i = i + 1000; return -1 - q; } else { q = q + 1; }
  const v = a[i];
  return v === undefined ? 7 : v + i + q;
}

function noElse(i: number, q: number): number {
  if (i >= 10) { return -1; }
  const v = a[i];
  if (q > 0) { i = i + 1000; }
  return (v === undefined ? 7 : v + i) + rd(i);
}

function writeAfter(i: number, q: number): number {
  if (i >= 10) { return -1; } else { q = q * 2; }
  const v = a[i];
  i = i + 1000;
  return (v === undefined ? 7 : v + i) + q;
}

const fns: [string, (i: number, q: number) => number][] = [
  ["thenLeaves", thenLeaves], ["elseLeaves", elseLeaves], ["nested", nested],
  ["looped", looped], ["whiled", whiled], ["caught", caught],
  ["finallyWrites", finallyWrites], ["updated", updated], ["switched", switched],
  ["always", always], ["redeclared", redeclared], ["continued", continued],
  ["broken", broken], ["aliased", aliased], ["twoBounds", twoBounds],
  ["lengthBound", lengthBound], ["viaClosure", viaClosure], ["smallWrite", smallWrite],
  ["armWritesOther", armWritesOther], ["leavingArmWrites", leavingArmWrites],
  ["noElse", noElse], ["writeAfter", writeAfter],
];
for (const [name, f] of fns) {
  let s = 0;
  for (let k = 0; k < 18; k++) s += f(k, k & 1) + f(k, 0) * 3 + f(k, 2);
  console.log(name, s);
}
{
  let s = 0;
  const parts: string[] = [];
  for (let k = 0; k < 6; k++) {
    s += presence(k % 3 === 0 ? undefined : { n: k }, k & 1);
    s += nullish(k % 3 === 1 ? null : { n: k * 10 }, k & 1);
    parts.push(typeofWritten(k % 3 === 2 ? "t" + k : k, k & 1));
  }
  console.log("presence", s, parts.join(","));
}
