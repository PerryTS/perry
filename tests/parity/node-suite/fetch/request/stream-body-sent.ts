import http from "node:http";
import { once } from "node:events";
// `fetch` sends a stream body whole, and an abort does not wait for its end.
const server = http.createServer(async (req, res) => {
  const chunks: Buffer[] = [];
  try {
    for await (const c of req) chunks.push(c as Buffer);
  } catch {
    return;
  }
  res.end(`${req.method} ${Buffer.concat(chunks).toString()} ${req.headers["content-type"]} ${req.headers["x-a"]}`);
});
server.listen(0, "127.0.0.1");
await once(server, "listening");
const url = `http://127.0.0.1:${(server.address() as any).port}/`;
const late = (parts: number, fail?: Error) => {
  let n = 0;
  return new ReadableStream({
    async pull(c) {
      await new Promise((r) => setTimeout(r, 3));
      if (n++ < parts) c.enqueue(new TextEncoder().encode("abc"));
      else if (fail) c.error(fail);
      else c.close();
    },
  });
};
const init = (body: any, more: any = {}) => ({ method: "POST", body, duplex: "half", headers: { "x-a": "1" }, ...more }) as any;
console.log("init", await (await fetch(url, init(late(3)))).text());
const request = new Request(url, init(late(3)));
const pending = fetch(request);
console.log("used", request.bodyUsed);
console.log("request", await (await pending).text());
await fetch(request).then(() => console.log("sent twice"), (e) => console.log("twice", e.name, e.message));
await fetch(url, init(late(2, new RangeError("cut")))).then(
  () => console.log("sent a short body"),
  (e) => console.log("error", e.name, e.message, e.cause?.name, e.cause?.message),
);
const controller = new AbortController();
const never = new ReadableStream({ pull() { return new Promise(() => {}); } });
const aborting = fetch(url, init(never, { signal: controller.signal }));
setTimeout(() => controller.abort(new RangeError("stop")), 10);
await aborting.then(() => console.log("sent"), (e) => console.log("aborted", e.name, e.message));
server.close();
