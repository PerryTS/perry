// R-CONST-LEAF: a binding the facts prove holds one integer Number is a
// literal leaf of the int32 chain. JS evaluates the chain in doubles, so the
// result must match for products past 2^31 and 2^53, negative constants,
// constants outside int32, -0 and fractions.

const idct = (function () {
  var c1 = 4017, c2 = 799, sq = 5793, k = 2048, neg = -3135;
  var big = 1103515245; // fits int32; products with int32 values pass 2^53
  var huge = 4294967297; // 2^32 + 1: outside int32
  var frac = 2.5;
  var nz = -0;
  var later = 7; // written again below: no constant
  function row(p: Int32Array, out: number[]) {
    for (let i = 0; i < 8; i++) {
      const v = p[i];
      out.push((c1 * v + k) >> 12);
      out.push((sq * v - c2 * p[(i + 1) & 7] + 512) >> 10);
      out.push((neg * v + 128) >> 8);
      out.push((neg * v) | 0);
      out.push((big * v + 12345) & 0x7fffffff);
      out.push((huge * v) | 0);
      out.push((frac * v) | 0);
      out.push(nz * v);
      out.push(Object.is(nz * v, -0) ? 1 : 0);
      out.push((later * v) >> 1);
      out.push(c1 * v * v);
      out.push((c1 * v * v * c1 * v) | 0);
    }
  }
  function bump() {
    later = later * 3 + 1;
  }
  return { row, bump };
})();

const p = new Int32Array([0, 1, -1, 255, -256, 2147483647, -2147483648, 70000]);
const out: number[] = [];
idct.row(p, out);
idct.bump();
idct.row(p, out);
let h = 0;
for (const x of out) h = (Math.imul(h, 31) + (x | 0)) | 0;
console.log(out.length, h);
console.log(out.slice(0, 24).join(","));
console.log(out.slice(80, 104).join(","));

// A const used as a shift count and a mask in one chain.
const sh = (function () {
  var s = 3, m = 255, w = 33;
  return (x: number) => ((x << s) & m) + (x >>> w) + ((x * m) >> s);
})();
let t = 0;
for (let i = -5; i < 300; i += 7) t = (t * 5 + sh(i)) | 0;
console.log("sh", t);
