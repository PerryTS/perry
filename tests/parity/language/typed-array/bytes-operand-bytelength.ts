// parity-skip: perry's fs write does not run an own byteLength getter on its data yet (node throws TypeError); the facts already model the read
// R-BYTES-OPERAND (Protocol::BytesOperand): node reads `data.byteLength`
// with a [[Get]] before writing. An own `byteLength` getter on the view
// transfers its buffer; the facts model the read, so the getter's
// `this.buffer` read exposes the view (CWN B-a).
import * as fs from "fs";
import * as os from "os";
import * as path from "path";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "bytes-bl-"));
const p = path.join(dir, "o.bin");
function loop(v: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < v.length; i++) s = (s * 31 + (v[i] | 0)) >>> 0;
  return s;
}
const u = new Uint8Array(48);
for (let i = 0; i < u.length; i++) u[i] = i * 7 + 3;
const v = u.subarray(8, 24);
console.log("before", loop(v), v.length);
Object.defineProperty(v, "byteLength", {
  get(this: Uint8Array) {
    (this.buffer as any).transfer();
    return 16;
  },
});
let r = "ok";
try {
  fs.writeFileSync(p, v);
} catch (e) {
  r = (e as any).code || (e as Error).name;
}
const n = fs.existsSync(p) ? fs.readFileSync(p).length : -1;
console.log("Ba", r, n, loop(v), v.length, u.length);
fs.rmSync(dir, { recursive: true });
