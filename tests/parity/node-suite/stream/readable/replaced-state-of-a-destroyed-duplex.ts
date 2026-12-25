// A Duplex that was destroyed, as one is when both sides are done, and then
// gets the `_readableState` of another stream: its readable side reads from
// that state, and its writable side stays destroyed.
import { Duplex, PassThrough, Readable, Writable, isDestroyed, isErrored, isReadable, pipeline } from "node:stream";

const settle = () => new Promise((resolve) => setTimeout(resolve, 10));
const source = (...parts: string[]) => {
  const stream = new Readable({ read() {} });
  for (const part of parts) stream.push(part);
  stream.push(null);
  return stream;
};
const useUp = async (stream: any) => {
  const none = () => {};
  stream.on("data", none);
  await settle();
  stream.off("data", none);
  return stream;
};
const failed = async (stream: any) => {
  stream.on("error", () => {});
  stream.destroy(new Error("bad"));
  await settle();
  return stream;
};
const kinds: Record<string, () => Promise<any>> = {
  "PassThrough, used": () => { const stream = new PassThrough(); stream.end("old"); return useUp(stream); },
  "Duplex, used": () => {
    const stream = new Duplex({ read() {}, write(_chunk, _encoding, callback) { callback(); } });
    stream.push("old");
    stream.push(null);
    stream.end("w");
    return useUp(stream);
  },
  "PassThrough, destroyed": async () => { const stream = new PassThrough(); stream.destroy(); await settle(); return stream; },
  "PassThrough, failed": () => failed(new PassThrough()),
  "Readable, failed": () => failed(new Readable({ read() {} })),
  "PassThrough, live": async () => new PassThrough(),
};
const pull = (stream: any) => {
  let text = "";
  for (let chunk; (chunk = stream.read()) !== null; ) text += chunk;
  return text;
};
const iterate = async (stream: any) => {
  let text = "";
  for await (const chunk of stream) text += chunk;
  return text;
};
const reads: Record<string, (stream: any) => any> = {
  iterate,
  data: (stream) => new Promise((resolve) => {
    let text = "";
    stream.on("data", (chunk: any) => { text += chunk; });
    stream.on("end", () => resolve(text));
  }),
  pipe: (stream) => iterate(stream.pipe(new PassThrough())),
  read: pull,
  readable: (stream) => new Promise((resolve) => {
    let text = "";
    stream.on("readable", () => { text += pull(stream); });
    stream.on("end", () => resolve(text));
  }),
};
const readSide = (s: any) =>
  [s.destroyed, s.closed, s.errored?.message, s._readableState.destroyed, s.readableEnded, s.readableAborted, s.readableLength, isReadable(s), isErrored(s)].join();
const writeSide = (s: any) => {
  const state = s._writableState;
  return state && [s.writableEnded, s.writableFinished, state.destroyed, state.closed, state.errored?.message, (isDestroyed as any)(s)].join();
};

for (const [kind, make] of Object.entries(kinds)) {
  for (const [how, read] of Object.entries(reads)) {
    // Node's iterator also looks at the writable side: it rejects with its
    // error, and destroys a stream whose writable side is still open.
    if (how === "iterate" && ["PassThrough, failed", "PassThrough, live"].includes(kind)) continue;
    const stream = await make();
    const log: string[] = [];
    for (const name of ["end", "error", "finish", "close"]) stream.on(name, () => log.push(name));
    const before = readSide(stream);
    stream._readableState = (source("new", "er") as any)._readableState;
    const after = `${stream.readable},${readSide(stream)} / ${writeSide(stream)}`;
    const hang = new Promise((resolve) => setTimeout(resolve, 1000, "HANGS"));
    const text = await Promise.race([read(stream), hang]);
    await settle();
    console.log(`${kind}, ${how}: ${before} | ${after} | ${text} | ${stream.readable},${readSide(stream)} | ${log.join(" ")}`);
  }
}

