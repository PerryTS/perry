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

fs.rmSync(dir, { recursive: true });
