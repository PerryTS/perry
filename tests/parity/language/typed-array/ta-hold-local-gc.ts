// R-TA-HOLD-LOCAL under collection: the held local is the only reference to
// its array (one over 4096 bytes: native storage freed by its finalizer; one
// under: inline bytes). Every 500th iteration a valueOf (a runtime call inside
// the live loop) allocates enough for several minor collections, and the
// retained churn forces full collections inside the loop. A checksum of every
// byte after the loop must equal node.
let keep: any[] = [];
let calls = 0;
function churn(): void {
  calls++;
  const old: any[] = [];
  for (let q = 0; q < 20000; q++) old.push({ q, s: "k" + q, a: [q, q + 1] });
  keep.push(old);
  if (keep.length > 12) keep = keep.slice(6);
}
const p: any = { valueOf() { churn(); return 1; } };
function run(size: number, n: number): string {
  var u: any = new Uint8Array(size);
  var s = 0;
  for (var i = 0; i < n; i++) {
    const v = i % 500 === 0 ? +p : 0;
    u[(i * 7) % size] = (u[(i * 3) % size] + i + v) & 255;
    s = (s * 3 + u[(i * 11) % size]) | 0;
  }
  let t = 0;
  for (let q = 0; q < size; q++) t = (t * 31 + u[q]) | 0;
  return s + " " + t + " " + u.length;
}
console.log("big", run(20000, 30000));
console.log("small", run(1000, 30000));
console.log("calls", calls);
