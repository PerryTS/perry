// peer.mjs hello|json|h2|serve PORT N: the other side of a server or client under test (Node, not measured)
import http from "node:http"; import http2 from "node:http2";
const [mode, port, n] = [process.argv[2], +process.argv[3], +process.argv[4]];
if (mode === "serve") http.createServer((q, r) => { r.writeHead(200, { "content-type": "application/json" }); r.end('{"id":1,"name":"an item"}'); }).listen(port, "127.0.0.1", () => console.log("up"));
else {
  const items = []; for (let i = 0; i < 100; i++) items.push({ id: i, name: "item number " + i, price: i / 3, tags: ["x", "y"], ok: true });
  const body = mode === "json" ? JSON.stringify({ items }) : undefined;
  let left = n, live = 0, bad = 0;
  const done = () => { live--; go(); if (!live && left <= 0) { console.log("bad", bad, body?.length ?? ""); process.exit(bad ? 1 : 0); } };
  const agent = new http.Agent({ keepAlive: true, maxSockets: 50 });
  const c = mode === "h2" && http2.connect("http://127.0.0.1:" + port);
  const one = () => {
    let len = 0;
    if (c) { const s = c.request({ ":path": "/" }); s.on("data", (d) => len += d.length); s.on("end", () => { if (len !== 11) bad++; done(); }); s.on("error", () => { bad++; }); s.end(); return; }
    const q = http.request({ port, host: "127.0.0.1", agent, method: body ? "POST" : "GET", headers: body ? { "content-type": "application/json", "content-length": body.length } : {} }, (r) => { r.on("data", (d) => len += d.length); r.on("end", () => { if (r.statusCode !== 200 || len < 11) bad++; done(); }); });
    q.on("error", () => { bad++; done(); }); q.end(body);
  };
  const go = () => { while (live < 50 && left > 0) { left--; live++; one(); } };
  go();
}
