// R-TA-SLICE-OWNER (ta_slice.rs): Node's Buffer.prototype.slice is a VIEW
// (buffer_view), never the owner `slice` makes for a typed array. A write
// through a Buffer slice is seen in the Buffer, also at a call site whose
// receiver holds both a Buffer and a Uint8Array (CWN S-a).
function sum(r: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < r.length; i++) s = (s * 31 + r[i]) >>> 0;
  return s;
}
// Sa1: a Buffer slice written; the write shows in the Buffer.
{
  const b = Buffer.alloc(16);
  for (let i = 0; i < b.length; i++) b[i] = i + 1;
  const s = b.slice(0, 8);
  s[0] = 7;
  for (let i = 1; i < s.length; i++) s[i] = (s[i] * 3) & 255;
  console.log("Sa1", b[0], b[3], s.length, sum(s), sum(b));
}
// Sa2: one slice site, receivers Buffer and Uint8Array.
{
  const b = Buffer.alloc(16);
  const u = new Uint8Array(16);
  for (let i = 0; i < 16; i++) {
    b[i] = 100 + i;
    u[i] = 200 + i;
  }
  const out: string[] = [];
  for (const x of [b, u] as Uint8Array[]) {
    const r = x.slice(2, 10);
    for (let i = 0; i < r.length; i++) r[i] = (r[i] + 5) & 255;
    out.push(r.length + ":" + sum(r) + ":" + x[2]);
  }
  console.log("Sa2", out.join(" "), b[2], u[2]);
}
// Sa3: a function called with a Buffer and a Uint8Array.
function cut(x: Uint8Array): Uint8Array {
  const r = x.slice(0, 6);
  r[1] = 99;
  return r;
}
{
  const b = Buffer.alloc(8);
  const u = new Uint8Array(8);
  for (let i = 0; i < 8; i++) {
    b[i] = i;
    u[i] = 50 + i;
  }
  const rb = cut(b);
  const ru = cut(u);
  console.log("Sa3", b[1], u[1], sum(rb), sum(ru));
}
