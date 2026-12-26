// A request that is closed while its session still connects, at once or some
// turns later, has its 'close', and the session goes on.
import * as http2 from "node:http2";
import { once } from "node:events";

const server = http2.createServer((req, res) => {
  req.on("error", () => {});
  res.end("x");
});
await once(server.listen(0, "127.0.0.1"), "listening");
const url = `http://127.0.0.1:${(server.address() as any).port}`;

const turns: [string, (stop: () => void) => void][] = [
  ["at once", (stop) => stop()],
  ["in a microtask", (stop) => { Promise.resolve().then(stop); }],
  ["in a tick", (stop) => process.nextTick(stop)],
  ["two ticks later", (stop) => process.nextTick(() => process.nextTick(stop))],
];
for (const [when, later] of turns) {
  for (const body of ["GET", "POST, ended", "POST, written", "POST, open"]) {
    for (const code of [0, 8]) {
      const session = http2.connect(url);
      const request: any = session.request({ ":method": body.split(",")[0] });
      let aborted = false;
      request.on("aborted", () => { aborted = true; });
      request.on("error", (error: any) => console.log("error", error.code));
      request.resume();
      if (body === "POST, ended") request.end();
      if (body === "POST, written") request.end("data");
      const close = new Promise((done) => request.on("close", () => done("close")));
      later(() => {
        console.log(when, body, code, request.pending);
        request.close(code);
      });
      const over = await Promise.race([close, new Promise((done) => setTimeout(() => done("no close"), 1000).unref())]);
      const next: any = session.request();
      next.resume();
      await once(next, "close");
      console.log(over, aborted, request.rstCode, request.destroyed);
      session.close();
    }
  }
}
server.close();
