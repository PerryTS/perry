// resume() reads a source to its end when nobody listens for its data.
import { Duplex, Readable } from "node:stream";

let steps = "";
function* generator() { try { yield "a"; yield "b"; } finally { steps += " generator done"; } }
async function* slow() { yield "a"; await new Promise((resolve) => setTimeout(resolve, 2)); yield "b"; steps += " slow done"; }
async function* failing() { yield "a"; throw new Error("source failed"); }
const sources: [string, () => any][] = [
  ["array", () => ["a", "b"]], ["empty", () => []], ["generator", generator], ["slow", () => slow()], ["failing", () => failing()],
];
const wraps: [string, (source: any) => any][] = [["Readable", (source) => Readable.from(source)], ["Duplex", (source) => Duplex.from(source)]];
for (const [wrap, from] of wraps) {
  for (const [name, source] of sources) {
    for (const when of ["now", "later"]) {
      steps = "";
      const stream = from(source());
      // Only 'error' and 'close': a listener for 'data' or 'end' would start the flow.
      let failure = "";
      stream.on("error", (error: Error) => { failure = error.message + ", "; });
      const result = new Promise((resolve) => stream.on("close", () => resolve(failure + "closed")));
      if (when === "later") await new Promise((resolve) => setTimeout(resolve, 2));
      stream.resume();
      const outcome = await Promise.race([result, new Promise((resolve) => setTimeout(resolve, 500, "never"))]);
      console.log(wrap, name, when + ":", outcome, stream.readableEnded, stream.destroyed, steps);
    }
  }
}

// A paused stream keeps its chunks.
const paused = Readable.from(["a", "b"]);
paused.resume();
paused.pause();
await new Promise((resolve) => setTimeout(resolve, 5));
const kept: string[] = [];
for await (const chunk of paused) kept.push(chunk);
console.log("paused:", kept.join());
