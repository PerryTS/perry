// R-VAR-INIT: cases where a read can see a `var`'s undefined before its first
// assignment. The undefined stays in the binding's facts; the output must
// equal node's (plain and under PERRY_VERIFY_FACTS=1).
const show = (v: unknown) => (v === undefined ? "undefined" : String(v));
const all = (vs: unknown[]) => vs.map(show).join(",");

// N1: a call before the initializer.
function n1() { var r = g(); var x = 1; function g() { return x; } return r; }
console.log("n1", show(n1()));

// N2: a call through another closure.
function n2() {
  var r;
  h();
  var x = 2;
  function g() { return x; }
  function h() { r = g(); }
  return r;
}
console.log("n2", show(n2()));

// N3: an escape before the initializer, called after it.
function n3() {
  var o = { get v() { return x; } };
  var a = [function () { return x; }];
  var x = 1;
  return all([o.v, a[0]()]);
}
console.log("n3", n3());
function n3b() {
  var keep: Array<() => unknown> = [];
  function grab(f: () => unknown) { keep.push(f); return f(); }
  var first = grab(function () { return x; });
  var x = 3;
  return all([first, keep[0]()]);
}
console.log("n3b", n3b());

// N4: an IIFE in the initializer; a self-read.
function n4() { var x = (function () { return x; })(); return x; }
function n4b() { var y = y; return y; }
console.log("n4", show(n4()), show(n4b()));

// N5: a read in a loop before the first assignment.
function n5(n: number) {
  var s = 0, x;
  for (var i = 0; i < n; i++) { if (i > 0) s += x; x = i; }
  return all([s, x]);
}
console.log("n5", n5(0), n5(3));

// N6: one branch assigns.
function n6(c: boolean) { var x; if (c) x = 1; return x; }
console.log("n6", show(n6(false)), show(n6(true)));

// N7: the def may be skipped by a throw.
function thrower() { throw new Error("t"); }
function n7() { try { thrower(); var x = 1; } catch (e) {} return x; }
console.log("n7", show(n7()));

// N8: a labeled break skips the def; switch fall-through.
function n8(c: boolean) { var x; l: { if (c) break l; x = 1; } return x; }
function n8b(k: number) {
  var x;
  switch (k) { case 0: x = 1; case 1: return x; }
  return -1;
}
console.log("n8", show(n8(true)), show(n8(false)), show(n8b(1)), show(n8b(0)));

// N10: generator and async bodies.
function* n10g() { var x; yield x; x = 1; yield x; }
console.log("n10g", all([...n10g()]));
async function n10a() {
  var r = h();
  await 0;
  var x = 1;
  function h() { return x; }
  return all([r, h()]);
}
n10a().then((v) => console.log("n10a", v));

// N12: a class captures the var.
function n12() {
  var C = class { m() { return x; } };
  var r = new C().m();
  var x = 1;
  return all([r, new C().m()]);
}
console.log("n12", n12());

// N14: typeof before the initializer.
function n14() { var t = typeof x; var x = 1; return t + " " + typeof x; }
console.log("n14", n14());

// N15: a parameter default closure sees the parameter scope.
function n15(a = () => typeof x) { var x = 1; return a() + " " + x; }
console.log("n15", n15());

// A hot loop over a var read before its assignment on the first round.
function hot(n: number) {
  var acc = 0, prev;
  for (var i = 0; i < n; i++) { acc += prev === undefined ? 1 : prev; prev = i & 7; }
  return acc;
}
console.log("hot", hot(100000));
