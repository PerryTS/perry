// An integer typed-array read that may be out of bounds is `undefined`:
// under `+ - *` it is NaN, so a chain ending in a ToInt32 operator is 0;
// only a direct operand of a ToInt32 operator reads it as 0.
const a = new Int32Array(4);
a[0] = 5; a[1] = -7; a[2] = 2147483647; a[3] = -2147483648;
const u = new Uint16Array(4);
u[0] = 65535; u[1] = 1;
const w = new Uint32Array(2);
w[0] = 4294967295; w[1] = 2147483648;

function f(i: number) { return (a[i] * 3 + 513) >> 1; }
function g(p: Int32Array, i: number) { return (p[i] * 3 + 513) >> 1; }
function h(p: Uint16Array, i: number) { return ((p[i] - 1) * 7 + 1) | 0; }
function bits(p: Int32Array, i: number) {
  return [p[i] | 0, p[i] >> 1, p[i] >>> 0, ~p[i], p[i] << 3, p[i] & 255, p[i] ^ 1, Math.imul(p[i], 3), (p[i] | 0) + 1];
}
function sum(p: Int32Array, n: number) {
  let s = 0;
  for (let i = 0; i < n; i++) s = (s + p[i] * 2 + 1) | 0;
  return s;
}
function inb(p: Int32Array) {
  let s = 0;
  for (let i = 0; i < p.length; i++) s = (s + p[i] * 3 + 1) | 0;
  return s;
}
function u32(p: Uint32Array, i: number) { return [(p[i] + 1) | 0, (p[i] * 2) >>> 0, p[i] - 1, (p[i] - 1) >> 0]; }
function eq(p: Int32Array, i: number) { return [p[i] == 0, p[i] != 0, p[i] == undefined, p[i] === undefined, p[i] == 5]; }

let s = 0;
for (let k = 0; k < 3; k++) s += f(k);
console.log(f(0), f(10), g(a, 0), g(a, 10), g(a, -1), g(a, 1.5), s);
console.log(h(u, 0), h(u, 1), h(u, 9));
for (const i of [0, 1, 2, 3, 4, -1, 2.5]) console.log(i, bits(a, i).join(" "));
console.log(sum(a, 4), sum(a, 6), inb(a));
console.log(u32(w, 0).join(" "), u32(w, 1).join(" "), u32(w, 2).join(" "));
console.log(eq(a, 0).join(" "), eq(a, 9).join(" "));
const z = new Int32Array(1);
console.log(eq(z, 0).join(" "));
