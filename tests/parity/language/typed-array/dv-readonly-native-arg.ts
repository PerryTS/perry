// R-DV-READONLY (dv_watch.rs): a DataView of a watch handed to a native as
// an argument (not the receiver) opens the watch: fs.readSync and
// crypto.randomFillSync write the owner's bytes through it (CWN A13).
// The loop over the view reads the written bytes after the call.
import * as crypto from "crypto";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";

function fill(u: Uint8Array, k: number): void {
  for (let i = 0; i < u.length; i++) u[i] = (i * k) & 255;
}
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "dv-native-arg-"));
const p = path.join(dir, "in.bin");
const src = new Uint8Array(64);
for (let i = 0; i < src.length; i++) src[i] = 250 - i;
fs.writeFileSync(p, src);

// A13r: readSync into the DataView in the middle of the loop.
function a13r(v: Uint8Array, dv: DataView, fd: number): number {
  let s = 0;
  for (let i = 0; i < 28; i++) {
    if (i === 9) fs.readSync(fd, dv, 0, 16, 0);
    s = (s * 31 + v[i]) >>> 0;
  }
  return s;
}
{
  const u = new Uint8Array(64);
  fill(u, 19);
  const v = u.subarray(8, 40);
  const dv = new DataView(v.buffer, v.byteOffset, 32);
  const fd = fs.openSync(p, "r");
  console.log("A13r", a13r(v, dv, fd), dv.getUint8(12), v[12], u[20]);
  fs.closeSync(fd);
}
// A13c: randomFillSync into the DataView in the middle of the loop.
function a13c(v: Uint8Array, dv: DataView): number {
  let same = 0;
  for (let i = 0; i < 28; i++) {
    if (i === 5) crypto.randomFillSync(dv);
    if (v[i] === ((i * 23) & 255)) same++;
  }
  return same;
}
{
  const u = new Uint8Array(64);
  fill(u, 23);
  const v = u.subarray(0, 32);
  const dv = new DataView(v.buffer, 0, 32);
  const same = a13c(v, dv);
  console.log("A13c", same < 12 ? "filled" : "not-filled");
}
fs.rmSync(dir, { recursive: true });
