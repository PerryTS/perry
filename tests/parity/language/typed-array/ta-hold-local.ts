// R-TA-HOLD-LOCAL: a body local written only outside every loop (a `var`
// alias of a parameter, a `const` birth, a field read) is held like a
// parameter: its length and element base are taken at the loop entry and
// recomputed after every call. Stores are untyped `a[i] = v` (PutValue form).
// At i == 10 a valueOf (a runtime call) detaches the held buffer, swaps the
// source field, or allocates; a local re-bound inside its loop is not held.
const keep: any[] = [];
let fired = 0;
function churn(): void { for (let q = 0; q < 2000; q++) keep[q & 1023] = [q, "x" + q]; }
function sum(a: any): number { let s = 0; for (let q = 0; q < a.length; q++) s = (s * 31 + a[q]) | 0; return s; }

function alias(src: Uint8Array, n: number, p: any): string {
  var b: any = src;
  var s = 0;
  for (var i = 0; i < n; i++) {
    var v = i === 10 ? +p : i;
    b[i & 63] = (b[(i * 3) & 63] + v) & 255;
    s = (s + b[(i * 5) & 63]) | 0;
  }
  return s + " " + b.length;
}

function birth(n: number, p: any): string {
  const out: any = new Uint8Array(96);
  const inp: any = new Uint8Array(64);
  for (let q = 0; q < 64; q++) inp[q] = (q * 11 + 1) & 255;
  let j = 0;
  for (let y = 0; y < 3; y++) {
    for (let x = 0; x < n; x++) {
      const v = x === 10 && y === 1 ? +p : 0;
      out[j % 96] = inp[(x * 3) & 63] + v;
      j++;
      out[j % 96] = inp[(x * 7) & 63];
      j++;
    }
  }
  return sum(out) + " " + out.length + " " + inp.length;
}

function field(img: { data: any }, n: number, p: any): string {
  var data = img.data;
  var s = 0;
  for (var i = 0; i < n; i++) {
    var v = i === 10 ? +p : 1;
    data[i % 40] = (data[(i + 1) % 40] + v) & 255;
    s = (s + data[(i * 7) % 40]) | 0;
  }
  return s + " " + data.length + " " + img.data.length;
}

function rebound(n: number): string {
  var s = 0;
  for (var r = 0; r < 3; r++) {
    var b: any = new Uint8Array(8 + r);
    for (var i = 0; i < n; i++) { b[i % b.length] = i + r; s = (s + b[(i * 3) % b.length]) | 0; }
  }
  return "" + s;
}

const detach: any = { valueOf() { if (!fired) { fired = 1; img.data.buffer.transfer(); } return 1; } };
const swap: any = { valueOf() { if (!fired) { fired = 1; img.data = new Uint8Array(4); } return 1; } };
const alloc: any = { valueOf() { churn(); return 1; } };
let img = { data: new Uint8Array(40) as any };

for (const p of [alloc, detach]) {
  fired = 0;
  const src = new Uint8Array(64);
  for (let q = 0; q < 64; q++) src[q] = q;
  const d: any = { valueOf() { if (!fired) { fired = 1; src.buffer.transfer(); } return 1; } };
  console.log("alias", alias(src, 200, p === detach ? d : p), sum(src));
}
for (const p of [alloc, detach, swap]) {
  fired = 0;
  img = { data: new Uint8Array(40) };
  for (let q = 0; q < 40; q++) img.data[q] = q * 3;
  console.log("field", field(img, 300, p));
}
console.log("birth", birth(64, alloc));
console.log("rebound", rebound(50));
