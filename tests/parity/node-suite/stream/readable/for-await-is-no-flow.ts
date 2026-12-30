// `for await` never makes the stream flow: neither 'resume' nor 'pause' is
// emitted, whether the chunks come at once or later, or the loop leaves early.
import { Readable } from "node:stream";

async function run(name: string, objects: boolean, late: boolean, count: number, leave = false) {
  const log: string[] = [];
  let next = 0;
  const chunk = () => (objects ? { id: next++ } : "part" + next++);
  const read = late ? () => {} : function (this: Readable) { this.push(next === count ? null : chunk()); };
  const stream = new Readable({ objectMode: objects, read });
  for (const event of ["resume", "pause", "end"]) stream.on(event, () => log.push(event));
  if (late) {
    setImmediate(() => {
      while (next < count) stream.push(chunk());
      if (!leave) stream.push(null);
    });
  }
  let seen = 0;
  for await (const part of stream) {
    log.push("got " + (objects ? part.id : part));
    if (leave && ++seen === count) break;
  }
  await new Promise((done) => setImmediate(done));
  console.log(name, count, log.join(", "));
}

for (const objects of [true, false]) {
  for (const late of [true, false]) {
    for (const count of [0, 1, 3]) await run((objects ? "objects" : "bytes") + (late ? " late" : ""), objects, late, count);
  }
}
await run("leaves late", true, true, 2, true);
await run("leaves", true, false, 2, true);

// A stream that the program paused, or that ended before the loop, as well.
{
  const log: string[] = [];
  const stream = new Readable({ objectMode: true, read() {} });
  stream.on("resume", () => log.push("resume"));
  stream.pause();
  stream.push(1);
  stream.push(null);
  for await (const part of stream) log.push("got " + part);
  console.log("paused", log.join(", "));
}
