// R-VAR-INIT: a `var`'s undefined before its first assignment, when no read
// can observe it, is not a value of the binding. Each case reads the var only
// after it is assigned (directly, through a closure, or through a chain of
// closures), so the facts drop the undefined; the output must equal node's.
const show = (v: unknown) => (v === undefined ? "undefined" : String(v));

// P1: captured counters updated through a hoisted function declaration.
function scan(d: number) {
  var c = 0, o = 0;
  function bit() {
    if (c > 0) { c--; return 1; }
    o++;
    c = 7;
    return 0;
  }
  var s = 0;
  for (var i = 0; i < d; i++) s += bit();
  return s + o;
}
console.log(scan(0), scan(1), scan(1000), scan(100003));

// P2: constants of an IIFE read by the function it returns.
var K = (function () {
  var A = 4017, B = 799;
  function f(x: number) { return x * A + B; }
  return f;
})();
console.log(K(0), K(1), K(-2.5));

// P3: assigned on both branches; a private var assigned once.
function g(n: number) { var t; if (n > 1) t = 3; else t = 4; return t * 2; }
function k(n: number) { var u = n * 2; var w = u + 1; return w; }
console.log(g(3), g(0), k(2), k(-0.5));

// P4: a chain of holders: b calls a, which reads x.
function D() {
  var x = 1;
  function a() { return x; }
  function b() { return a(); }
  return b();
}
console.log(D());

// P5: a redeclaration keeps the prior value.
function r() { var x = 1; var x; return x; }
console.log(show(r()));

// A closure created after the assignment and passed out.
function later() {
  var x = 5;
  var fs = [function () { return x + 1; }];
  x = 6;
  return fs[0]();
}
console.log(later());

// `var t;` inside a loop stores nothing: the value of the last round stays.
function loopRedecl(n: number) {
  var out: number[] = [];
  for (var i = 0; i < n; i++) {
    var t;
    if (i === 0) t = 5;
    out.push(t);
  }
  return out.join(",");
}
console.log(loopRedecl(3));

// Uninitialised locals declared together, each assigned before its read.
function idct(a: number, b: number) {
  var v0, v1, v2, t;
  v0 = a * 3;
  v1 = b - 1;
  t = v0 + v1;
  v2 = t * 0.5;
  return v2;
}
console.log(idct(2, 4), idct(-1, 0.5));
