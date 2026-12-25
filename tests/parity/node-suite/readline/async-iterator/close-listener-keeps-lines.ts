// The lines that wait while the loop body runs, when the input ends or the
// interface closes meanwhile: a 'close' listener does not take them away.
import { createInterface } from "node:readline";
import { PassThrough, Readable } from "node:stream";

const pause = () => new Promise((resolve) => setTimeout(resolve, 5));

async function run(name: string, input: Readable, closeAt = "") {
  const face = createInterface({ input });
  const seen: string[] = [];
  let closes = 0;
  face.on("close", () => { closes++; });
  for await (const line of face) {
    seen.push(line);
    if (line === closeAt) face.close();
    await pause();
  }
  console.log(name, JSON.stringify(seen), closes);
}

await run("newline at the end:", Readable.from(["a\nb\nc\n"]));
await run("no newline:", Readable.from(["a\nb\nc"]));
const open = new PassThrough();
open.write("a\nb\nc\n");
await run("close() in the loop:", open, "b");
const late = new PassThrough();
setTimeout(() => late.write("1\n2\n"), 2);
setTimeout(() => late.end("tail"), 4);
await run("late tail:", late);

// The listener comes when the input has already ended.
const face = createInterface({ input: Readable.from(["x\ny\nz"]) });
const seen: string[] = [];
for await (const line of face) {
  if (seen.length === 0) { await pause(); face.on("close", () => {}); }
  seen.push(line);
}
console.log("late listener:", JSON.stringify(seen));
