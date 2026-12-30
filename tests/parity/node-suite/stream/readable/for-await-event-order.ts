// `for await` takes its chunks with read(): the stream does not flow, no
// 'pause' or 'data' machinery shows, and 'end' waits for the last chunk.
import { Readable } from "node:stream";

async function run(name: string, objects: boolean, highWaterMark: number, step: () => Promise<void> | void) {
  const log: string[] = [];
  let next = 0;
  const stream = new Readable({
    objectMode: objects,
    highWaterMark,
    read() {
      log.push("read" + next);
      const chunk = next === 6 ? null : objects ? { id: next } : "part" + next;
      next++;
      this.push(chunk);
    },
  });
  for (const event of ["pause", "end"]) stream.on(event, () => log.push(event));
  for await (const chunk of stream) {
    log.push("got " + (objects ? chunk.id : chunk));
    log.push(stream.readableFlowing + " " + stream.readableLength + " " + stream.readableEnded);
    await step();
  }
  console.log(name, log.join(", "), "| done", stream.destroyed);
}

await run("objects", true, 3, () => {});
await run("objects one ahead", true, 1, () => {});
await run("objects slow", true, 3, () => new Promise((done) => setImmediate(done)));
await run("bytes", false, 8, () => {});
await run("bytes slow", false, 8, () => new Promise((done) => setImmediate(done)));

// The last chunk comes before 'end', also when the source ends at once.
{
  const log: string[] = [];
  const stream = new Readable({ objectMode: true, read() {} });
  stream.on("end", () => log.push("end"));
  setImmediate(() => { stream.push({ id: 1 }); stream.push(null); });
  for await (const chunk of stream) log.push("got " + chunk.id + " " + stream.readableEnded);
  console.log(log.join(", "));
}

// Leaving after the last chunk still aborts the stream.
{
  const stream = new Readable({ objectMode: true, read() {} });
  stream.on("error", (error: any) => console.log("error", error.name, error.code));
  setImmediate(() => { stream.push(1); stream.push(null); });
  for await (const chunk of stream) { console.log("got", chunk); break; }
  await new Promise((done) => setImmediate(done));
}
