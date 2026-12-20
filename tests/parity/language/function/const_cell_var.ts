// R-CONST-CELL: a captured `var` constant is read as its value, a `var` read
// before its initializer is undefined, and a binding written with two
// different values is not a constant. Output must equal node's (plain and
// under PERRY_VERIFY_FACTS=1).
const show = (v: unknown) => (v === undefined ? "undefined" : String(v));

// Constants of an IIFE read by an inner function (the jpeg IDCT shape).
var idct = (function () {
  var c1 = 4017, s1 = 799, c3 = 3406, s3 = 2276, sq2 = 5793;
  function step(x: number, y: number) {
    var a = (c1 * x + s1 * y + 2048) >> 12;
    var b = (c3 * x - s3 * y + 2048) >> 12;
    return (sq2 * (a - b) + 2048) >> 12;
  }
  return function (n: number) {
    var s = 0;
    for (var i = 0; i < n; i++) s = (s + step(i, n - i)) | 0;
    return s;
  };
})();
console.log("idct", idct(1000));

// A var read through a closure before its initializer runs is undefined.
function early() {
  function read() { return v; }
  var a = read();
  var v = 4017;
  return show(a) + "," + show(read());
}
console.log("early", early());

// A hoisted function declaration is callable before its statement; the var
// it reads is undefined then.
function hoisted() {
  var t = twice(3);
  function twice(n: number) { return n * K; }
  var K = 2;
  return show(t) + "," + show(twice(3));
}
console.log("hoisted", hoisted());

// Written twice with different values: not a constant.
function twiceWritten() {
  var k = 3;
  function read() { return k; }
  var a = read();
  k = 4;
  return a + "," + read();
}
console.log("twice", twiceWritten());

// Written by another closure.
var flip = (function () {
  var q = 1;
  function get() { return q; }
  function bump() { q = 2; }
  var a = get();
  bump();
  return a + "," + get();
})();
console.log("flip", flip);

// Written twice with the same value: still that value at every read.
var same = (function () {
  var m = 10;
  function get() { return m; }
  function set() { m = 10; }
  var a = get();
  set();
  return a + "," + get();
})();
console.log("same", same);

// Updated in a loop through the cell.
function counter() {
  var c = 0;
  function inc() { c++; }
  for (var i = 0; i < 5; i++) inc();
  return c;
}
console.log("counter", counter());

// A captured -0 is not folded to 0.
var negz = (function () {
  var z = -0;
  function get() { return 1 / z; }
  return get();
})();
console.log("negz", negz);

// Read in its own function and by a closure.
function both() {
  var k = 7;
  function g() { return k * 2; }
  return k + g();
}
console.log("both", both());
