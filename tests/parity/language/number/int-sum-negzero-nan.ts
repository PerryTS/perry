// INTSUM1 R-EXACT-SUM: -0, NaN and undefined never enter an exact chain.
function nz(a: number): number {
  return (a | 0) * -1;
}
function minus0(x: number): number[] {
  const u = new Uint8Array(4);
  u[0] = 5;
  return [x - 0, 0 + x, u[-0 + 0], (x << 0) * 3 - 0];
}
function nanKey(): string[] {
  const r = new Int32Array(4);
  const u = new Uint8Array(8);
  u[1] = 9;
  const out: string[] = [];
  out.push(String(u[r[20] + 1]), String(u[(r[1] << 0) + 1]));
  for (let i = 0; i < 2; i++) {
    out.push(String(u[s + 1]), String(s + 2147483647));
    var s = (i + 1) << 30;
  }
  return out;
}
let c = 1;
for (let i = 0; i < 3; i++) c *= 1000003;
const arr: any = [1, 2, 3];
console.log(Object.is(nz(0), -0), 1 / nz(0), nz(5));
console.log(minus0(-0).map((v) => Object.is(v, -0) ? "-0" : String(v)).join(" "));
console.log(nanKey().join(" "));
console.log(String(c + 1), String(arr[c + 1]), String((c | 0) + 2147483647));
