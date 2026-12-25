// The bytes each request puts on the wire, from a raw net server.
import http from "node:http";
import net from "node:net";
type Step = (req: any) => void;
const wait = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));
let seen = ""; let conns = 0;
const server = net.createServer((socket) => {
  conns++; let buf = "";
  socket.on("error", () => {});
  socket.on("data", (d) => {
    seen += d.toString("latin1"); buf += d.toString("latin1");
    const at = buf.indexOf("\r\n\r\n");
    if (at < 0) return;
    const head = buf.slice(0, at).toLowerCase();
    const body = buf.slice(at + 4);
    const length = /content-length: (\d+)/.exec(head);
    const done = head.includes("transfer-encoding") ? /(^|\r\n)0\r\n([^\r]+\r\n)*\r\n$/.test(body) : length ? body.length >= +length[1] : true;
    if (head.includes("expect") && !seen.includes("<100>")) { seen += "<100>"; socket.write("HTTP/1.1 100 Continue\r\n\r\n"); return; }
    if (done) { buf = ""; setTimeout(() => socket.write("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n" + (head.startsWith("head") ? "" : "ok")), 20); }
  });
});
await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
const port = (server.address() as any).port;
async function run(name: string, options: any, steps: any[], agent: any = false) {
  seen = ""; const events: string[] = [];
  const req = http.request({ host: "127.0.0.1", port, agent, method: "POST", path: "/x", timeout: 0, ...options });
  for (const e of ["drain", "finish", "close", "continue"]) req.on(e, () => events.push(e));
  req.on("error", (e: any) => events.push("error " + e.code));
  const over = new Promise<void>((r) => req.on("close", r));
  req.on("response", (res: any) => { events.push("response"); res.resume(); res.on("end", () => events.push("end")); });
  for (const step of steps) { try { step(req); } catch (e: any) { events.push("throws " + e.code); } if ((step as any).wait) await wait(15); }
  await Promise.race([over, wait(400)]);
  if (!req.destroyed && !events.includes("close")) { events.push("open"); req.destroy(); await wait(5); }
  console.log(name, JSON.stringify(seen.replaceAll(String(port), "PORT")), events.join(","));
}
const w = (d: any, e?: any): Step => (r) => r.write(d, e);
const end = (d?: any, e?: any): Step => (r) => r.end(d, e);
const pause: Step = Object.assign((_r: any) => {}, { wait: true });
await run("none", {}, [end()]);
await run("one write", {}, [w("abc"), end()]);
await run("two writes", {}, [w("abc"), w("defg"), end()]);
await run("writes apart", {}, [w("abc"), pause, w("defg"), pause, w("h"), w("i"), end("j")]);
await run("write end chunk", {}, [w("abc"), end("de")]);
await run("end chunk", {}, [end("hello")]);
await run("end buffer", {}, [end(Buffer.from([1, 2, 255]))]);
await run("end latin1", {}, [end("é", "latin1")]);
await run("own length", { headers: { "Content-Length": 5 } }, [w("ab"), end("cde")]);
await run("wrong length", { headers: { "Content-Length": 2 } }, [w("ab"), end("cde")]);
await run("short length", { headers: { "Content-Length": 9 } }, [w("ab"), end("cde")]);
await run("own chunked", { headers: { "Transfer-Encoding": "chunked" } }, [end("abc")]);
await run("get", { method: "GET" }, [end()]);
await run("get body", { method: "GET" }, [w("abc"), end("d")]);
await run("get end body", { method: "GET" }, [end("d")]);
await run("delete body", { method: "DELETE" }, [end("abc")]);
await run("delete length", { method: "DELETE", headers: { "Content-Length": "3" } }, [end("abc")]);
await run("delete chunked", { method: "DELETE", headers: { "Transfer-Encoding": "chunked" } }, [w("abc"), end()]);
await run("head", { method: "HEAD" }, [end()]);
await run("options", { method: "OPTIONS" }, [end("x")]);
await run("expect", { headers: { Expect: "100-continue" } }, [pause, pause, w("abc"), end()]);
await run("expect length", { headers: { Expect: "100-continue", "Content-Length": 3 } }, [pause, pause, end("abc")]);
await run("flush", {}, [(r) => r.flushHeaders(), pause, w("abc"), end()]);
await run("flush now", {}, [(r) => r.flushHeaders(), end("abc")]);
await run("nodelay", {}, [(r) => r.setNoDelay(true), (r) => r.setSocketKeepAlive(true, 100), end("abc")]);
await run("cork", {}, [(r) => r.cork(), w("a"), w("bc"), (r) => r.uncork(), w("d"), end()]);
await run("cork twice", {}, [(r) => r.cork(), (r) => r.cork(), w("a"), (r) => r.uncork(), pause, w("bc"), (r) => r.uncork(), pause, end()]);
await run("cork end", {}, [(r) => r.cork(), w("a"), end("bc")]);
await run("cork later", {}, [w("0"), pause, (r) => r.cork(), w("a"), w("b"), pause, (r) => r.uncork(), end()]);
await run("empty chunk", {}, [w(""), w("a"), w(Buffer.alloc(0)), end("")]);
await run("trailers", { headers: { Trailer: "X-T" } }, [w("a"), (r) => r.addTrailers({ "X-T": "v", "X-U": ["1", "2"] }), end()]);
await run("trailers array", {}, [w("a"), (r) => r.addTrailers([["X-T", "v"]]), end()]);
await run("headers", { headers: { "X-B": 1, "x-a": ["1", "2"], Cookie: ["a=1", "b=2"], host: "h" } }, [(r) => r.setHeader("X-C", "3"), (r) => r.appendHeader("x-c", "4"), (r) => r.appendHeader("X-New", ["5", "6"]), (r) => r.setHeaders(new Map([["foo", "bar"]])), (r) => r.setHeader("X-B", "7"), end()]);
await run("raw headers", { headers: ["X-B", "1", "X-B", "2", "Host", "h"] }, [end("x")]);
await run("raw pairs", { headers: [["X-B", "1"], ["X-B", "2"]] }, [end("x")]);
await run("remove connection", {}, [(r) => r.removeHeader("Connection"), end("x")]);
await run("remove length", {}, [(r) => r.removeHeader("content-length"), end("x")]);
await run("remove te", {}, [(r) => r.removeHeader("transfer-encoding"), w("x"), end()]);
await run("no defaults", { setDefaultHeaders: false }, [end("x")]);
await run("no host", { setHost: false }, [end("x")]);
await run("auth", { auth: "a:b" }, [end()]);
await run("close header", { headers: { Connection: "close" } }, [end("x")]);
await run("set after", {}, [w("a"), (r) => r.setHeader("a", "b"), (r) => r.removeHeader("a"), (r) => r.appendHeader("a", "b"), (r) => r.setHeaders(new Map()), end()]);
await run("bad chunk", {}, [w(5), w(null), w({}), w(undefined), end("a")]);
await run("bad encoding", {}, [w("a", "nope"), end("a")]);
await run("after end", {}, [end("a"), w("b"), end("c")]);
await run("double end", {}, [end("a"), end()]);
await run("utf16", {}, [w("ab", "utf16le"), w("6162", "hex"), w("YWI=", "base64"), end()]);
const agent = new http.Agent({ keepAlive: true, maxSockets: 1 });
conns = 0;
await run("kept 1", {}, [end("a")], agent);
await run("kept 2", {}, [w("b"), end("c")], agent);
await run("kept 3", { method: "GET" }, [end()], agent);
console.log("connections", conns);
seen = "";
await Promise.all([1, 2, 3].map((n) => new Promise<void>((done) => {
  const req = http.request({ host: "127.0.0.1", port, agent, method: "POST", path: "/" + n }, (res) => { res.resume(); res.on("end", () => done()); });
  req.write("w" + n); setTimeout(() => req.end("e" + n), n === 1 ? 20 : 0);
})));
console.log("one socket", JSON.stringify(seen.replaceAll(String(port), "PORT")), conns);
agent.destroy(); server.close();
