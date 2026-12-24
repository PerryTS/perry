// An http2 compat request as the body of a Request or a Response.
import http2 from "node:http2";
const server = http2.createServer(async (req: any, res: any) => {
  if (req.url === "/later") await new Promise((r) => setTimeout(r, 20));
  try {
    const w = req.url === "/response" ? new Response(req) : new Request("http://a/", { method: "POST", body: req, duplex: "half" } as any);
    res.end(String((await w.arrayBuffer()).byteLength));
  } catch (e: any) { res.end("threw " + e.message); }
});
server.listen(0, "127.0.0.1", async () => {
  const c = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
  for (const path of ["/now", "/later", "/response"]) for (const n of [10, 60000]) {
    const s = c.request({ ":path": path, ":method": "POST" });
    let t = ""; s.on("data", (d: any) => (t += d));
    s.end(Buffer.alloc(n, 97));
    await new Promise((r) => s.on("end", r)); console.log(path, n, t);
  }
  c.close(); server.close();
});
