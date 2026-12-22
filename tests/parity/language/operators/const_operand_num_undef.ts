// R-CONST-OPERAND: a binding the facts prove one integer Number is a Number
// operand of `- * /` and `+` trees, also beside a Number-or-undefined read
// (an element past the end, a `var` that may still be undefined). Output must
// equal node's (plain and under PERRY_VERIFY_FACTS=1).
const show = (v: unknown) => (v === undefined ? "undefined" : String(v));
const out: string[] = [];

// The jpeg IDCT shape: IIFE constants, an inner function, element reads that
// may be past the end, and a `var` that holds Number or undefined.
var idct = (function () {
  var cos6 = 1567, sin6 = 3784, sqrt2 = 5793;
  function rows(p: Int32Array, n: number) {
    var v2, v3, t, s = 0;
    for (var i = 0; i < n; ++i) {
      var row = 8 * i;
      t = (sqrt2 * p[0 + row] + 512) >> 10;
      v2 = p[2 + row];
      v3 = p[6 + row];
      s = (s + t + ((v2 * sin6 + v3 * cos6 + 128) >> 8)) | 0;
      out.push(show(v2 * cos6 - v3 * sin6), show(sqrt2 * p[7 + row]));
    }
    return s;
  }
  return rows;
})();
const blk = new Int32Array(20);
for (let k = 0; k < 20; k++) blk[k] = (k * 37) % 11 - 5;
out.push("rows " + idct(blk, 4)); // rows 2 and 3 read past the end

// A binding written twice is not a constant: its reads must see the write.
var scale = (function () {
  var f = 3;
  function mul(a: Float64Array, k: number) { return f * a[k] - 1; }
  function set(v: number) { f = v; }
  return { mul, set };
})();
const fa = new Float64Array([1.5, 2]);
out.push(show(scale.mul(fa, 1)), show(scale.mul(fa, 5)));
scale.set(10);
out.push(show(scale.mul(fa, 1)), show(scale.mul(fa, 5)));

// A var read through a closure before its initializer: undefined * x = NaN.
function early(a: Uint8Array) {
  function prod(k: number) { return C * a[k] + 1; }
  var first = prod(0);
  var C = 7;
  return show(first) + "," + show(prod(0)) + "," + show(prod(9));
}
out.push(early(new Uint8Array([6])));

// A module constant beside an element that may be undefined, and a division.
const K = 12;
function mod(a: Int16Array, k: number) {
  var x = a[k];
  return show(K * x) + "," + show(x / K) + "," + show(K - x) + "," + show(x - K + 0.5);
}
const ia = new Int16Array([-3, 9]);
out.push(mod(ia, 0), mod(ia, 1), mod(ia, 2));

// Negative zero and large products stay exact Numbers.
function edge(a: Float64Array) {
  var m = 5793;
  return [m * a[0], m * a[1], m * a[2], m * a[3]].map((v) => Object.is(v, -0) ? "-0" : String(v)).join(" ");
}
out.push(edge(new Float64Array([-0, 1e300, -2.5, NaN])));

// A `let` read through a closure before its declaration runs throws a
// ReferenceError, also beside an element read past the end.
function tdz(a: Int32Array) {
  function prod(k: number) { return C * a[k] + 1; }
  let r: string;
  try { r = show(prod(5)); } catch (e) { r = (e as Error).constructor.name; }
  let C = 7;
  return r + "," + show(prod(0)) + "," + show(prod(5));
}
out.push(tdz(new Int32Array([4])));

console.log(out.join("\n"));
