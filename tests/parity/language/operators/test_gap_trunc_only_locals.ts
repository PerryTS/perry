// NXETAG1 node-diff: Next's generateETag (fnv1a52) over random strings and
// odd receivers, plus TRUNC-ONLY boundary mixers. Output must equal node's.
const fnv1a52 = (a) => {
  let b = a.length, c = 0, d = 0, e = 8997, f = 0, g = 33826, h = 0, i = 40164, j = 0, k = 52210;
  for (; c < b;) e ^= a.charCodeAt(c++), d = 435 * e, f = 435 * g, h = 435 * i, j = 435 * k, h += e << 8, j += g << 8, f += d >>> 16, e = 65535 & d, h += f >>> 16, g = 65535 & f, k = j + (h >>> 16) & 65535, i = 65535 & h;
  return (15 & k) * 0x1000000000000 + 0x100000000 * i + 65536 * g + (e ^ k >> 4);
};
const etag = (a, b = !1) => (b ? 'W/"' : '"') + fnv1a52(a).toString(36) + a.length.toString(36) + '"';

let seed = 0x2545f491;
const rnd = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) | 0; return ((seed >>> 8) % n); };
const pools = [[32, 95], [0, 128], [128, 128], [0x100, 0x7f00], [0xd800, 0x800], [0xe000, 0x2000], [0, 65536]];
let out = [];
for (let t = 0; t < 400; t++) {
  const [base, span] = pools[t % pools.length];
  const len = rnd(t % 50 === 0 ? 5000 : 300);
  let s = "";
  for (let q = 0; q < len; q++) s += String.fromCharCode(base + rnd(span));
  out.push(etag(s, (t & 1) === 1));
}
// Receivers whose charCodeAt is not String's: any value reaches `e ^= ...`.
const odd = [2 ** 40, -(2 ** 31), 2 ** 31, 2 ** 32 + 5, -1, 0.5, -0, NaN, Infinity, 2 ** 53 + 2, -(2 ** 60)];
for (let t = 0; t < odd.length; t++) {
  const v = odd[t];
  out.push(etag({ length: 3 + t, charCodeAt(i) { return v * (i + 1); } }));
}
out.push(etag(""), etag("a"), etag("ÿ￿\ud800x"));

// Boundary mixers: `d` is 435*e for an int32 e (past 2^31 and 2^32),
// `h` straddles 2^31/2^32, `p` scales `d` to just under / over 2^53.
function mixA(x, n) {
  let e = x | 0, d = 0, h = 0, k = 0, p = 0, r = 0;
  for (let i = 0; i < n; i++) {
    d = 435 * e;
    h = 435 * (d & 65535);
    h = h + (e << 8);
    k = (k + (h >>> 16)) & 65535;
    p = (d * 4096) & 0xffff;
    k = (k ^ p ^ (r << 3)) & 65535;
    e = (65535 & d) ^ (d >> 7);
  }
  return [k, e, (h >>> 0) & 7, p, r].join(",");
}
function mixB(x, n) {
  let e = x | 0, d = 0, h = 0, k = 0, p = 0, r = 0;
  for (let i = 0; i < n; i++) {
    d = 435 * e;
    h = 435 * (d & 65535);
    h = h + (e << 8);
    k = (k + (h >>> 16)) & 65535;
    r = (d * 16384) & 0xffff;
    k = (k ^ p ^ (r << 3)) & 65535;
    e = (65535 & d) ^ (d >> 7);
  }
  return [k, e, (h >>> 0) & 7, p, r].join(",");
}
for (const x of [0, 1, -1, 4937, 2147483647, -2147483648, 4936947, 9873894, 2 ** 31, 2 ** 32 - 1, 2 ** 40, -(2 ** 33) + 7]) {
  out.push(mixA(x, 1), mixA(x, 7), mixB(x, 1), mixB(x, 7));
}
console.log(out.join("\n"));
