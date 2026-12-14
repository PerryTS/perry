// readvSync / writevSync validate `buffers` as an ArrayBufferView[] before
// the fd; a number, string, object or an array holding a non-view throws.
import * as fs from "node:fs";

const fd = fs.openSync(process.argv[1], "r");
const bad: any[] = [3.14, "hello", { length: 3 }, new Uint8Array(4), ["x"]];
for (const buffers of bad) {
  for (const name of ["readvSync", "writevSync"]) {
    try {
      (fs as any)[name](fd, buffers);
      console.log(name, "ok");
    } catch (error: any) {
      console.log(name, error.code, error.message);
    }
  }
}
try {
  fs.readvSync("not-an-fd" as any, 3.14 as any);
} catch (error: any) {
  console.log("buffers before fd:", error.code);
}
console.log(fs.readvSync(fd, [Buffer.alloc(2)]));
class Buffers extends Array<Buffer> {}
const sub = new Buffers();
sub.push(Buffer.alloc(3));
console.log("subclass:", fs.readvSync(fd, sub, 0));
fs.closeSync(fd);

const fh = await fs.promises.open(process.argv[1], "r");
for (const name of ["readv", "writev"]) {
  const result = (fh as any)[name](3.14);
  console.log(name, "returns a promise:", result instanceof Promise);
  await result.then(
    () => console.log(name, "resolved"),
    (error: any) => console.log(name, "rejected", error.code),
  );
}
await fh.close();
