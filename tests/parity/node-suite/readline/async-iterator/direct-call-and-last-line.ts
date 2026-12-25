// `for await` over the createInterface call itself, and the line after the last newline.
import rl, { createInterface, createInterface as make } from "node:readline";
import * as readline from "node:readline";
import { PassThrough, Readable } from "node:stream";

const source = () => Readable.from(["a\nb\n", "c"]);

for await (const line of createInterface({ input: source() })) console.log("named:", line);
for await (const line of make({ input: source() })) console.log("renamed:", line);
for await (const line of readline.createInterface({ input: source() })) console.log("namespace:", line);
for await (const line of rl.createInterface({ input: source() })) console.log("default:", line);
for await (const line of (createInterface({ input: source(), crlfDelay: Infinity }) as any)) console.log("cast:", line);
for await (const line of createInterface({ input: source() }) satisfies AsyncIterable<string>) console.log("satisfies:", line);
const bound = createInterface({ input: source() });
for await (const line of bound) console.log("bound:", line);

async function inFunction() {
  for await (const line of createInterface({ input: source() })) console.log("function:", line);
}
await inFunction();

async function first() {
  const input = new PassThrough();
  input.write("first\nsecond\n");
  for await (const line of createInterface({ input })) return line;
}
console.log("return:", await first());

const late = new PassThrough();
setTimeout(() => late.write("x\ny"), 5);
setTimeout(() => late.end("z"), 15);
for await (const line of createInterface({ input: late })) console.log("late:", line);

function events(name: string, input: Readable, close = false) {
  return new Promise<void>((resolve) => {
    const out: string[] = [];
    const face = createInterface({ input });
    face.on("line", (line) => { out.push(line); if (close) face.close(); });
    face.on("close", () => { console.log(name, JSON.stringify(out)); resolve(); });
  });
}
await events("no newline:", source());
await events("newline:", Readable.from(["a\nb\n"]));
await events("one part:", Readable.from(["only"]));
await events("empty:", Readable.from([]));
await events("empty lines:", Readable.from(["\n\nq"]));
await events("closed first:", source(), true);
