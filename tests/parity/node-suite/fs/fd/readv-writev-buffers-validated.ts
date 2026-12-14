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
fs.closeSync(fd);
