// fs.writeSync and fs.writeFileSync read `data.byteLength` with [[Get]], so an
// accessor on the view runs, as many times as Node's argument handling reads it.
import * as fs from "fs";
import * as os from "os";
import * as path from "path";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perry-17221-"));
const file = (name: string) => path.join(dir, name);

function counted<T extends ArrayBufferView>(view: T): { view: T; count: () => number } {
  let n = 0;
  const real = view.byteLength;
  Object.defineProperty(view, "byteLength", { get() { n++; return real; } });
  return { view, count: () => n };
}

const fd = fs.openSync(file("sync.bin"), "w");
let c = counted(new Uint8Array(8));
console.log("writeSync(fd, u8)", fs.writeSync(fd, c.view), c.count());
c = counted(new Uint8Array(8));
console.log("writeSync(fd, u8, 2)", fs.writeSync(fd, c.view, 2), c.count());
c = counted(new Uint8Array(8));
console.log("writeSync(fd, u8, 1, 3)", fs.writeSync(fd, c.view, 1, 3), c.count());
c = counted(new Uint8Array(8));
console.log("writeSync(fd, u8, {offset})", fs.writeSync(fd, c.view, { offset: 4 }), c.count());
c = counted(new Uint8Array(8));
console.log("writeSync(fd, u8, {length})", fs.writeSync(fd, c.view, { length: 5 }), c.count());
const buf = counted(Buffer.from("hello"));
console.log("writeSync(fd, buffer)", fs.writeSync(fd, buf.view), buf.count());
const str = "text";
console.log("writeSync(fd, string)", fs.writeSync(fd, str));
fs.closeSync(fd);
console.log("sync size", fs.statSync(file("sync.bin")).size);

c = counted(new Uint8Array(16));
fs.writeFileSync(file("whole.bin"), c.view);
console.log("writeFileSync(path, u8)", c.count(), fs.statSync(file("whole.bin")).size);
c = counted(new Uint8Array(0));
fs.writeFileSync(file("empty.bin"), c.view);
console.log("writeFileSync(path, empty)", c.count());
const fd2 = fs.openSync(file("fd.bin"), "w");
c = counted(new Uint8Array(4));
fs.writeFileSync(fd2, c.view);
console.log("writeFileSync(fd, u8)", c.count());
fs.closeSync(fd2);

// The getter's throw is writeFileSync's; the file was opened first.
const thrower = new Uint8Array(16);
Object.defineProperty(thrower, "byteLength", { get() { throw new RangeError("from getter"); } });
try {
  fs.writeFileSync(file("throws.bin"), thrower);
  console.log("wrote");
} catch (e) {
  console.log("writeFileSync threw", e instanceof RangeError, (e as Error).message);
}
console.log("opened before the read", fs.existsSync(file("throws.bin")));
const fd3 = fs.openSync(file("throws2.bin"), "w");
try {
  fs.writeSync(fd3, thrower);
  console.log("wrote");
} catch (e) {
  console.log("writeSync threw", e instanceof RangeError, (e as Error).message);
}
fs.closeSync(fd3);

// The issue's case: the first read transfers the buffer, the second throws.
const u = new Uint8Array(16);
Object.defineProperty(u, "byteLength", { get() { (this.buffer as any).transfer(); return 16; } });
try {
  fs.writeFileSync(file("transfer.bin"), u);
  console.log("wrote");
} catch (e) {
  console.log("transfer threw", e instanceof TypeError);
}

// The write is bounded by the length the accessor reported, even when it
// grows a length-tracking view's buffer.
function growing(): Uint8Array {
  const ab = new ArrayBuffer(8, { maxByteLength: 32 });
  const view = new Uint8Array(ab);
  Object.defineProperty(view, "byteLength", { get() { ab.resize(16); return 8; } });
  return view;
}
const fd4 = fs.openSync(file("grow.bin"), "w");
console.log("writeSync(fd, growing)", fs.writeSync(fd4, growing()));
console.log("writeSync(fd, growing, {})", fs.writeSync(fd4, growing(), {}));
fs.closeSync(fd4);
console.log("grow size", fs.statSync(file("grow.bin")).size);
fs.writeFileSync(file("grow2.bin"), growing());
console.log("writeFileSync(path, growing)", fs.statSync(file("grow2.bin")).size);
const fd5 = fs.openSync(file("grow3.bin"), "w");
fs.writeFileSync(fd5, growing());
fs.closeSync(fd5);
console.log("writeFileSync(fd, growing)", fs.statSync(file("grow3.bin")).size);

// writeFileSync writes the reported length; 0 or 0n writes nothing.
for (const reported of [3, 0, 0n] as any[]) {
  let n = 0;
  const view = new Uint8Array(8);
  Object.defineProperty(view, "byteLength", { get() { n++; return reported; } });
  fs.writeFileSync(file("reported.bin"), view);
  console.log("writeFileSync reported", typeof reported, String(reported), n, fs.statSync(file("reported.bin")).size);
}

// A supplied length is never read from byteLength, nonfinite ones included,
// and goes through validateOffsetLengthWrite.
const fd6 = fs.openSync(file("lengths.bin"), "w");
for (const length of [NaN, Infinity, -Infinity, -1, 100, 2.5]) {
  for (const form of ["options", "args"]) {
    c = counted(new Uint8Array(8));
    try {
      const n = form === "options" ? fs.writeSync(fd6, c.view, { length }) : fs.writeSync(fd6, c.view, 0, length);
      console.log("length", form, length, "wrote", n, c.count());
    } catch (e: any) {
      console.log("length", form, length, e.code, e.message, c.count());
    }
  }
}
try {
  fs.writeSync(fd6, new Uint8Array(8), 9);
} catch (e: any) {
  console.log("offset past end", e.code, e.message);
}
c = counted(new Uint8Array(8));
console.log("writeSync(fd, u8, null)", fs.writeSync(fd6, c.view, null as any), c.count());
const f64 = new Float64Array([1, 2]);
console.log("writeSync(fd, f64)", fs.writeSync(fd6, f64));
console.log("writeSync(fd, dataview)", fs.writeSync(fd6, new DataView(new ArrayBuffer(6))));
fs.closeSync(fd6);

fs.rmSync(dir, { recursive: true });
