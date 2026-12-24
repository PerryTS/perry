// A builtin module that only a `createRequire` call names has its functions,
// whatever the variable of the returned function is called.
import { createRequire } from "node:module";

const load: any = createRequire(import.meta.url);
const show = (label: string, make: () => any) => {
  try {
    console.log(label, typeof make());
  } catch (error: any) {
    console.log(label, "threw", error.message);
  }
};
show("http", () => load("node:http").createServer(() => {}));
show("https", () => load("https").createServer({}, () => {}));
show("http2", () => load("node:http2").createServer(() => {}));
show("net", () => load("net").createServer(() => {}));
show("crypto", () => load("crypto").randomUUID());
show("zlib", () => load("zlib").gzipSync("text"));
show("dns/promises", () => load("dns/promises").lookup("localhost"));
show("called in place", () => (createRequire(import.meta.url) as any)("node:crypto").createHash("sha256"));

const http = load("node:http");
const server = http.createServer((_req: any, res: any) => res.end("answer"));
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", () => resolve()));
await new Promise<void>((resolve) => {
  http.get({ host: "127.0.0.1", port: server.address().port, agent: false }, (res: any) => {
    res.setEncoding("utf8");
    res.on("data", (chunk: string) => console.log(res.statusCode, chunk));
    res.on("end", () => resolve());
  });
});
server.close(() => console.log("closed"));
