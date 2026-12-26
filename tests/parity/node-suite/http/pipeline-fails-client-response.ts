// A pipeline() that fails on the answer to a client request aborts that request, which gets no 'error'.
import http from "node:http";
import { pipeline, Transform } from "node:stream";
import * as sp from "node:stream/promises";

const refuse = () => new Transform({ transform(_chunk, _encoding, callback) { callback(new Error("bad")); } });
let closed = () => {};
const server = http.createServer((_request, response) => {
  const timer = setInterval(() => response.write("x"), 5);
  response.on("close", () => { clearInterval(timer); console.log("server closed", response.writableFinished); closed(); });
});
await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
const port = (server.address() as any).port;
for (const form of ["callback", "promise"]) {
  const gone = new Promise<void>((r) => (closed = r));
  const failed = new Promise<void>((r) => {
    // No 'error' listener on the request: one would end the program.
    http.get({ port, host: "127.0.0.1", agent: false }, (response) => {
      const report = (error: any) => { console.log(form, error?.message, response.destroyed); r(); };
      if (form === "callback") pipeline(response, refuse(), report);
      else sp.pipeline(response, refuse(), { signal: new AbortController().signal }).catch(report);
    });
  });
  await failed;
  await gone;
  await new Promise((r) => setTimeout(r, 20));
}
process.exit(0);
