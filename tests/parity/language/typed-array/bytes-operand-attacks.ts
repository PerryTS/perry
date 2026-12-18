// R-BYTES-OPERAND attacks (perry-wpfacts Protocol::BytesOperand): the data
// operand of fs.writeFileSync / fs.appendFileSync on a typed array, Buffer
// or DataView reads only its bytes, so the view stays proven; every other
// operand is touched as before (`Any`). Compared with node, plain and
// PERRY_VERIFY_FACTS=1. Proven: the loops over B1's view and B2's Buffer.
import * as fs from "fs";
import * as os from "os";
import * as path from "path";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "bytes-operand-"));
function sum(r: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < r.length; i++) s = (s * 31 + r[i]) >>> 0;
  return s;
}
function back(p: string): string {
  const b = fs.readFileSync(p);
  let s = 0;
  for (let i = 0; i < b.length; i++) s = (s * 31 + b[i]) >>> 0;
  return b.length + ":" + s;
}
function code(f: () => void): string {
  try {
    f();
    return "ok";
  } catch (e) {
    return (e as any).code || (e as Error).name;
  }
}

// B1: a view written, then looped over (proven).
function b1(v: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < v.length; i++) {
    v[i] = (v[i] * 7 + i) & 255;
    s = (s * 31 + v[i]) >>> 0;
  }
  return s;
}
{
  const u = new Uint8Array(96);
  for (let i = 0; i < u.length; i++) u[i] = i * 3;
  const v = u.subarray(16, 80);
  const p = path.join(dir, "b1.bin");
  fs.writeFileSync(p, v);
  console.log("B1", back(p), b1(v), sum(v), u[16]);
}
// B2: a Buffer owner appended twice.
{
  const b = Buffer.alloc(40);
  for (let i = 0; i < b.length; i++) b[i] = 255 - i;
  const p = path.join(dir, "b2.bin");
  fs.writeFileSync(p, "head");
  fs.appendFileSync(p, b);
  fs.appendFileSync(p, b.subarray(4, 12));
  let s = 0;
  for (let i = 0; i < b.length; i++) s = (s * 31 + b[i]) >>> 0;
  console.log("B2", back(p), s);
}
// B2d: a DataView written.
{
  const u = new Uint8Array(24);
  for (let i = 0; i < u.length; i++) u[i] = i + 40;
  const dv = new DataView(u.buffer, 4, 12);
  const p = path.join(dir, "b2d.bin");
  fs.writeFileSync(p, dv);
  console.log("B2d", back(p), dv.getUint32(0));
}
// B3: a Proxy over a view (stays open; node: ERR_INVALID_ARG_TYPE).
{
  const u = new Uint8Array(8);
  const p = path.join(dir, "b3.bin");
  console.log("B3", code(() => fs.writeFileSync(p, new Proxy(u, {}) as any)));
}
// B4: a non-view object whose toString detaches a view's buffer.
{
  const u = new Uint8Array(16);
  for (let i = 0; i < u.length; i++) u[i] = i;
  const o = {
    u,
    toString(): string {
      (this.u.buffer as any).transfer();
      return "x";
    },
  };
  const p = path.join(dir, "b4.bin");
  console.log("B4", code(() => fs.writeFileSync(p, o as any)), u.length);
}
// B5: the path operand stays any-key.
{
  const u = new Uint8Array(6);
  const p = { get href(): string { return "file:///nonexistent"; }, u };
  console.log("B5", code(() => fs.writeFileSync(p as any, u)));
}
// B6: process.stdout.write of a view (no change).
{
  const u = new Uint8Array([66, 54, 10]);
  process.stdout.write(u);
  console.log("B6", sum(u));
}
fs.rmSync(dir, { recursive: true });
