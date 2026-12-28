import { finished, PassThrough, pipeline, Readable, Writable } from "node:stream";
import { createServer } from "node:http";
import { connect, createServer as createNetServer } from "node:net";

// How many arguments the callbacks of end(), write(), finished() and pipeline()
// get when nothing failed: a wrapper that counts them sees node's number.
const count = (name: string) =>
  function (...args: any[]) {
    console.log(name, args.length, args.map((a) => (a == null ? String(a) : a.code ?? a.message ?? typeof a)));
  };
const sink = (options: any = {}) => new Writable({ write(_c, _e, done) { done(); }, ...options });
const wait = () => new Promise((done) => setTimeout(done, 10));

sink().end(count("end()"));
sink().end("x", count("end(chunk)"));
sink({ final: (done: any) => setTimeout(done, 1) }).end(count("end, slow final"));
sink().write("x", count("write"));
await wait();
class Sub extends Writable {
  _write(_c: any, _e: any, done: any) { done(); }
  _final(done: any) { console.log("_final's callback declares", done.length); done(); }
}
new Sub().end("x", count("subclass end"));
await wait();
const over = sink();
over.end();
await wait();
over.end(count("end twice"));
finished(over, count("finished after"));
await wait();
const failing = sink({ final: (done: any) => done(new Error("final")) });
failing.on("error", () => {});
failing.end(count("end, failed final"));
await wait();
finished(Readable.from(["a"]).resume(), count("finished"));
pipeline(Readable.from(["a"]), sink(), count("pipeline"));
await wait();
pipeline(Readable.from(["a"]), new PassThrough(), sink(), count("pipeline of three"));
await wait();
pipeline(Readable.from(["a"]), async (s: any) => { for await (const _ of s); return "value"; }, count("pipeline to a function"));
await wait();
pipeline(Readable.from(["a"]), sink({ write: (_c: any, _e: any, done: any) => done(new Error("write")) }), count("pipeline, failed write"));
await wait();

const http = createServer((_req, res) => { res.write("a", count("res.write")); res.end("b", count("res.end")); });
await new Promise<void>((done) => http.listen(0, "127.0.0.1", () => done()));
await (await fetch(`http://127.0.0.1:${(http.address() as any).port}/`)).text();
await wait();
http.close();
http.closeAllConnections();
const net = createNetServer((s) => s.resume());
await new Promise<void>((done) => net.listen(0, "127.0.0.1", () => done()));
const socket = connect((net.address() as any).port, "127.0.0.1");
socket.resume();
socket.end("x", count("socket.end"));
await wait();
await wait();
net.close();
