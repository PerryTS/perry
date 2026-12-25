// Pulls that wait when the chunks are pushed get each chunk once, in order.
import { Readable } from "node:stream";

const text = ({ value, done }: any) => (done ? "done" : String(value));

for (const options of [{}, { objectMode: true }, { highWaterMark: 0 }]) {
  for (const pulls of [1, 2, 4]) {
    const stream = new Readable({ read() {}, ...options });
    const iterator = stream[Symbol.asyncIterator]();
    const waiting = Array.from({ length: pulls }, () => iterator.next());
    for (const chunk of ["a", "b", "c", null]) stream.push(chunk);
    const got = (await Promise.all(waiting)).map(text);
    while (got.at(-1) !== "done") got.push(text(await iterator.next()));
    console.log(JSON.stringify(options), pulls, got.join());
  }
}

const stream = new Readable({ read() {} });
const loop = (async () => {
  const got: string[] = [];
  for await (const chunk of stream) got.push(String(chunk));
  return got.join();
})();
stream.push("a");
stream.push("b");
stream.push(null);
console.log("for await", await loop);
