// The calls on a compat response whose stream is over.
import * as http2 from "node:http2";
import { once } from "node:events";

let log: string[] = [];
const attempt = (name: string, act: () => any) => {
  try {
    const value = act();
    log.push(`${name} ${typeof value === "object" ? "object" : value}`);
  } catch (error: any) {
    log.push(`${name} throws ${error.code}`);
  }
};
const cases: Record<string, (req: any, res: any) => void> = {
  "/end when aborted": (req, res) => req.on("aborted", () => attempt("end", () => res.end("x"))),
  "/empty end when aborted": (req, res) => req.on("aborted", () => attempt("end", () => res.end())),
  "/write when aborted": (req, res) => req.on("aborted", () => attempt("write", () => res.write("x"))),
  "/head when aborted": (req, res) => req.on("aborted", () => {
    attempt("writeHead", () => res.writeHead(200));
    attempt("end", () => res.end("x"));
  }),
  "/in close": (req, res) => res.on("close", () => {
    attempt("writeHead", () => res.writeHead(200));
    attempt("write", () => res.write("x", (error: any) => log.push(`write called ${error?.code}`)));
    attempt("end", () => res.end("x", () => log.push("end called")));
  }),
  "/closed by the server": (req, res) => {
    res.stream.close(8);
    attempt("end", () => res.end("x"));
    attempt("write", () => res.write("x"));
  },
  "/status": (req, res) => {
    for (const status of [100, 700]) attempt(`status ${status}`, () => { res.statusCode = status; });
    res.end("x");
    attempt("status after end", () => { res.statusCode = 404; return res.statusCode; });
  },
};
const server = http2.createServer((req, res) => {
  req.on("error", () => {});
  res.on("error", () => {});
  cases[decodeURIComponent(req.url)](req, res);
});
await once(server.listen(0, "127.0.0.1"), "listening");
const session = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
for (const path of Object.keys(cases)) {
  const stream = session.request({ ":path": encodeURI(path), ":method": "POST" });
  stream.on("error", () => {});
  stream.resume();
  stream.write("a");
  await new Promise((resolve) => setTimeout(resolve, 40));
  stream.close(8);
  await new Promise((resolve) => setTimeout(resolve, 40));
  console.log(path, "|", log.join("; "));
  log = [];
}
session.destroy();
server.close();
