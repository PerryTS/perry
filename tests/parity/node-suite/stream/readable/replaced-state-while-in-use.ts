// A stream gets the `_readableState` of another one while something is still
// under way: a slow pipe, its own destroy(), or a flag written by hand.
import { Duplex, PassThrough, Readable, Writable, finished } from "node:stream";
import { finished as finishedPromise } from "node:stream/promises";

const settle = () => new Promise((resolve) => setTimeout(resolve, 20));
const limit = (work: Promise<unknown>) =>
  Promise.race([work, new Promise((resolve) => setTimeout(resolve, 1000, "HANGS"))]);
const source = (...parts: (string | null)[]): any => {
  const stream = new Readable({ read() {} });
  for (const part of parts) stream.push(part);
  return stream;
};
const kinds: Record<string, () => any> = {
  PassThrough: () => new PassThrough(),
  Duplex: () => new Duplex({ read() {}, write(_chunk, _encoding, callback) { callback(); } }),
  "Duplex, slow destroy": () =>
    new Duplex({ read() {}, destroy(error, callback) { setTimeout(callback, 5, error); } }),
};
const pull = (stream: any) => {
  let text = "";
  for (let chunk; (chunk = stream.read()) !== null; ) text += chunk;
  return text;
};

// Each write() of the sink answers false: the pipe waits for 'drain'.
for (const used of [true, false]) {
  for (const settled of [true, false]) {
    const stream: any = new PassThrough();
    if (used) stream.resume().end("old");
    await settle();
    const other = source("one ", "two ", "three", null);
    if (settled) await settle();
    stream._readableState = other._readableState;
    let text = "";
    const sink = new Writable({ highWaterMark: 1, write(chunk, _encoding, callback) { text += chunk; setImmediate(callback); } });
    const finished = new Promise((resolve) => sink.on("finish", () => resolve("finish")));
    stream.pipe(sink);
    console.log(`slow pipe, used ${used}, settled ${settled}:`, await limit(finished), text);
  }
}

// 'close' is still to come when the state is replaced: read() hands the new
// data out, but there is no 'data' and no 'end' after 'close'.
const uses: Record<string, (stream: any, out: (text: unknown) => void) => unknown> = {
  data: (stream, out) => stream.on("data", out),
  pipe: (stream, out) => stream.pipe(new PassThrough()).on("data", out).on("end", () => out("<end>")),
  read: (stream, out) => out(pull(stream)),
};
for (const kind of Object.keys(kinds)) {
  for (const use of Object.keys(uses)) {
    for (const [error, wait] of [[undefined, true], [new Error("bad"), true], [undefined, false]] as const) {
      // Without the wait the slow destroy() is not done when the use starts.
      if (!wait && kind === "Duplex, slow destroy") continue;
      const stream = kinds[kind]();
      const log: string[] = [];
      let text = "";
      for (const name of ["end", "error", "close"]) stream.on(name, () => log.push(name));
      stream.destroy(error);
      stream._readableState = source("new", null)._readableState;
      if (wait) await settle();
      uses[use](stream, (part) => { text += part; });
      await settle();
      console.log(`${kind}, ${use}, ${error?.message}, ${wait}: [${text}]`, log.join(), stream._readableState.closeEmitted, stream.readableEnded);
    }
  }
}
{
  const stream = kinds.PassThrough();
  stream.destroy();
  stream._readableState = source("a", "b", null)._readableState;
  await settle();
  let text = "";
  const loop = async () => { for await (const chunk of stream) text += chunk; return "done"; };
  console.log("loop after close:", await limit(loop()), text);
}

// A state given as soon as 'end' was heard is read like any other.
for (const kind of ["PassThrough", "Duplex"]) {
  for (const use of ["data", "pipe", "read"]) {
    const stream = kinds[kind]();
    stream.end();
    if (kind === "Duplex") stream.push(null);
    await new Promise((resolve) => stream.resume().on("end", resolve));
    stream._readableState = source("new", null)._readableState;
    let text = "";
    uses[use](stream, (part) => { text += part; });
    await settle();
    console.log(`${kind}, ${use}, after end: [${text}]`, stream._readableState.closeEmitted, stream.readableEnded);
  }
}

// The 'close' of an explicit destroy() is still to come, also after 'end'.
for (const kind of Object.keys(kinds)) {
  const stream = kinds[kind]();
  if (kind === "PassThrough") stream.end();
  else stream.push(null);
  await new Promise((resolve) => stream.resume().on("end", resolve));
  const log: string[] = [];
  for (const name of ["end", "close"]) stream.on(name, () => log.push(name));
  stream.destroy();
  stream._readableState = source("new", null)._readableState;
  await settle();
  stream.on("data", (chunk: unknown) => log.push("data " + chunk));
  await settle();
  console.log(`${kind}, destroy after end:`, log.join(), stream._readableState.closeEmitted, stream.readableEnded);
}