// The writable side takes nothing, and destroy() has nothing left to do.
for (const kind of ["PassThrough, used", "PassThrough, destroyed"]) {
  const stream = await kinds[kind]();
  stream._readableState = (source("new") as any)._readableState;
  const log: string[] = [];
  stream.on("error", (error: any) => log.push("error " + error.code));
  stream.on("close", () => log.push("close"));
  const answered = stream.write("x", (error: any) => log.push("write " + error.code));
  await settle();
  console.log(kind, answered, stream.destroy() === stream, stream.destroyed, log.join(", "), await iterate(stream));
}

// The flags stay with their state when it goes back.
for (const kind of ["PassThrough, used", "PassThrough, failed", "PassThrough, live"]) {
  const stream = await kinds[kind]();
  const other: any = source("a", "b");
  const [own, given] = [stream._readableState, other._readableState];
  const first = readSide(stream);
  [stream._readableState, other._readableState] = [given, own];
  const swapped = [readSide(stream), other.destroyed, other.closed, other.errored?.message, other.readableEnded];
  [stream._readableState, other._readableState] = [own, given];
  console.log(`${kind}, and back:`, readSide(stream) === first, swapped.join(), readSide(other), await iterate(other));
}

// A state without an end: the loop hands out what it holds and finishes, or
// rejects with the error of the writable side.
for (const kind of ["PassThrough, used", "PassThrough, destroyed", "PassThrough, failed"]) {
  for (const parts of [[], ["a"], ["a", "b"]]) {
    const stream = await kinds[kind]();
    const other = new PassThrough();
    for (const part of parts) other.write(part);
    if (parts.length === 1) other.end();
    stream._readableState = (other as any)._readableState;
    let text = "";
    const loop = async () => {
      for await (const chunk of stream) text += chunk;
      return "done";
    };
    const hang = new Promise((resolve) => setTimeout(resolve, 1000, "HANGS"));
    console.log(`${kind}, no end:`, await Promise.race([loop(), hang]).catch((error) => error.message), text);
  }
}

// Two streams that read from one state: the first to reach its end ends.
for (const read of [(stream: any) => stream.resume(), pull]) {
  const [stream, other]: any[] = [new PassThrough(), new PassThrough()];
  const log: string[] = [];
  for (const name of ["finish", "end", "close"]) stream.on(name, () => log.push(name));
  stream.end("a");
  other.end("b");
  stream._readableState = other._readableState;
  await settle();
  read(stream);
  other.on("end", () => log.push("other end"));
  read(other);
  await settle();
  console.log("shared:", log.join(), stream.readableEnded, stream.closed);
}

// The error of the writable side also ends a pipeline, whatever the new state.
for (const make of [() => new Readable({ read() {} }), () => source(), () => new Readable({ read() {} }).destroy()]) {
  const stream = await kinds["PassThrough, failed"]();
  stream._readableState = (make() as any)._readableState;
  const sink = new Writable({ write(_chunk, _encoding, callback) { callback(); } });
  const result = new Promise((resolve) => pipeline(stream, sink, (error) => resolve(error?.message)));
  console.log("pipeline:", await Promise.race([result, new Promise((resolve) => setTimeout(resolve, 1000, "HANGS"))]));
}

// The error that `_destroy` reports reaches a side with its own flags.
{
  const donor: any = new Readable({ read() {} }).destroy();
  await settle();
  donor.destroyed = false;
  const stream: any = new Duplex({ read() {}, write() {}, destroy(_error, callback) { callback(new Error("late")); } });
  stream.on("error", (error: any) => console.log("error", error.message));
  stream._readableState = donor._readableState;
  stream.destroy();
  await settle();
  console.log(readSide(stream), "/", writeSide(stream));
}

// The body of a request that was read and put back.
{
  const stream: any = new PassThrough();
  stream.end("old");
  for await (const _chunk of stream);
  await settle();
  const next: any = new Readable({ read() {} });
  next.push("newer");
  next.push(null);
  stream._readableState = next._readableState;
  for await (const chunk of stream) console.log(String(chunk));
}
