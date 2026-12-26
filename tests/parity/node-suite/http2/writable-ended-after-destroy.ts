// writableEnded of a stream: a destroy() ends the writable side, a destroy(error) does not.
import http2 from "node:http2";
for (const how of ["plain", "error", "error after end"]) {
  const server = http2.createServer();
  const seen = new Promise<void>((done) => server.on("stream", (stream: any) => {
    stream.on("error", () => {});
    stream.on("close", () => { console.log(how, "closed", stream.writableEnded); done(); });
    if (how === "error after end") stream.end("x");
    stream.destroy(how === "plain" ? undefined : new Error("own"));
    console.log(how, stream.writableEnded, stream.writable);
  }));
  await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
  const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
  client.on("error", () => {});
  client.request().on("error", () => {}).resume();
  await seen;
  client.destroy(); server.close();
}
