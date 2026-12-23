import http from "node:http";
import net from "node:net";
import { once } from "node:events";
import { PassThrough, Readable } from "node:stream";

// `req` as the body of a Request or a Response is read to its end.
const wrap: Record<string, (req: any) => any> = {
  request: (req) => new Request("http://a/", { method: "POST", body: req, duplex: "half" } as any),
  response: (req) => new Response(req),
  web: (req) => wrap.request(Readable.toWeb(req)),
};
let settled: (value: string) => void;
const server = http.createServer(async (req, res) => {
  const [, kind, how] = req.url!.split("/");
  if (how === "later") await new Promise((r) => setTimeout(r, 20));
  if (how === "part") await once(req, "data");
  if (how === "readable") await once(req, "readable");
  try {
    const wrapped = wrap[kind](req);
    if (how === "abort") {
      wrapped.text().then(
        (t: string) => settled(`resolved ${t.length}`),
        (e: any) => settled(`rejected ${e.name} ${e.code} ${e.message}`),
      );
      return;
    }
    const buffer = Buffer.from(await wrapped.arrayBuffer());
    res.end(`${buffer.length} ${buffer.every((b, i) => b === i % 251)} ${wrapped.bodyUsed} ${wrapped.headers.get("content-type")}`);
  } catch (e: any) {
    res.end(`threw ${e.name} ${e.message}`);
  }
});
server.listen(0, "127.0.0.1");
await once(server, "listening");
const port = (server.address() as any).port;

async function send(path: string, chunks: Buffer[]) {
  const req = http.request({ port, host: "127.0.0.1", method: "POST", path, agent: false });
  const answered = new Promise<any>((r, e) => req.on("response", r).on("error", e));
  for (const chunk of chunks) {
    req.write(chunk);
    await new Promise((r) => setTimeout(r, 5));
  }
  req.end();
  const res = await answered;
  let text = "";
  res.on("data", (chunk: Buffer) => (text += chunk));
  await new Promise((r) => res.on("end", r));
  return text;
}
const bytes = (n: number) => Buffer.from(Array.from({ length: n }, (_, i) => i % 251));
const split = (b: Buffer, at: number) => [b.subarray(0, at), b.subarray(at)];

for (const kind of ["request", "response", "web"]) {
  for (const how of ["now", "later", "readable"]) {
    for (const n of [0, 10, 200000]) {
      console.log(kind, how, n, "->", await send(`/${kind}/${how}`, n ? split(bytes(n), n / 2) : []));
    }
  }
  if (kind !== "web") console.log(kind, "read in part ->", await send(`/${kind}/part`, split(bytes(10), 5)));
  const aborted = new Promise<string>((r) => (settled = r));
  const socket = net.connect(port, "127.0.0.1");
  socket.on("error", () => {});
  socket.write(`POST /${kind}/abort HTTP/1.1\r\nHost: a\r\nContent-Length: 100\r\n\r\npart`);
  await new Promise((r) => setTimeout(r, 20));
  socket.destroy();
  console.log(kind, "abort", await aborted);
}

// A client's response, which is read the same way.
const slow = http.createServer((_req, res) => {
  res.write("one ");
  setTimeout(() => res.end("two"), 10);
});
slow.listen(0, "127.0.0.1");
await once(slow, "listening");
const incoming = await new Promise<any>((r) =>
  http.get({ port: (slow.address() as any).port, host: "127.0.0.1", agent: false }, r),
);
console.log("client response", await wrap.response(incoming).text());
slow.close();

// A plain Node stream whose data comes later.
const through = new PassThrough();
setTimeout(() => through.write("one "), 5);
setTimeout(() => through.end("two"), 10);
console.log("stream", await wrap.request(through).text());
server.close();
