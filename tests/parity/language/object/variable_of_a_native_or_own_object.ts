// A variable that a node module's factory may fill can hold any object: its
// methods are the ones of the object it holds.
import http from "node:http";
import net from "node:net";
import tls from "node:tls";
import dns from "node:dns";
import stream from "node:stream";
import * as readline from "node:readline";
import { Worker } from "node:worker_threads";
class Own {
  line = "own line"; method = "own method";
  get path() { return "own path"; }
  end(...a: any[]) { return "end" + a; }
  write(...a: any[]) { return "write" + a; }
  on(...a: any[]) { return "on" + a; }
  close() { return "close"; }
  destroy() { return "destroy"; }
  resume() { return "resume"; }
  cancel() { return "cancel"; }
  postMessage(x: any) { return "post" + x; }
}
class Louder extends stream.PassThrough { write(...a: any[]): any { return "louder"; } }
const own: any = new Own();
const never = process.argv.length > 50;
const input = () => readline.createInterface({ input: new stream.PassThrough() });
const show = (name: string, f: () => any) => { try { console.log(name, f()); } catch (e: any) { console.log(name, "threw", e.name); } };

show("request", () => { let c: any; if (never) c = http.request("http://x"); else c = own; return [c.end(), c.write("a"), c.on("a"), c.destroy(), c.path, c.method]; });
show("request ||", () => { const c: any = (never && http.request("http://x")) || own; return [c.end(1), c.write(1, 2)]; });
show("request ?:", () => { const c: any = never ? http.request("http://x") : own; return [c.end(1), c.write(1, 2)]; });
show("captured", () => { let c: any = own; const f = () => c.end() + c.close(); if (never) c = http.request("http://x"); return f(); });
show("socket", () => { let c: any = new net.Socket(); c.destroy(); c = own; return [c.end(1), c.write(1), c.resume()]; });
show("tls", () => { let c: any = own; if (never) c = tls.connect(1); return [c.end(1), c.write(1)]; });
show("readline", () => { let c: any; if (never) c = input(); else c = own; return [c.close(), c.on("x"), c.line]; });
show("readline replaced", () => { let c: any = input(); c.close(); c = own; return [c.close(), c.on("x"), c.line]; });
show("resolver", () => { let c: any = own; if (never) c = new dns.Resolver(); return [c.cancel()]; });
show("resolver replaced", () => { let c: any = new dns.Resolver(); c.cancel(); c = own; return [c.cancel()]; });
show("worker", () => { let c: any = own; if (never) c = new Worker("x"); return [c.postMessage(1), c.on(2)]; });
show("stream", () => { let c: any = own; if (never) c = new stream.PassThrough(); return [c.write(1), c.end(), c.on(1), c.resume()]; });
show("stream replaced", () => { let c: any = new stream.PassThrough(); const first = c.write("x"); c = own; return [first, c.write(1), c.on(2), c.resume()]; });
show("subclass", () => { let c: any = new stream.PassThrough(); c = new Louder(); return [c.write(1)]; });
show("patched", () => { const c: any = new stream.PassThrough(); c.write = () => "patched"; return [c.write(1)]; });
class Holder { h: any = own; fill() { if (never) this.h = http.request("http://x"); } use() { return [this.h.end(), this.h.write(2)]; } }
show("field", () => { const f = new Holder(); f.fill(); return f.use(); });
const use = (req: http.IncomingMessage, res: http.ServerResponse) => [(req as any).on(1), res.end() as any, (req as any).method];
show("parameters", () => use(own, own));
show("undefined", () => { let c: any; if (never) c = http.request("http://x"); return c.end(); });
show("null", () => { let c: any = null; if (never) c = input(); return c.close(); });
show("number", () => { let c: any = 5; if (never) c = input(); return c.close(); });
show("no method", () => { let c: any = { end: 1 }; if (never) c = http.request("http://x"); return c.end(); });

let server: any; if (never) server = own; else server = http.createServer((q: any, s: any) => { s.write("x"); s.end(q.method); });
server.listen(0, "127.0.0.1", () => {
  let request: any = own; if (!never) request = http.request({ port: server.address().port, host: "127.0.0.1", method: "PUT" }, (r: any) => {
    let body = ""; r.on("data", (d: any) => { body += d; }); r.on("end", () => { console.log("real", r.statusCode, body); server.close(); });
  });
  request.write("a"); request.end();
});
let reader: any = own; const source: any = new stream.PassThrough(); if (!never) reader = readline.createInterface({ input: source });
reader.on("line", (l: any) => console.log("line", l)); reader.on("close", () => console.log("closed"));
source.write("one\ntwo\n"); source.end();
