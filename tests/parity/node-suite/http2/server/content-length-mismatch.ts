// A body shorter than its content-length resets that stream, with trailers or
// without, and the session goes on.
import * as http2 from "node:http2";

const server = http2.createServer((req, res) => {
  res.setHeader("content-length", 10);
  if (req.url!.endsWith("trailers")) {
    res.write(req.url === "/short-trailers" ? "short" : "just right");
    res.addTrailers({ "x-t": "1" });
    return void res.end();
  }
  res.end(req.url === "/short" ? "short" : "just right");
});
server.listen(0, "127.0.0.1", () => {
  const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
  const get = (path: string, then: () => void) => {
    const stream = client.request({ ":path": path });
    let body = "";
    stream.on("data", (chunk) => { body += chunk; });
    stream.on("error", (error: any) => console.log(path, error.code));
    stream.on("close", () => {
      console.log(path, stream.rstCode, path.startsWith("/short") || body);
      then();
    });
  };
  const paths = ["/short", "/right", "/short-trailers", "/right-trailers"];
  const next = () => {
    const path = paths.shift();
    if (path) return get(path, next);
    client.close();
    server.close(() => console.log("closed"));
  };
  next();
});