// A loop reads the chunks of a destroyed state before it fails.
for (const error of [undefined, new Error("donor")]) {
  const other = source("a", "b");
  other.on("error", () => {}).destroy(error);
  await settle();
  const stream = kinds.PassThrough().on("error", () => {});
  stream._readableState = other._readableState;
  let text = "";
  const loop = async () => { for await (const chunk of stream) text += chunk; return "done"; };
  console.log("loop over a destroyed state:", await limit(loop().catch((reason) => reason.code ?? reason.message)), text);
}

// destroy() asks the flag of both sides, as the program left it.
for (const how of ["not written", "after", "before", "donor", "own"]) {
  const stream = kinds.Duplex();
  const other = source().destroy();
  await settle();
  const log: string[] = [];
  stream.on("close", () => log.push("close"));
  if (how === "before") other._readableState.destroyed = false;
  if (how === "donor") other.destroyed = false;
  stream._readableState = other._readableState;
  if (how === "after") stream._readableState.destroyed = false;
  if (how === "own") stream.destroyed = false;
  const flags = [stream.destroyed, stream._readableState.destroyed, stream._writableState.destroyed].join();
  stream.destroy();
  stream.destroy();
  await settle();
  console.log(`flag ${how}:`, flags, stream.destroyed, log.join());
}

// The queued 'close' belongs to the state that the stream has when it comes.
type Reader = (stream: any, out: (text: unknown) => void) => void;
const readers: Record<string, Reader> = {
  data: (stream, out) => { stream.on("data", out); },
  pipe: (stream, out) => {
    const slow = new Writable({ highWaterMark: 1, write(chunk, _encoding, done) { out(chunk); setImmediate(done); } });
    stream.pipe(slow.on("finish", () => out("<finish>")));
  },
  loop: async (stream, out) => {
    try { for await (const chunk of stream) out(chunk); out("<done>"); } catch (error: any) { out(`<${error.message}>`); }
  },
  finished: (stream, out) => { finished(stream, { writable: false }, (error) => out(error ? error.message : "ok")); },
  promise: (stream, out) => { finishedPromise(stream, { writable: false }).then(() => out("ok"), (error) => out(error.message)); },
};
for (const kind of ["Duplex", "PassThrough"]) for (const when of ["same turn", "one job later", "closed"]) for (const error of [undefined, new Error("own")]) for (const emitClose of when === "one job later" ? [true] : [true, false]) {
  const lines = await Promise.all(Object.keys(readers).filter((name) => name !== "finished" || when === "same turn").map(async (name) => {
    const options = { emitClose, read() {}, write(_chunk: unknown, _encoding: unknown, done: () => void) { done(); } };
    const stream: any = kind === "Duplex" ? new Duplex(options) : new PassThrough({ emitClose });
    const next = source("a", "b", null);
    const events: string[] = [];
    for (const event of ["end", "error", "close"]) stream.on(event, () => events.push(event));
    let text = "";
    stream.destroy(error);
    if (when === "one job later") await null;
    if (when === "closed") await settle();
    stream._readableState = next._readableState;
    readers[name](stream, (part) => { text += part; });
    await settle();
    await settle();
    return `${name} [${text}] ${events.join()} ${stream._readableState.closeEmitted}`;
  }));
  console.log(`${kind}, ${when}, ${error?.message}, emitClose ${emitClose}: ${lines.join("; ")}`);
}

// A Readable keeps its slow pipe, also when it is destroyed in the same turn.
for (const destroyed of [false, true]) {
  const stream: any = new Readable({ read() {} });
  stream._readableState = source("a", "b", null)._readableState;
  let text = "";
  readers.pipe(stream, (part) => { text += part; });
  if (destroyed) stream.destroy();
  await settle();
  await settle();
  console.log("Readable to a slow destination:", destroyed, text);
}

// A state given by a listener of 'close' or 'error', or by what waits for them.
for (const kind of ["Duplex", "PassThrough"]) for (const event of ["close", "error"]) for (const how of ["listener", "promise"]) {
  const lines = await Promise.all(["data", "loop", "promise"].map(async (name) => {
    const stream: any = kinds[kind as "Duplex"]();
    stream.on("error", () => {});
    let text = "";
    const give = () => {
      stream._readableState = source("a", "b", null)._readableState;
      readers[name](stream, (part) => { text += part; });
    };
    if (how === "listener") stream.once(event, give);
    else new Promise((resolve) => stream.once(event, resolve)).then(give);
    stream.destroy(event === "error" ? new Error("own") : undefined);
    await settle();
    await settle();
    return `${name} [${text}] ${stream._readableState.closeEmitted}`;
  }));
  console.log(`${kind}, ${event} ${how}: ${lines.join("; ")}`);
}

// pipe() of a state that ended elsewhere, before the queued 'close', ends its destination.
for (const kind of ["Duplex", "PassThrough"]) {
  const ended = source("z", null).resume();
  await settle();
  const stream: any = kinds[kind as "Duplex"]();
  stream.destroy();
  stream._readableState = ended._readableState;
  let text = "";
  readers.pipe(stream, (part) => { text += part; });
  await settle();
  console.log(`${kind}, pipe of an ended state: ${text}`);
}
