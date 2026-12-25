// `response.destroy()` ends the stream of the response, not its session, and
// `off()` removes a listener of the response.
import http2 from "node:http2";

const server = http2.createServer((request: any, response: any) => {
  if (request.url === "/off") {
    const listener = () => console.log("a removed listener ran");
    response.on("finish", listener);
    response.off("finish", listener);
    response.once("close", listener);
    response.off("close", listener);
    response.end("z");
    return;
  }
  if (request.url === "/ok") return void response.end("ok");
  response.on("close", () => console.log("response close"));
  response.write("a");
  const error = request.url === "/error" ? new Error("mine") : undefined;
  setTimeout(() => console.log("returns", response.destroy(error)), 20);
});
server.listen(0, "127.0.0.1", async () => {
  const session = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
  for (const path of ["/off", "/destroy", "/error", "/ok"]) {
    await new Promise<void>((done) => {
      let body = "";
      const stream = session.request({ ":path": path });
      stream.on("data", (chunk: any) => body += chunk);
      stream.on("error", (error: any) => console.log(path, error.code));
      stream.on("close", () => {
        console.log(path, body, stream.rstCode);
        setTimeout(done, 20);
      });
      stream.end();
    });
  }
  console.log("session", session.closed, session.destroyed);
  session.close();
  server.close();
});
