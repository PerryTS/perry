import { createServer, get } from "node:http";

const s = createServer((req, res) => {
  if (req.url === "/wh") {
    // writeHead bulk-header array path
    res.writeHead(200, { "set-cookie": ["a=1; Path=/", "b=2; Path=/"] });
    res.end("ok");
  } else {
    // setHeader array path + scalar header
    res.setHeader("set-cookie", ["c=3; Path=/", "d=4; Path=/"]);
    res.setHeader("content-type", "text/plain");
    res.writeHead(200);
    res.end("ok");
  }
});

const show = (path: string) =>
  new Promise<void>((done) => {
    get({ port: (s.address() as any).port, host: "127.0.0.1", path, agent: false }, (res) => {
      console.log(path, res.statusCode, res.headers["set-cookie"], res.headers["content-type"]);
      res.resume();
      res.on("end", done);
    });
  });

s.listen(0, "127.0.0.1", async () => {
  await show("/wh");
  await show("/sh");
  s.close(() => console.log("closed"));
});
