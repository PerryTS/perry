// A program may call `res._implicitHeader()` itself: node runs
// `this.writeHead(this.statusCode)` there. `compression` does it at the first
// write, so that its replaced `writeHead` can choose gzip before the body is
// sent. Without the call the raw body went out under `content-encoding: gzip`.
import http from "node:http";

const server = http.createServer((req, res: any) => {
  const log: string[] = [];
  if (req.url !== "/plain") {
    const original = res.writeHead;
    res.writeHead = function (this: any, ...args: any[]) {
      log.push(`writeHead(${args.join()})`);
      this.setHeader("x-hook", "1");
      return original.apply(this, args);
    };
  }
  res.statusCode = 201;
  console.log(req.url, res.headersSent, res._header === null);
  console.log(res._implicitHeader(), res.headersSent, typeof res._header, log.join());
  try {
    res.setHeader("x-late", "1");
  } catch (error: any) {
    console.log(error.code);
  }
  if (req.url === "/twice") {
    try {
      res._implicitHeader();
      console.log("no throw");
    } catch (error: any) {
      console.log("twice", error.code);
    }
  }
  if (req.url === "/write") res.write("a");
  res.end("b");
});

server.listen(0, "127.0.0.1", async () => {
  const { port } = server.address() as any;
  for (const path of ["/plain", "/end", "/write", "/twice"]) {
    await new Promise<void>((resolve) => {
      http.get({ port, host: "127.0.0.1", path, agent: false }, (res) => {
        let body = "";
        res.on("data", (chunk) => (body += chunk));
        res.on("end", () => {
          console.log(path, res.statusCode, res.headers["x-hook"], res.headers["x-late"], body);
          resolve();
        });
      });
    });
  }
  server.close();
});
