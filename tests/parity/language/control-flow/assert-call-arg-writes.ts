// Rule ARG-WRITE (whole-program facts, `gen/narrow.rs`): a call evaluates its
// arguments left to right before its body runs (ECMA-262 13.3.6.1, 13.3.8.1),
// so the guards of an asserting function (`if (C) throw`) and the body of a
// predicate function hold of the values that were passed. A local that a
// later argument writes holds another value once the call has completed: it
// is not narrowed by the call. Every function below reads an element by such
// a local right after the call; the element is absent (`undefined`) whenever
// the write moved the local out of the array.
const b = new Int32Array(10);
for (let k = 0; k < 10; k++) b[k] = k * 3 + 1;
const big = new Int32Array(64);
for (let k = 0; k < 64; k++) big[k] = k + 100;

function chk(x: number, y: number): void {
  if (x >= 10) throw new Error("big");
}
function chkBoth(x: number, y: number): void {
  if (x < 0) throw new Error("neg");
  if (x >= 10) throw new Error("big");
}
function chkLt(x: number, n: number, z: number): void {
  if (x >= n) throw new Error("big");
}
function chkLen(x: number, arr: Int32Array, z: number): void {
  if (x < 0 || x >= arr.length) throw new Error("oob");
}
function chkStr(x: any, y: number): void {
  if (typeof x !== "string") throw new Error("type");
}
function chkSecond(y: number, x: number): void {
  if (x >= 10) throw new Error("big");
}
function ok(x: number, y: number): boolean {
  return x < 10;
}
function id(x: number): number {
  return x;
}

