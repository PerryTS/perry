// The cost of a chunk does not grow with the array behind it, and a stream read
// by another one keeps its own state.
import { Readable, Writable } from "node:stream";

const items = Array.from({ length: 200_000 }, (_, i) => i);
let sum = 0;
for await (const item of Readable.from(items)) sum += item;
console.log("for await:", sum);

sum = 0;
await new Promise<void>((resolve) => {
  const slow = new Writable({
    objectMode: true,
    highWaterMark: 1,
    write(chunk, _encoding, callback) { sum += chunk; process.nextTick(callback); },
  });
  Readable.from(items).pipe(slow).on("finish", resolve);
});
console.log("slow sink:", sum);

const source = Readable.from([1, 2, 3]);
const seen: any[] = [];
for await (const item of Readable.from(source)) seen.push(item);
console.log("from a stream:", seen.join(), source.readableLength, source.destroyed, source.readableEnded);
