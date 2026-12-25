// `close(code)` drops what `end()` left to send, so the stream has an error
// and never finishes. `close()` lets the data go out first.
import http2 from "node:http2";

const run = (code: number) =>
  new Promise<void>((done) => {
    const server = http2.createServer();
    server.on("stream", (stream: any) => {
      stream.on("finish", () => console.log(code, "finish"));
      stream.on("error", (error: any) => console.log(code, "error", error.code));
      stream.on("close", () => console.log(code, "close", stream.rstCode));
      stream.respond();
      stream.end(Buffer.alloc(300_000), (error: any) => console.log(code, "ended", error?.code));
      stream.close(code);
    });
    server.listen(0, "127.0.0.1", () => {
      const session = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
      const request = session.request({ ":path": "/" });
      request.on("error", (error: any) => console.log(code, "client", error.code));
      request.resume();
      request.on("close", () =>
        setTimeout(() => {
          session.close();
          server.close(() => done());
        }, 20));
      request.end();
    });
  });
await run(0);
await run(2);
