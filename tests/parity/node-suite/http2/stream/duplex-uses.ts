import http2 from "node:http2"; import { pipeline, finished, PassThrough, Readable, Duplex, Writable } from "node:stream"; import { once, on, EventEmitter } from "node:events"; 
import * as sp from "node:stream/promises";

// The streams of a program read, pipe and wait for a stream of node:http2 as
// they do for any Duplex.
const server: any = http2.createServer();
server.on("stream", async (s: any, h: any) => {
  const p = h[":path"];
  if (p === "/pipeline") { s.respond(); pipeline(Readable.from(["a", "b", "c"]), s, (e: any) => console.log("pipeline", e)); }
  if (p === "/echo") { s.respond(); s.pipe(s); }
  if (p === "/iter") { let t = ""; for await (const c of s) t += c; s.respond({ "x-len": t.length }); s.end(t.toUpperCase()); }
  if (p === "/through") { s.respond(); await sp.pipeline(s, new PassThrough(), s); console.log("through done"); }
  if (p === "/fin") { finished(s, (e: any) => console.log("server finished", e)); s.respond(); s.end("z"); }
});
server.listen(0, "127.0.0.1"); await once(server, "listening");
const client: any = http2.connect(`http://127.0.0.1:${server.address().port}`); await once(client, "connect");
for (const path of ["/pipeline", "/echo", "/iter", "/through", "/fin"]) {
  const r: any = client.request({ ":path": path, ":method": "POST" });
  r.end("hello");
  const [h] = await once(r, "response");
  let t = ""; r.setEncoding("utf8"); for await (const c of r) t += c;
  console.log(path, h[":status"], h["x-len"], t, r.readableEnded, r.writableEnded, r.writableFinished, r instanceof Readable, r instanceof Writable, r instanceof Duplex);
}
const d = Object.create(server); d.tag = 1; console.log(d.listening, d.address().address, d.listenerCount("stream"), d instanceof EventEmitter);
Object.setPrototypeOf(server, { __proto__: Object.getPrototypeOf(server), extra() { return this.listening; } }); console.log(server.extra());
const r2: any = client.request({ ":path": "/fin" }); r2.resume(); const ac = new AbortController(); await once(r2, "close", { signal: ac.signal });
console.log(Object.entries(client).length > 0, { ...client }._eventsCount !== undefined);
client.close(); await once(client, "close"); server.close(); await once(server, "close"); console.log("end");
const late = server.address(); console.log(late, server.listening);
