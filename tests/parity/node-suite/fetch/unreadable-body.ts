import fs, { openAsBlob } from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";

// A body that fails while it is read fails the request: the server never sees
// a short body that looks complete.
let complete = 0;
const server = http.createServer((request, response) => {
  request.on("error", () => {});
  request.resume();
  request.on("end", () => {
    complete++;
    response.end("ok");
  });
});
server.on("clientError", (_, socket) => socket.destroy());
await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
const url = `http://127.0.0.1:${(server.address() as any).port}/`;
const attempt = async (label: string, send: () => Promise<any>) => {
  try {
    console.log(label, "sent", (await send()).status);
  } catch (e: any) {
    console.log(label, e.name, e.message, "|", e.cause?.name, e.cause?.message);
  }
};
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "body-"));
const file = path.join(dir, "f");
fs.writeFileSync(file, "x".repeat(1000));
const blob = await openAsBlob(file);
fs.writeFileSync(file, "short");
await attempt("blob", () => fetch(url, { method: "POST", body: blob }));
await attempt("request with blob", () => fetch(new Request(url, { method: "POST", body: blob })));
await attempt("text of request", () => new Request(url, { method: "POST", body: blob }).text());
await attempt("text of response", () => new Response(blob).text());
const failing = (how: string) =>
  new ReadableStream({
    start(c) {
      c.enqueue(new Uint8Array(5));
      if (how === "start") c.error(new Error("boom"));
    },
    pull(c) {
      if (how === "error") c.error(new Error("boom"));
      if (how === "throw") throw new Error("boom");
      return Promise.reject(new Error("boom"));
    },
  });
for (const how of ["start", "error", "throw", "reject"]) {
  await attempt(`stream ${how}`, () => fetch(url, { method: "POST", body: failing(how), duplex: "half" } as any));
}
console.log("complete", complete);
fs.rmSync(dir, { recursive: true });
server.close();
server.closeAllConnections();
