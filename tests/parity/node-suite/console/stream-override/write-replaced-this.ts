// console.log / console.error call a replaced process.stdout.write / process.stderr.write
// with `this` = the stream; a throwing replacement is swallowed; a getter-installed write runs.
const out = process.stdout as any;
const err = process.stderr as any;
const origOut = out.write.bind(out);
const origErr = err.write.bind(err);
const seen: string[] = [];
out.write = function (this: unknown, chunk: unknown, cb: unknown) {
  seen.push(`out this===stdout:${this === process.stdout} chunk:${JSON.stringify(String(chunk))} cb:${typeof cb}`);
  return true;
};
err.write = function (this: unknown, chunk: unknown) {
  seen.push(`err this===stderr:${this === process.stderr} chunk:${JSON.stringify(String(chunk))}`);
  return true;
};
console.log("a", 1);
console.error("b", 2);
delete out.write;
delete err.write;
let calls = 0;
Object.defineProperty(out, "write", {
  configurable: true,
  get() {
    calls++;
    return function (this: unknown, chunk: unknown) {
      seen.push(`getter this===stdout:${this === process.stdout} ${JSON.stringify(String(chunk))}`);
      return true;
    };
  },
});
console.log("c");
delete out.write;
out.write = function () {
  seen.push("throwing");
  throw new Error("boom");
};
console.log("d");
delete out.write;
origOut(seen.join("\n") + "\n");
origOut(`getter reads>=1: ${calls >= 1}\n`);
console.log("restored");
origErr("done\n");
