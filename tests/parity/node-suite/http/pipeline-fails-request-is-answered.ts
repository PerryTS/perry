// A pipeline() or a loop over a request that fails leaves the socket: the program can still answer.
import http from "node:http";
import { pipeline, Transform } from "node:stream";
import * as sp from "node:stream/promises";

const refuse = () => new Transform({ transform(_chunk, _encoding, callback) { callback(new Error("bad")); } });
async function reader(source: any) { for await (const _ of source) throw new Error("bad"); }
const server = http.createServer(async (request, response) => {
  const answer = (error: any) => {
    console.log(request.url, error?.message, request.destroyed, response.destroyed);
    response.statusCode = 400;
    response.end("no");
  };
  switch (request.url) {
    case "/transform": pipeline(request, refuse(), answer); break;
    case "/function": pipeline(request, reader, answer); break;
    case "/promise": sp.pipeline(request, refuse(), { signal: new AbortController().signal }).catch(answer); break;
    case "/loop": reader(request).catch(answer); break;
    case "/break": for await (const _ of request) break; answer(null); break;
  }
});
await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
const port = (server.address() as any).port;
for (const path of ["/transform", "/function", "/promise", "/loop", "/break"]) {
  await new Promise<void>((done) => {
    const request = http.request({ port, host: "127.0.0.1", path, method: "POST", agent: false }, (response) => {
      let body = "";
      response.on("data", (chunk) => (body += chunk));
      response.on("end", () => { console.log("client", response.statusCode, body); done(); });
    });
    request.on("error", (error: any) => { console.log("client error", error.code); done(); });
    request.end("x");
  });
}
process.exit(0);
