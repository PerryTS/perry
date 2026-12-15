// A Uint8Array / Buffer element read whose index may be out of range is
// `undefined` there: `+ - *` make it NaN, only a ToInt32 operator makes it 0.
// The assignment expression's value is the assigned value, not the stored byte.

function mulStore(h: Uint8Array, i: number) { return (h[i] = h[i] * 2); }
function addStore(h: Uint8Array, i: number) { h[0] = h[i] + 1; return h[0]; }
function copyValue(h: Uint8Array, d: Uint8Array, i: number) { return (d[0] = h[i]); }
function addOr0(h: Uint8Array, i: number) { return (h[i] + 1) | 0; }
function subOr0(h: Uint8Array, i: number) { return (h[i] - 1) | 0; }
function mulOr0(h: Uint8Array, i: number) { return (h[i] * h[i]) | 0; }
function xorDirect(h: Uint8Array, i: number) { return (h[i] ^ 5) | 0; }
function andDirect(h: Uint8Array, i: number) { return h[i] & 3; }
function shrDirect(h: Uint8Array, i: number) { return h[i] >> 1; }
function ushrDirect(h: Uint8Array, i: number) { return h[i] >>> 0; }
function shlDirect(h: Uint8Array, i: number) { return h[i] << 2; }
function notDirect(h: Uint8Array, i: number) { return ~h[i]; }
function imulDirect(h: Uint8Array, i: number) { return Math.imul(h[i], 3); }
function maskedAdd(h: Uint8Array, i: number, k: number) { return ((h[i] & 0xff) + (k | 0)) | 0; }
function maxOr0(h: Uint8Array, i: number) { return Math.max(h[i], 1) | 0; }
function condOr0(h: Uint8Array, i: number, c: boolean) { return (c ? h[i] : 2) * 3 | 0; }
function localAdd(h: Uint8Array, i: number) { const v = h[i]; return (v + 1) | 0; }
function storeSum(h: Uint8Array, i: number) { h[1] = h[i] + h[0]; return h[1]; }
function bufAdd(b: Buffer, i: number) { return (b[i] + 1) | 0; }
function bufStore(b: Buffer, i: number) { return (b[0] = b[i] * 2); }
function bufXor(b: Buffer, i: number) { return (b[i] ^ 1) | 0; }

function hash(buf: Uint8Array) {
  let h = 0;
  for (let i = 0; i < buf.length; i++) h = (h * 31 + buf[i]) | 0;
  return h;
}
function hashPast(buf: Uint8Array) {
  let h = 0;
  for (let i = 0; i <= buf.length; i++) h = (h * 31 + buf[i]) | 0;
  return h;
}

const u = new Uint8Array([7, 200, 255]);
for (const i of [0, 2, 3, 99, -1, 1.5]) {
  const c = new Uint8Array(u);
  console.log(
    i,
    mulStore(new Uint8Array(u), i),
    addStore(new Uint8Array(u), i),
    copyValue(c, new Uint8Array(1), i),
    addOr0(c, i), subOr0(c, i), mulOr0(c, i),
    xorDirect(c, i), andDirect(c, i), shrDirect(c, i), ushrDirect(c, i), shlDirect(c, i),
    notDirect(c, i), imulDirect(c, i), maskedAdd(c, i, 4), maxOr0(c, i),
    condOr0(c, i, true), localAdd(c, i), storeSum(new Uint8Array(u), i),
  );
  const b = Buffer.from([9, 128]);
  console.log("buf", i, bufAdd(b, i), bufStore(Buffer.from(b), i), bufXor(b, i));
}
const big = new Uint8Array(1000);
for (let i = 0; i < big.length; i++) big[i] = (i * 7) & 0xff;
console.log(hash(big), hash(u), hashPast(u));
