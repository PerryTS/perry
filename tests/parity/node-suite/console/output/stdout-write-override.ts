// console.log writes through an overridden process.stdout.write (#15622).
// Node's global console calls process.stdout.write once per call, with
// `this` = process.stdout, and swallows whatever that write throws. The
// parity runner merges stdout and stderr, so every override below marks or
// captures what it receives instead of relying on which stream it lands on.
const rawErr = process.stderr.write.bind(process.stderr);
const original = process.stdout.write;

console.log("before override");

// The issue's program: route console.log to stderr.
(process.stdout as any).write = (c: any, a?: any, b?: any) =>
  rawErr("[stderr] " + String(c), typeof a === "function" ? a : b);
console.log("goes to stderr in Node");
console.log("a", 1, { b: 2 });

// One write per call, receiving the whole formatted line.
const seen: string[] = [];
let receiverIsStdout = true;
(process.stdout as any).write = function (this: unknown, chunk: unknown) {
  if (this !== process.stdout) receiverIsStdout = false;
  seen.push(String(chunk));
  return true;
};
console.log("a", 1, { b: 2 });
console.log("%s=%d", "n", 42);
console.info("info");
console.log();
console.group("group");
console.log("indented");
console.groupEnd();
console.count("calls");

// A write that calls console.log recurses through the override, as in Node.
let depth = 0;
(process.stdout as any).write = (c: any) => {
  depth++;
  rawErr(`[depth ${depth}] ${String(c)}`);
  if (depth < 3) console.log("nested " + depth);
  depth--;
  return true;
};
console.log("outer");

// A throwing write: Node's console swallows the error.
(process.stdout as any).write = () => {
  throw new Error("boom");
};
let escaped = "no";
try {
  console.log("dropped by a throwing write");
} catch (e) {
  escaped = "yes: " + (e as Error).message;
}

// A write that is not a function: Node's console swallows the TypeError.
(process.stdout as any).write = 5;
console.log("dropped by a non-function write");

process.stdout.write = original;
console.log("after restore");
console.log("captured:", JSON.stringify(seen));
console.log("this is process.stdout:", receiverIsStdout);
console.log("throw escaped console.log:", escaped);
