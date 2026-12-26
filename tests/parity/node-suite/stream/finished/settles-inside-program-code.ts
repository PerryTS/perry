// finished() calls back once, as in Node, when a getter or a listener hook of the program settles it.
import { PassThrough, finished } from "node:stream";
import { EventEmitter } from "node:events";
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
{
  const stream = new PassThrough(); const abort = new AbortController(); const calls: string[] = [];
  stream.on("newListener", (event) => { if (event === "end") abort.abort(); });
  finished(stream, { signal: abort.signal }, (error: any) => calls.push(error?.name ?? "ok"));
  await wait(5); console.log("abort in newListener:", calls.join());
}
{
  const stream: any = new EventEmitter(); const calls: string[] = []; let armed = false;
  stream.write = () => true; stream.pipe = () => stream; stream.readable = true; stream.readableEnded = false;
  Object.defineProperty(stream, "destroyed", { get() { if (armed) { armed = false; stream.emit("error", new Error("getter")); } return false; } });
  finished(stream, { writable: false }, (error: any) => calls.push(error?.message ?? "ok"));
  armed = true; stream.emit("end");
  await wait(5); console.log("error in the destroyed getter:", calls.join());
}
{
  const stream = new PassThrough(); const abort = new AbortController(); const calls: string[] = [];
  stream.on("error", () => {});
  finished(stream, { signal: abort.signal }, (error: any) => calls.push(error?.name));
  stream.on("removeListener", (event) => { if (event === "end") stream.emit("error", new Error("in cleanup")); });
  abort.abort();
  await wait(5); console.log("error in removeListener:", calls.join());
}
