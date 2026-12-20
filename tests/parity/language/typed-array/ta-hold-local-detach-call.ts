// R-TA-HOLD-LOCAL: a detach through a user call inside the loop. The call
// either refuses the hold or is followed by its refresh: after the detach
// every read is undefined (NaN sums) and every store is dropped, as in node.
let fired = 0;
function maybeDetach(u: Uint8Array, i: number): void {
  if (i === 25 && !fired) { fired = 1; u.buffer.transfer(); }
}
function run(n: number): string {
  var u: any = new Uint8Array(64);
  var s = 0, miss = 0;
  for (var i = 0; i < n; i++) {
    u[i & 63] = i * 3;
    maybeDetach(u, i);
    const v = u[(i * 5) & 63];
    if (v === undefined) miss++; else s = (s + v) | 0;
    u[(i + 1) & 63] = v;
  }
  return s + " " + miss + " " + u.length;
}
console.log("detach-call", run(100));
fired = 0;
console.log("detach-call again", run(20));
