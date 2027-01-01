// What a program sees of a stream from inside `_read`, `_transform` and
// `_write`, for objects and for bytes, and which chunks take which way.
import { Readable, Transform, Writable } from "node:stream";
import { pipeline } from "node:stream/promises";

const seen: string[] = [];
const size = (chunk: any) => (Buffer.isBuffer(chunk) ? `${chunk.length} bytes` : JSON.stringify(chunk));

async function run(name: string, objectMode: boolean, chunks: any[], limit: number, late: boolean) {
  const queue = [...chunks];
  const answer = (done: () => void) => (late ? queueMicrotask(done) : done());
  const source: any = new Readable({
    objectMode,
    highWaterMark: limit,
    read() {
      seen.push(`read ${this.readableFlowing}`);
      seen.push(`push ${this.push(queue.length ? queue.shift() : null)}`);
    },
  });
  const middle: any = new Transform({
    objectMode,
    highWaterMark: limit,
    transform(chunk, encoding, done) {
      seen.push(`transform ${size(chunk)} ${encoding} ${this.writableLength}`);
      answer(() => done(null, chunk));
    },
  });
  const sink: any = new Writable({
    objectMode,
    highWaterMark: limit,
    write(chunk, encoding, done) {
      seen.push(`write ${size(chunk)} ${encoding} ${this.writableLength} ${this.writableNeedDrain}`);
      answer(() => {
        done();
        seen.push(`written ${this.writableLength}`);
      });
    },
  });
  sink.on("drain", () => seen.push("drain"));
  await pipeline(source, middle, sink);
  console.log(name);
  for (const line of seen.splice(0)) console.log(" ", line);
}

const objects = [{ a: 1 }, "", 0, Buffer.from("abc"), undefined, { b: 2 }];
const bytes = [Buffer.from("abc"), "text", Buffer.alloc(9), Buffer.from("z"), new Uint8Array(4)];
for (const late of [false, true]) {
  await run(`objects ${late}`, true, objects, 16, late);
  await run(`objects, full ${late}`, true, objects, 1, late);
  await run(`bytes ${late}`, false, bytes, 1024, late);
}
await run("bytes, full", false, bytes, 4, false);

// The program's own calls, corked and not.
const own: any = new Writable({ write(chunk, _encoding, done) { console.log("own", chunk.length); done(); } });
console.log(own.write(Buffer.from("one")), own.writableLength);
own.cork();
console.log(own.write(Buffer.from("three")), own.writableLength);
own.uncork();
console.log(own.writableLength);
Readable.from([Buffer.from("piped")], { objectMode: false }).pipe(own);
