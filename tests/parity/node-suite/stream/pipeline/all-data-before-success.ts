// A pipeline of streams reports success only when the sink received what its
// source had: chunks that wait for 'drain' come before the end, and a sink that
// the program ended before its source is an error. Pipelines with a function or
// a composed stage are not part of this case.
import { Duplex, PassThrough, Readable, Transform, Writable, pipeline } from "node:stream";
import { pipeline as pipelinePromise } from "node:stream/promises";
import { createGunzip, createGzip } from "node:zlib";

const wait = (ms: number) => new Promise<string>((r) => setTimeout(r, ms, "never settled"));
const code = (e: any) => (e ? (e.code ?? e.message) : "success");

// Everything the source has is buffered before the pipeline starts.
function buffered(chunks: any[], options: any = {}) {
  const stream = new PassThrough(options);
  for (const chunk of chunks) stream.write(chunk);
  stream.end();
  return stream;
}
function pushed(chunks: any[]) {
  const stream = new Readable({ read() {} });
  for (const chunk of chunks) stream.push(chunk);
  stream.push(null);
  return stream;
}
const big = () => Array.from({ length: 8 }, (_, i) => Buffer.alloc(10000, 65 + i));

async function slowSink(name: string, stages: any[], highWaterMark: number) {
  const seen: string[] = [];
  let bytes = 0;
  const sink = new Writable({
    highWaterMark,
    write(chunk, _e, cb) {
      bytes += chunk.length;
      if (chunk.length < 10) seen.push(String(chunk));
      setTimeout(cb, 2);
    },
  });
  sink.on("finish", () => seen.push("finish"));
  const result = await Promise.race([
    new Promise<string>((r) => (pipeline as any)(...stages, sink, (e: any) => r(code(e)))),
    wait(1000),
  ]);
  console.log(name + ":", result, bytes, seen.join());
}

const slowSource = () => {
  const stream = new Readable({ read() {} });
  setTimeout(() => {
    if (stream.destroyed) return;
    stream.push("a");
    stream.push(null);
  }, 40);
  return stream;
};
const silent = () => new Readable({ read() {} });
const ended = <T extends Writable>(stream: T) => {
  stream.end();
  return stream;
};
const sink = (options: any = {}) =>
  new Writable({
    write(_c, _e, cb) {
      cb();
    },
    ...options,
  });

async function endedSink(name: string, make: () => any[], after?: (stages: any[]) => void) {
  for (const form of ["callback", "promise"]) {
    const stages = make();
    const errors: string[] = [];
    stages.forEach((s, i) => s.on("error", (e: any) => errors.push(i + " " + code(e))));
    const settled =
      form === "callback"
        ? new Promise<string>((r) => (pipeline as any)(...stages, (e: any) => r(code(e))))
        : (pipelinePromise as any)(...stages).then(() => "success", code);
    after?.(stages);
    const result = await Promise.race([settled, wait(200)]);
    await wait(10);
    const destroyed = stages.map((s) => s.destroyed).join();
    console.log(`${name}, ${form}:`, result, "destroyed", destroyed, "last errored", !!stages[stages.length - 1].errored, errors.filter((e) => e.startsWith("0")).join());
  }
}

async function main() {
  await slowSink("pushed", [pushed(["a", "b", "c", "d"])], 2);
  await slowSink("PassThrough", [buffered(["aa", "bb", "cc"], { highWaterMark: 2 })], 2);
  await slowSink("two PassThroughs", [buffered(["aa", "bb", "cc"]), new PassThrough()], 2);
  await slowSink("three PassThroughs", [buffered(["aa", "bb", "cc"]), new PassThrough(), new PassThrough()], 2);
  await slowSink("default highWaterMark", [buffered(big())], 16384);
  await slowSink("default highWaterMark, PassThrough", [buffered(big()), new PassThrough()], 16384);
  await slowSink("gzip and gunzip", [buffered(big()), createGzip(), createGunzip()], 16384);
  await slowSink("no data", [pushed([])], 2);

  await endedSink("ended", () => [slowSource(), ended(sink())]);
  await endedSink("ended, silent source", () => [silent(), ended(sink())]);
  await endedSink("ended, asynchronous final", () => [
    slowSource(),
    ended(sink({ final: (cb: any) => setTimeout(cb, 3) })),
  ]);
  await endedSink("ended Duplex", () => [
    slowSource(),
    ended(
      new Duplex({
        read() {
          this.push(null);
        },
        write: (_c, _e, cb) => cb(),
      }).resume(),
    ),
  ]);
  await endedSink("ended PassThrough", () => [slowSource(), ended(new PassThrough().resume())]);
  await endedSink("ended in the middle", () => [slowSource(), ended(new PassThrough()), sink()]);
  await endedSink("ended after pipeline()", () => [slowSource(), sink()], (s) => s[1].end());
  // The Transform ends its output itself; its input is still open.
  await endedSink("output ended early", () => {
    const source = new Readable({ read() {} });
    source.push("1");
    setTimeout(() => source.push(null), 10);
    const first = new Transform({
      transform(chunk, _e, cb) {
        this.push(chunk);
        this.push(null);
        cb();
      },
    });
    return [source, first, sink()];
  });
  await endedSink("source ended first", () => [ended(new PassThrough()), sink()]);
}

main();
