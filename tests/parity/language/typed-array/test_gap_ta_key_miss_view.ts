// A typed-array read whose key is read from a view (`subarray`): past the end of the view the key is `undefined`.

const t = new Uint8Array([9, 0, 7, 200, 5, 31, 2, 64]);
const wide = new Int32Array([9, 0, -7, 70000, 5, 31, 2, 64]);
const keys = new Uint8Array([3, 0, 7, 8, 255, 5, 1, 6]);

function viaView(c: Uint8Array, d: Uint8Array, start: number, size: number): string {
  let out = "";
  let sum = 0;
  for (let i = size - 1; i >= 0; i--) {
    const cost = (c[d[start + i]] || 12) + i;
    sum = (sum + c[d[start + i]]) | 0;
    out += cost + ",";
  }
  return out + sum;
}
function pick(n: number): Uint8Array {
  return n % 2 === 0 ? keys : keys.subarray(n);
}
for (let n = 0; n < 5; n++) console.log(n, viaView(t, pick(n), n, 6), viaView(t.subarray(n), pick(n), 0, 9));

function wideView(i: number): string {
  const v = keys.subarray(2);
  return (wide[v[i]] || 12) + "|" + wide[v[i]] + "|" + ((wide[v[i]] + 1) | 0);
}
for (const i of [0, 1, 2, 3, 4, 5, 6, 60, -1]) console.log(i, wideView(i));