// @shape afterExit
// The review program: after an early exit.
function afterExit(i: number, q: number): number {
  if (i >= 10) return -1;
  chk(i, q > 0 ? (i = i + 1000) : 0);
  const v = b[i];
  return v === undefined ? 7 : v + i;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += afterExit(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("afterExit: " + s);
}

// @shape direct
// The asserting call alone.
function direct(i: number, q: number): number {
  chk(i, q > 0 ? (i = i + 1000) : 0);
  const v = b[i];
  return v === undefined ? 7 : v + i;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += direct(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("direct: " + s);
}

// @shape ofLet
// A `let` local, not the parameter.
function ofLet(i: number, q: number): number {
  let j = i;
  chk(j, q > 0 ? (j = j + 1000) : 0);
  const v = b[j];
  return v === undefined ? 7 : v + j;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += ofLet(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("ofLet: " + s);
}

// @shape nested
// The write sits deep in the argument expression.
function nested(i: number, q: number): number {
  chk(i, id(big[(q > 0 ? (i = i + 1000) : 0) & 63]) + 1);
  const v = b[i];
  return v === undefined ? 7 : v + i;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += nested(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("nested: " + s);
}

// @shape compound
// Compound assignment.
function compound(i: number, q: number): number {
  chk(i, q > 0 ? (i += 1000) : 0);
  const v = b[i];
  return v === undefined ? 7 : v + i;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += compound(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("compound: " + s);
}

// @shape postfix
// `i++` in an argument: 9 passes the guard, then `i` is 10.
function postfix(i: number, q: number): number {
  chk(i, i++);
  const v = b[i];
  return v === undefined ? 7 : v + i;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += postfix(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("postfix: " + s);
}

// @shape prefixDown
// `--i` in an argument: 0 passes both guards, then `i` is -1.
function prefixDown(i: number, q: number): number {
  chkBoth(i, --i);
  const v = b[i];
  return v === undefined ? 7 : v + i;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += prefixDown(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("prefixDown: " + s);
}

// @shape logical
// Logical assignment: 0 passes the guard, then `i` is 1000.
function logical(i: number, q: number): number {
  chk(i, (i ||= 1000));
  const v = b[i];
  return v === undefined ? 7 : v + i;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += logical(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("logical: " + s);
}

// @shape destructured
// A destructuring target.
function destructured(i: number, q: number): number {
  chk(i, ([i] = [i + 1000 * q])[0]);
  const v = b[i];
  return v === undefined ? 7 : v + i;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += destructured(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("destructured: " + s);
}

// @shape thirdArg
// A write in the third argument; the bound is the second.
function thirdArg(i: number, q: number): number {
  chkLt(i, 10, (i = i + 1000 * q, 0));
  const v = b[i];
  return v === undefined ? 7 : v + i;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += thirdArg(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("thirdArg: " + s);
}

// @shape boundLocal
// The bound local is written: `i < n` held of the old `n`.
function boundLocal(i: number, q: number): number {
  let n = 100;
  chkLt(i, n, (n = 10));
  const v = b[i];
  return v === undefined ? 7 : v + i;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += boundLocal(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("boundLocal: " + s);
}

// @shape boundLength
// The array whose length bounds `i` is replaced.
function boundLength(i: number, q: number): number {
  let arr: Int32Array = big;
  chkLen(i, arr, (arr = b, 0));
  const v = arr[i];
  return v === undefined ? 7 : v + i;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += boundLength(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("boundLength: " + s);
}

// @shape presence
// A type guard: `s` was a string when passed.
function presence(i: number, q: number): number {
  let s: any = q > 0 ? "abc" : "de";
  chkStr(s, i > 5 ? ((s = i), 0) : 0);
  return typeof s === "string" ? s.length : -5 - s;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += presence(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("presence: " + s);
}

// @shape predExit
// A predicate call as an early-exit test.
function predExit(i: number, q: number): number {
  if (!ok(i, q > 0 ? (i = i + 1000) : 0)) return -1;
  const v = b[i];
  return v === undefined ? 7 : v + i;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += predExit(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("predExit: " + s);
}

// @shape predThen
// A predicate call as the test of the branch that reads.
function predThen(i: number, q: number): number {
  if (ok(i, (i ||= 1000))) {
    const v = b[i];
    return v === undefined ? 7 : v + i;
  }
  return -3;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += predThen(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("predThen: " + s);
}

// @shape predAnd
// A predicate call under `&&`.
function predAnd(i: number, q: number): number {
  if (q >= 0 && ok(i, (i = i + 1000 * q))) {
    const v = b[i];
    return v === undefined ? 7 : v + i;
  }
  return -3;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += predAnd(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("predAnd: " + s);
}

// @shape inLoop
// The asserting call in a loop body.
function inLoop(i: number, q: number): number {
  let r = 0;
  for (let j = 0; j < 2; j++) {
    try {
      chk(i, j > 0 ? (i = i + 1000 * q) : 0);
      const v = b[i];
      r += v === undefined ? 7 : v + i;
    } catch {
      r += 1;
    }
  }
  return r;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += inLoop(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("inLoop: " + s);
}

// @shape calleeWrites
// A write in the callee expression runs before every argument: the
// argument passed is the written value.
function calleeWrites(i: number, q: number): number {
  (q > 0 ? ((i = i + 1000), chk) : chk)(i, 0);
  const v = b[i];
  return v === undefined ? 7 : v + i;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += calleeWrites(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("calleeWrites: " + s);
}

// @shape earlierArg
// A write in an earlier argument: the local is passed after it.
function earlierArg(i: number, q: number): number {
  chkSecond(q > 0 ? (i = i + 5) : 0, i);
  const v = b[i];
  return v === undefined ? 7 : v + i;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += earlierArg(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("earlierArg: " + s);
}

// @shape keepPlain
// Control: no argument writes; the guard narrows `i`.
function keepPlain(i: number, q: number): number {
  chk(i, q);
  const v = b[i];
  return v === undefined ? 7 : v + i;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += keepPlain(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("keepPlain: " + s);
}

// @shape keepOther
// Control: another local is written.
function keepOther(i: number, q: number): number {
  let u = 0;
  chk(i, q > 0 ? (u = u + 1000) : 0);
  const v = b[i];
  return v === undefined ? 7 : v + i + u;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += keepOther(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("keepOther: " + s);
}

// @shape keepReads
// Control: the arguments only read `i`.
function keepReads(i: number, q: number): number {
  chk(i, big[i & 63] + id(i));
  const v = b[i];
  return v === undefined ? 7 : v + i;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += keepReads(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("keepReads: " + s);
}

// @shape keepBefore
// Control: the write is a statement before the call.
function keepBefore(i: number, q: number): number {
  i = i + q;
  chk(i, 0);
  const v = b[i];
  return v === undefined ? 7 : v + i;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += keepBefore(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("keepBefore: " + s);
}

// @shape keepAfter
// Control: the write follows the read.
function keepAfter(i: number, q: number): number {
  chk(i, 0);
  const v = b[i];
  i = i + 1000;
  return v === undefined ? 7 : v + i;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += keepAfter(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("keepAfter: " + s);
}

// @shape keepPred
// Control: a predicate call whose arguments write nothing.
function keepPred(i: number, q: number): number {
  if (!ok(i, q)) return -1;
  const v = b[i];
  return v === undefined ? 7 : v + i;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += keepPred(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("keepPred: " + s);
}

// @shape keepBoth
// Control: two guards, both bounds.
function keepBoth(i: number, q: number): number {
  chkBoth(i, q);
  const v = b[i];
  return v === undefined ? 7 : v + i;
}
{
  let s = "";
  for (let k = 0; k < 12; k++) {
    try {
      s += keepBoth(k, k & 1) + ",";
    } catch {
      s += "T,";
    }
  }
  console.log("keepBoth: " + s);
}
