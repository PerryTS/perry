// A next() that waits while its stream is destroyed and gets the
// _readableState of another one: every pull settles, in the order of the calls.
import { Duplex, Readable } from "node:stream";

for (const chunks of [[], ["a"], ["a", "b", "c"]]) {
  const other: any = new Readable({ read() {}, objectMode: true });
  for (const chunk of chunks) other.push(chunk);
  const stream: any = new Duplex({ objectMode: true, read() {}, write(_chunk, _encoding, callback) { callback(); } });
  const iterator = stream[Symbol.asyncIterator]();
  const log: string[] = [];
  const pull = (name: string) =>
    iterator.next().then(
      (result: any) => log.push(`${name}: ${result.done ? "done" : result.value}`),
      (error: any) => log.push(`${name}: ${error.code}`),
    );
  pull("first");
  stream.destroy();
  stream._readableState = other._readableState;
  pull("second");
  await new Promise((resolve) => setTimeout(resolve, 10));
  pull("third");
  await new Promise((resolve) => setTimeout(resolve, 10));
  console.log(chunks, log);
}
process.exit(0);
