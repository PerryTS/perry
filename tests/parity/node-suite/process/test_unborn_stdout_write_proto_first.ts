// R-STDOUT-WRITE-UNBORN: the `write` of the prototype stdout inherits,
// written (through stderr, which shares it off a terminal) before stdout is
// first read: the first `process.stdout.write(...)` runs the written one.
const proto = Object.getPrototypeOf(process.stderr);
const saved = proto.write;
const seen: string[] = [];
proto.write = function (this: unknown, chunk: unknown) {
  seen.push(String(chunk) + ":" + (this === process.stdout));
  return true;
};
process.stdout.write("first");
proto.write = saved;
console.log("seen:", seen.join(","));
