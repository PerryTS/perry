// Builtins that only a `createRequire` function names, each in a form that is
// not a call with one plain string literal.
import { createRequire } from "node:module";

const load: any = createRequire(import.meta.url);
const name = "http";
const http = load(name);
const net = load("net" as string);
const zlib = load(`zlib`);
const http2 = load?.("node:http2");
const https = load("node:" + "https");

console.log("cast", typeof net.createServer());
console.log("template", String(zlib.gunzipSync(zlib.gzipSync("text"))));
console.log("optional call", typeof http2.createServer());
console.log("concatenation", typeof https.createServer({}));
const server = http.createServer((request: any, response: any) => response.end("ok " + request.url));
server.listen(0, "127.0.0.1", () => {
  http.get({ port: server.address().port, host: "127.0.0.1", path: "/a", agent: false }, (response: any) => {
    response.on("data", (data: any) => console.log("constant", response.statusCode, String(data)));
    response.on("end", () => server.close(() => console.log("closed")));
  });
});
