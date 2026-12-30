// peer.mjs MODE PORT N: the other side of a server or client under test (Node, not measured)
import http from "node:http"; import https from "node:https"; import http2 from "node:http2";
const [mode, port, n] = [process.argv[2], +process.argv[3], +process.argv[4]];
const items = []; for (let i = 0; i < 100; i++) items.push({ id: i, name: "item number " + i, price: i / 3, tags: ["x", "y"], ok: true });
// want: the bytes of the right answer; without it at least 11.
const MODES = {
  hello: { want: 11 }, h2: { want: 11 }, json: { body: JSON.stringify({ items }), type: "application/json" },
  upload: { body: "x".repeat(100 * 1024), type: "text/plain", want: 12 }, large: { want: 1 << 20, live: 4 }, close: { want: 11, close: true },
  headers: { want: 11, headers: Object.fromEntries(items.slice(0, 40).map((v) => ["x-request-" + v.id, v.name])) },
  https: { want: 11, tls: true }, "https-close": { want: 11, tls: true, close: true, live: 10 },
};
if (mode === "serve") http.createServer((q, r) => { r.writeHead(200, { "content-type": "application/json" }); r.end('{"id":1,"name":"an item"}'); }).listen(port, "127.0.0.1", () => console.log("up"));
else {
  const { body, type, want, headers = {}, tls, close, live: most = 50 } = MODES[mode];
  if (body) Object.assign(headers, { "content-type": type, "content-length": body.length });
  let left = n, live = 0, bad = 0;
  const done = () => { live--; go(); if (!live && left <= 0) { console.log("bad", bad, body?.length ?? ""); process.exit(bad ? 1 : 0); } };
  // With a limit of sockets the agent keeps them alive, whatever keepAlive says.
  const web = tls ? https : http;
  const agent = new web.Agent({ keepAlive: !close, maxSockets: close ? Infinity : most, rejectUnauthorized: false, maxCachedSessions: close ? 0 : 100 });
  const c = mode === "h2" && http2.connect("http://127.0.0.1:" + port);
  const one = () => {
    let len = 0;
    if (c) { const s = c.request({ ":path": "/" }); s.on("data", (d) => len += d.length); s.on("end", () => { if (len !== 11) bad++; done(); }); s.on("error", () => { bad++; }); s.end(); return; }
    const q = web.request({ port, host: "127.0.0.1", agent, method: body ? "POST" : "GET", headers }, (r) => { r.on("data", (d) => len += d.length); r.on("end", () => { if (r.statusCode !== 200 || (want ? len !== want : len < 11)) bad++; done(); }); });
    q.on("error", () => { bad++; done(); }); q.end(body);
  };
  const go = () => { while (live < most && left > 0) { left--; live++; one(); } };
  go();
}
