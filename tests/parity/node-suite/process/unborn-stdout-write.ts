// R-STDOUT-WRITE-UNBORN: `process.stdout.write(...)` before the stream is
// born writes like the stream's `write`: chunk, encoding, callback, return
// value. Every written `write` is what the call runs; the callee is read
// before the arguments.
const r1 = process.stdout.write("plain\n");
console.log("returns:", r1);
process.stdout.write(new Uint8Array([98, 121, 116, 101, 115, 10]));
process.stdout.write("aGkK", "base64");
process.stdout.write("cb one\n", () => console.log("callback one"));
process.stdout.write("cb two\n", "utf8", (err?: Error | null) => console.log("callback two", err == null));
process.stdout.on("resize", () => {});
const on = process.stdout.on("resize", () => {});
console.log("on returns the stream:", on === process.stdout);

const saved = process.stdout.write;
const seen: string[] = [];
process.stdout.write = function (this: unknown, chunk: unknown) {
  seen.push(String(chunk) + ":" + (this === process.stdout));
  return false;
} as typeof process.stdout.write;
const r2 = process.stdout.write("own write");
process.stdout.write = saved;
console.log("own write:", seen.join(","), r2);

// The callee is read before the arguments: the write the argument installs
// is not the one called.
process.stdout.write(
  (((process.stdout as any).write = () => {
    console.log("the new write ran");
    return true;
  }),
  "the read write ran\n"),
);
delete (process.stdout as any).write;
process.stdout.write("deleted own write\n");

Object.defineProperty(process.stdout, "write", {
  configurable: true,
  get() {
    seen.push("getter");
    return saved;
  },
});
process.stdout.write("via a getter\n");
delete (process.stdout as any).write;
console.log("seen:", seen.join(","));
