// The callback of a write runs once the peer made room for the data.
import http2 from "node:http2";

const run = (name: string, listen: (server: any, log: string[]) => void) =>
  new Promise<void>((done) => {
    const log: string[] = [];
    const server = http2.createServer();
    listen(server, log);
    server.listen(0, "127.0.0.1", () => {
      const session = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`, {
        settings: { initialWindowSize: 1000 },
      });
      const request = session.request({ ":path": "/" });
      let bytes = 0;
      request.on("data", (chunk: any) => bytes += chunk.length);
      request.pause();
      setTimeout(() => {
        log.push("client reads");
        request.resume();
      }, 100);
      request.on("close", () =>
        setTimeout(() => {
          console.log(name, bytes, log.join(", "));
          session.close();
          server.close(() => done());
        }, 20));
      request.end();
    });
  });
const big = Buffer.alloc(200_000);

await run("response", (server, log) =>
  server.on("request", (_: any, response: any) => {
    response.on("finish", () => log.push("finish"));
    response.write(big, () => log.push("written"));
    response.end(() => log.push("ended"));
  }));
await run("response end", (server, log) =>
  server.on("request", (_: any, response: any) => {
    response.on("finish", () => log.push("finish"));
    response.end(big, () => log.push("ended"));
  }));
await run("stream", (server, log) =>
  server.on("stream", (stream: any) => {
    stream.on("finish", () => log.push("finish"));
    stream.respond();
    stream.write(big, () => log.push("written"));
    stream.end(() => log.push("ended"));
  }));
for (const event of ["request", "stream"]) {
  await run("several, " + event, (server, log) =>
    server.on(event, (stream: any, response: any) => {
      const target = event === "stream" ? stream : response;
      if (event === "stream") stream.respond();
      target.write("a", () => log.push("small written"));
      target.write(big, () => {
        log.push("written");
        target.end();
      });
    }));
}
await run("small", (server, log) =>
  server.on("request", (_: any, response: any) => {
    response.write("a", () => log.push("written"));
    setTimeout(() => response.end("b"), 150);
  }));
