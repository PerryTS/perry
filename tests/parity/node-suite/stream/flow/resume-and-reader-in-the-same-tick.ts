// The flow starts on the tick after resume(), so a listener, a pipe() or a
// pipeline() that comes later in the same tick gets the buffered chunks.
import { PassThrough, Readable, Writable, pipeline } from "node:stream";

const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));
const sink = (log: string[], name: string) =>
  new Writable({
    write(chunk, _encoding, callback) { log.push(name + chunk); callback(); },
    final(callback) { log.push(name + "end"); callback(); },
  });
const sources: Record<string, () => any> = {
  PassThrough() { const stream = new PassThrough(); stream.write("a"); stream.write("b"); return stream; },
  Readable() { const stream = new Readable({ read() {} }); stream.push("a"); stream.push("b"); return stream; },
};
const readers: Record<string, (stream: any, log: string[]) => void> = {
  data(stream, log) { stream.resume(); stream.on("data", (chunk: any) => log.push(`${chunk}`)); },
  pipe(stream, log) { stream.resume(); stream.pipe(sink(log, "")); },
  "two pipes"(stream, log) { stream.pipe(sink(log, "1")); stream.pipe(sink(log, "2")); },
  pipeline(stream, log) { stream.resume(); pipeline(stream, sink(log, ""), (error) => log.push(error ? "failed" : "ok")); },
  "pipeline with a function"(stream, log) {
    stream.resume();
    const mark = async function* (source: any) { for await (const chunk of source) yield chunk + "!"; };
    pipeline(stream, mark, sink(log, ""), (error) => log.push(error ? "failed" : "ok"));
  },
  "for await"(stream, log) {
    stream.resume();
    (async () => { for await (const chunk of stream) log.push(`${chunk}`); log.push("done"); })();
  },
  "pause again"(stream, log) {
    stream.resume();
    stream.pause();
    stream.on("data", (chunk: any) => log.push(`${chunk}`));
    log.push("" + stream.readableLength);
    setTimeout(() => { log.push("" + stream.readableLength); stream.resume(); }, 2);
  },
  nobody(stream, log) { stream.resume(); log.push("" + stream.readableLength); },
};
for (const source of Object.keys(sources)) {
  for (const reader of Object.keys(readers)) {
    const log: string[] = [];
    const stream = sources[source]();
    readers[reader](stream, log);
    if (source === "PassThrough") stream.end("c");
    else { stream.push("c"); stream.push(null); }
    await wait(6);
    console.log(`${source}, ${reader}:`, log.join(), stream.readableLength);
  }
}
