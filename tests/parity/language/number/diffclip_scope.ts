// R-DIFF-CLIP: the difference local, the subtrahend and the minuend are
// judged at the test. A function called by a test of the run writes one of
// them.
const tbl = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
// The difference is written by a called closure.
function rv(n: number, x: number): string {
  const set = () => {
    v = 100;
    return false;
  };
  let v = n - x;
  if (set()) return "early";
  if (v < 4) return "small";
  return String(x) + ":" + String(x <= 8) + ":" + String(tbl[x]) + ":" + String(x | 0);
}
// CWN's alias fixture with a difference: r(100) reads `undefined` in Node.
function r(n: number, x: any): string {
  const set = () => {
    v = 3;
    return false;
  };
  let v = n - x;
  if (set()) return "early";
  if (v >= 10) return "big";
  const arr = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
  return String(x) + ":" + String(x < 10) + ":" + String(arr[x]) + ":" + String(x | 0);
}
// The subtrahend is written by a called closure.
function rx(n: number, x: number): string {
  const set = () => {
    x = 1000;
    return false;
  };
  const v = n - x;
  if (set()) return "early";
  if (v < 4) return "small";
  return String(x) + ":" + String(x <= 8) + ":" + String(tbl[x]) + ":" + String(x | 0);
}
// The minuend is written by a called closure and tested after it.
function rd(n: number, x: number): string {
  let d = n & 65535;
  const bump = () => {
    d = 3;
    return false;
  };
  const v = d - x;
  if (bump()) return "early";
  if (d > 5) return "big";
  if (v < 4) return "small";
  return String(x) + ":" + String(x <= 1) + ":" + String(x < 0) + ":" + String(tbl[x]) + ":" + String(d);
}
function rd2(n: number, x: number): string {
  let d = n & 65535;
  const bump = () => {
    d = 3;
    return false;
  };
  const v = d - x;
  if (bump()) return "early";
  if (d > 5 || v < 4) return "out";
  return String(x) + ":" + String(x <= 1) + ":" + String(x < 0) + ":" + String(tbl[x]) + ":" + String(d);
}
const xs = [0, 5, 8, 9, 11, 100, 70000];
for (let i = 0; i < xs.length; i++)
  console.log(rv(12, xs[i]), rx(12, xs[i]), rd(12, xs[i]), rd2(12, xs[i]), rd(4, xs[i]));
console.log(r(110, 5));
console.log(r(110, 100));
console.log(r(110, 70000));
console.log(r(8, 5), r(8, "3"), r(8, undefined));
