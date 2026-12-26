// pipeline() calls back for the stream and for the response of a server.
import * as http2 from "node:http2";
import { pipeline, Readable } from "node:stream";

const events = (stream: any, end: (log: string[]) => void) => {
  const log: string[] = [];
  for (const e of ["pipe", "unpipe", "finish"]) stream.on(e, () => log.push(e));
  pipeline(Readable.from(["a", "b"]), stream, (e: any) => { log.push("callback " + e?.code); end(log); });
};
const logged: Promise<void>[] = [];
const report = (name: string, stream: any) =>
  logged.push(new Promise((r) => events(stream, (log) => { console.log(name, log.join(" ")); r(); })));
const s = http2.createServer();
s.on("stream", (st: any, h: any) => {
  if (h[":path"] !== "/stream") return;
  st.respond({ ":status": 200 });
  report("stream", st);
});
s.on("request", (q: any, r: any) => { if (q.url === "/response") report("response", r); });
await new Promise<void>((r) => s.listen(0, () => r()));
const c = http2.connect(`http://127.0.0.1:${(s.address() as any).port}`);
for (const path of ["/stream", "/response"]) {
  const q = c.request({ ":path": path });
  let body = "";
  q.setEncoding("utf8");
  q.on("data", (d: string) => (body += d));
  q.end();
  await new Promise((r) => q.on("close", r));
  await Promise.all(logged);
  console.log(path, body, q.rstCode);
}
c.close();
s.close();
process.exit(0);
