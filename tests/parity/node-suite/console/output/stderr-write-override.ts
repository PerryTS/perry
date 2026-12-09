// console.error, console.warn and console.assert write through an overridden
// process.stderr.write, as console.log does through process.stdout.write.
// Node's global console calls `write(line, errorHandler)` once per call, with
// `this` = the stream; `errorHandler` is a function of length 1. The parity
// runner merges stdout and stderr, so the overrides capture what they receive
// and the results print after both writes are restored.
const originalOut = process.stdout.write;
const originalErr = process.stderr.write;

const seen: string[] = [];
let receiverIsStderr = true;
(process.stderr as any).write = function (this: unknown, chunk: unknown, cb: unknown) {
  if (this !== process.stderr) receiverIsStderr = false;
  seen.push(`${String(chunk)}|${typeof cb}|${(cb as Function).length}`);
  return true;
};
console.error("error", 1, { b: 2 });
console.warn("%s=%d", "n", 42);
console.assert(false, "assert message");
console.assert(true, "not printed");
console.error();

// stdout writes receive the same error handler.
let stdoutHandler = "";
(process.stdout as any).write = (_chunk: unknown, cb: unknown) => {
  stdoutHandler = `${typeof cb}|${(cb as Function).length}`;
  return true;
};
console.log("to stdout");

// A stderr write that calls console.error recurses through the override.
const nested: string[] = [];
let depth = 0;
(process.stderr as any).write = (c: any) => {
  depth++;
  nested.push(`[depth ${depth}] ${String(c)}`);
  if (depth < 3) console.error("nested " + depth);
  depth--;
  return true;
};
console.error("outer");

// A throwing write: Node's console swallows the error.
(process.stderr as any).write = () => {
  throw new Error("boom");
};
let escaped = "no";
try {
  console.error("dropped by a throwing write");
} catch (e) {
  escaped = "yes: " + (e as Error).message;
}

process.stdout.write = originalOut;
process.stderr.write = originalErr;
console.log("captured:", JSON.stringify(seen));
console.log("this is process.stderr:", receiverIsStderr);
console.log("stdout error handler:", stdoutHandler);
console.log("nested:", JSON.stringify(nested));
console.log("throw escaped console.error:", escaped);
