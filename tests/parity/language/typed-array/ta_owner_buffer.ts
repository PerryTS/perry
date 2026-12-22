// R-TA-OWNER-BUFFER: Buffer.alloc(n) is a Uint8 owner birth, beside new Uint8Array(n).
const flags = [process.argv.length > 99, process.argv.length < 99];
function make(useT: boolean, n: number) {
  return useT ? new Uint8Array(n) : Buffer.alloc(n);
}
for (const useT of flags) {
  const b = make(useT, 16);
  for (let i = 0; i < b.length; i++) b[i] = i * 17;
  let s = 0;
  for (let i = 0; i < b.length; i++) s += b[i];
  b[3] = 300;
  b[4] = -1;
  b[5] = 2.7;
  b[20] = 1;
  console.log(useT, s, b[3], b[4], b[5], b[16], b[20], b.length);
}
const c = Buffer.alloc(8, 7);
c[1] = 1;
console.log(c[0] + c[1] + c[7], c.toString("hex"));
const d = Buffer.alloc(4);
d[0] = 65;
d[1] = 66;
console.log(d.toString("latin1"), d.buffer.byteLength >= 4, Buffer.isBuffer(d));
const p = Buffer.allocUnsafe(8);
p.fill(0);
p[2] = 5;
console.log(p[2], p.length);
