import http2 from "node:http2";

// Sessions and streams of both sides tell of their listeners as they come and
// go, and keep the limit of setMaxListeners().
const lines: Record<string, string[]> = {};

function probe(name: string, target: any) {
  const log = (lines[name] = [] as string[]);
  const plain = () => {};
  const once = () => log.push("once ran");
  const which = (listener: any) =>
    listener === plain ? "plain" : listener === once ? "once" : listener.listener === once ? "wrapped once" : "other";
  log.push(`max ${target.getMaxListeners()} ${target.setMaxListeners(3) === target} ${target.getMaxListeners()}`);
  for (const bad of [-1, NaN, "a", undefined]) {
    try {
      target.setMaxListeners(bad);
    } catch (error: any) {
      log.push(`${error.name} ${error.code} ${error.message}`);
    }
  }
  // node's own listeners count too, of these two events.
  const left = (event: string) => (event.endsWith("Listener") ? "" : target.listenerCount(event));
  const onNew = (event: string, listener: any) => log.push(`new ${event} ${which(listener)} ${left(event)}`);
  const onRemoved = (event: string, listener: any) => log.push(`removed ${event} ${which(listener)} ${left(event)}`);
  target.on("newListener", onNew);
  target.on("removeListener", onRemoved);
  target.on("x", plain);
  target.once("x", once);
  log.push(`emit ${target.emit("x", 1)}`, `emit ${target.emit("x", 2)}`);
  target.off("x", plain);
  target.off("x", plain);
  target.prependOnceListener("y", once);
  target.emit("y");
  target.on("z", plain);
  target.once("z", once);
  target.removeAllListeners("z");
  target.once("data", once);
  target.off("data", once);
  target.off("newListener", onNew);
  target.on("silent", plain);
  target.off("removeListener", onRemoved);
  target.removeAllListeners("silent");
}

const server = http2.createServer();
server.on("session", (session) => {
  probe("server session", session);
});
server.on("stream", (stream) => {
  probe("server stream", stream);
  stream.respond();
  stream.end("x");
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
const client: any = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`, () => {});
probe("client session", client);
const ended = new Set<string>();
client.on("removeListener", (event: string) => {
  if (["connect", "close"].includes(event)) ended.add(`removed ${event}`);
});
const request: any = client.request({ ":path": "/" });
probe("client stream", request);
request.on("removeListener", (event: string) => {
  if (event === "timeout") ended.add("removed timeout");
});
const late = () => {};
request.setTimeout(10_000, late);
request.setTimeout(0, late);
request.resume();
await new Promise<void>((done) => request.on("close", () => done()));
await new Promise<void>((done) => client.close(() => done()));
await new Promise<void>((done) => server.close(() => done()));
for (const name of ["client session", "client stream", "server session", "server stream"]) {
  console.log(`-- ${name}`);
  for (const line of lines[name]) console.log(line);
}
console.log([...ended].join(", "));
