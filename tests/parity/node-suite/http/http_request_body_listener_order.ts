// A server request body reaches every listener order Node supports: `'end'` registered before
// `'data'` (effect's NodeStream.toArrayBuffer does `once("error")`, `once("end")`, then
// `on("data")`), `once` for `'end'` and `'data'`, several `'end'` listeners, and listeners attached ...
import { createServer } from "node:http";
const routes: Record<string, (req: any, done: (s: string) => void) => void> = {
  "/data-then-end": (req, done) => { const b: Buffer[] = []; req.on("data", (c: Buffer) => b.push(c)); req.on("end", () => done(Buffer.concat(b).toString())); },
  "/end-then-data": (req, done) => { const b: Buffer[] = []; req.on("end", () => done(Buffer.concat(b).toString())); req.on("data", (c: Buffer) => b.push(c)); },
  "/once-end-then-data": (req, done) => { const b: Buffer[] = []; req.once("error", () => done("error")); req.once("end", () => done(Buffer.concat(b).toString())); req.on("data", (c: Buffer) => b.push(c)); },
  "/data-then-once-end": (req, done) => { const b: Buffer[] = []; req.on("data", (c: Buffer) => b.push(c)); req.once("end", () => done(Buffer.concat(b).toString())); },
  "/once-data": (req, done) => { const b: Buffer[] = []; req.once("data", (c: Buffer) => b.push(c)); req.on("end", () => done(Buffer.concat(b).toString())); },
  "/two-ends": (req, done) => { const b: Buffer[] = []; let n = 0; const fin = () => { if (++n === 2) done(Buffer.concat(b).toString() + " x2"); }; req.once("end", fin); req.on("data", (c: Buffer) => b.push(c)); req.on("end", fin); },
  "/later": (req, done) => { setTimeout(() => { const b: Buffer[] = []; req.once("end", () => done(Buffer.concat(b).toString())); req.on("data", (c: Buffer) => b.push(c)); }, 20); },
  "/empty-end": (req, done) => { req.once("end", () => done("empty")); req.on("data", () => {}); },
};
const server = createServer((req, res) => {
  const route = routes[req.url!];
  route(req, (s) => res.end(`${req.url} ${typeof req.once} ${s}`));
});
server.listen(0, "127.0.0.1", async () => {
  const port = (server.address() as any).port;
  for (const path of Object.keys(routes)) {
    const body = path === "/empty-end" ? "" : "body:" + path.length;
    const text = await fetch(`http://127.0.0.1:${port}${path}`, { method: "POST", body, signal: AbortSignal.timeout(3000) })
      .then((r) => r.text()).catch((e) => `${path} ${e.name}`);
    console.log(text);
  }
  server.close();
});
