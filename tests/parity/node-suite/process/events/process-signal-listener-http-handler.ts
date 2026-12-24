// A request handler the host calls beside signal listeners (skelpo shape): the
// handler's runtime error is caught by the program, the server closes.
import * as http from "node:http";
const server = http.createServer((req, res) => {
  let body = "";
  try {
    body = String(JSON.parse(req.url!.slice(1)));
  } catch (e: any) {
    body = "bad:" + (e instanceof SyntaxError);
  }
  res.end(body);
});
function shutdown(): void {
  server.close();
}
process.on("SIGTERM", () => shutdown());
process.on("SIGINT", () => shutdown());
server.listen(0, "127.0.0.1", () => {
  const port = (server.address() as any).port;
  http.get(`http://127.0.0.1:${port}/x`, (res) => {
    let d = "";
    res.on("data", (c) => (d += c));
    res.on("end", () => {
      console.log("body", d);
      shutdown();
    });
  });
});
